//! The HFT data plane's HTTP surface (ADR-0017): the omni-md pipeline
//! feeding an omni-tick segment, served over the omni-service axum
//! posture.
//!
//! Boot: `--seed N` (default 16) synthetic ticks travel the WHOLE
//! plane in-process — omni-sbe encode → omni-md decode → fan-out →
//! omni-tick segment — proving every seam before a real feed exists.
//! Endpoints: `/healthz`, `/readyz`, `/ticks/latest?n=K`,
//! `/stats`. The real UDP feed replaces the synthetic seeder in the
//! hardware-session tranche; the route surface is the contract.
//!
//! The JSON projection is hand-rolled (five fixed fields, no serde
//! derive) — one less dependency on the latency path; the field set
//! is pinned by ADR-0017's record format.
//!
//! Coverage (ADR-0005): this binary is the process surface —
//! exercised by the spawned-binary smoke test, excluded from the
//! line-coverage gate like omni-service's.

use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::routing::get;
use axum::Router;
use omni_md::{fanout::Fanout, frame_to_tick, FRAME_LEN, TICK_SCHEMA_ID, TICK_TEMPLATE_ID};
use omni_sbe::SbeEncoder;
use omni_tick::{SegmentBuf, Tick, HEADER_SIZE, TICK_SIZE};

/// Segment capacity in records (v0.1: one fixed segment).
const SEGMENT_RECORDS: usize = 4096;

/// The fan-out's descriptor capacity — feed descriptors stay under it
/// (`SlotTable::write` rejects `d >= N`; the consumer drains every
/// published tick, so descriptors are reusable).
const FAN_CAP: u64 = 64;

/// Shared store: the segment + the pipeline's fan-out (the synthetic
/// seed drains at boot; the live UDP feed drains on its own task).
struct Store {
    segment: Mutex<SegmentBuf<'static>>,
    fan: Mutex<Fanout<64>>,
    seeded: usize,
    /// Feed counters: datagrams received, valid frames persisted,
    /// datagrams dropped (wrong length or undecodable), and the next
    /// fan-out descriptor for a fed tick.
    udp_in: std::sync::atomic::AtomicUsize,
    udp_ticks: std::sync::atomic::AtomicUsize,
    udp_bad: std::sync::atomic::AtomicUsize,
    udp_seq: std::sync::atomic::AtomicUsize,
}

/// Synthetic seed: encode a tick to the wire, decode it back through
/// the pipeline, publish through the fan-out, persist to the segment.
/// Every seam of ADR-0017's data plane, exercised in order.
fn seed_plane(fan: &mut Fanout<64>, segment: &mut SegmentBuf<'_>, n: usize) -> usize {
    let mut seeded = 0usize;
    for i in 0..n {
        let tick = Tick {
            ts_ns: 1_700_000_000_000_000_000 + i as u64 * 100,
            instrument: u32::try_from(i % 8).unwrap_or_default(),
            flags: 0,
            bid_px: 4_295_032_500 + i as u64,
            ask_px: 4_295_033_000 + i as u64,
            // v3 (ADR-0039): the seed feeds a synthetic plane, so the
            // wire stamp has no silicon provenance — zeros are honest.
            wire_ns: 0,
            stamp_flags: 0,
            rsvd: 0,
        };
        let mut frame = [0u8; FRAME_LEN];
        let mut enc = SbeEncoder::new(&mut frame);
        enc.write_header(32, TICK_TEMPLATE_ID, TICK_SCHEMA_ID, 0);
        let body_ok = enc.put_u32(8, tick.instrument)
            && enc.put_u32(12, tick.flags)
            && enc.put_u64(16, tick.bid_px)
            && enc.put_u64(24, tick.ask_px)
            && enc.put_u64(32, tick.ts_ns);
        if !body_ok {
            continue;
        }
        let Some(decoded) = frame_to_tick(&frame) else {
            continue;
        };
        let seq = i as u64;
        if !fan.publish(seq, &decoded) {
            continue;
        }
        if let Some(dran) = fan.drain_one() {
            if segment.push(&dran) {
                seeded += 1;
            }
        }
    }
    seeded
}

fn tick_json(t: &Tick) -> String {
    format!(
        "{{\"ts_ns\":{},\"instrument\":{},\"flags\":{},\"bid_px\":{},\"ask_px\":{}}}",
        t.ts_ns, t.instrument, t.flags, t.bid_px, t.ask_px
    )
}

fn json_response(body: String) -> axum::response::Response {
    use axum::response::IntoResponse;
    (
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body,
    )
        .into_response()
}

async fn healthz() -> &'static str {
    "ok"
}

async fn readyz(State(store): State<Arc<Store>>) -> &'static str {
    let guard = store
        .segment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = guard.count();
    "ready"
}

async fn ticks_latest(
    State(store): State<Arc<Store>>,
    Path(n): Path<String>,
) -> axum::response::Response {
    let guard = store
        .segment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = guard.count();
    let n = n.parse::<u32>().unwrap_or(1).min(count).min(256);
    let start = count.saturating_sub(n);
    let mut body = String::from("[");
    for i in start..count {
        let Some(t) = guard.get(i) else { continue };
        if i > start {
            body.push(',');
        }
        body.push_str(&tick_json(&t));
    }
    body.push(']');
    json_response(body)
}

async fn stats(State(store): State<Arc<Store>>) -> axum::response::Response {
    let guard = store
        .segment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    json_response(format!(
        "{{\"records\":{},\"capacity\":{},\"seeded\":{},\"udp_in\":{},\"udp_ticks\":{},\"udp_bad\":{}}}",
        guard.count(),
        SEGMENT_RECORDS,
        store.seeded,
        store.udp_in.load(std::sync::atomic::Ordering::Relaxed),
        store.udp_ticks.load(std::sync::atomic::Ordering::Relaxed),
        store.udp_bad.load(std::sync::atomic::Ordering::Relaxed),
    ))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("OMNI_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8090);
    let seed_count: usize = std::env::var("OMNI_TICKS")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(16);

    // The segment's backing page is process-lifetime: leak one boxed
    // buffer and hand the store the 'static slice.
    let page = Box::leak(vec![0u8; HEADER_SIZE + SEGMENT_RECORDS * TICK_SIZE].into_boxed_slice());
    let Some(mut segment) = SegmentBuf::init(page) else {
        return Err("segment init failed".into());
    };
    let mut fan: Fanout<64> = Fanout::new();
    let seeded = seed_plane(&mut fan, &mut segment, seed_count);

    let store = Arc::new(Store {
        segment: Mutex::new(segment),
        fan: Mutex::new(fan),
        seeded,
        udp_in: std::sync::atomic::AtomicUsize::new(0),
        udp_ticks: std::sync::atomic::AtomicUsize::new(0),
        udp_bad: std::sync::atomic::AtomicUsize::new(0),
        udp_seq: std::sync::atomic::AtomicUsize::new(0),
    });

    // The real feed socket (ADR-0017's hardware-session tranche):
    // one SBE frame per datagram, decoded through the same pipeline
    // seam the synthetic seeder exercises (frame_to_tick -> fan-out
    // -> segment). Bad datagrams count, never crash the plane.
    let udp_port: u16 = std::env::var("OMNI_UDP_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(9990);
    let feed_store = Arc::clone(&store);
    let _feed = tokio::spawn(async move {
        let Ok(socket) = tokio::net::UdpSocket::bind(("0.0.0.0", udp_port)).await else {
            eprintln!("omni-md: UDP feed bind failed on {udp_port}");
            return;
        };
        let mut buf = vec![0u8; FRAME_LEN];
        loop {
            let Ok(n) = socket.recv(&mut buf).await else {
                continue;
            };
            feed_store
                .udp_in
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n != FRAME_LEN {
                feed_store
                    .udp_bad
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                continue;
            }
            let Some(tick) = frame_to_tick(&buf) else {
                feed_store
                    .udp_bad
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                continue;
            };
            {
                let mut fan = feed_store
                    .fan
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                // The descriptor is the fed-tick counter under the
                // fan-out's capacity — NOT the timestamp: the slot
                // table bounds descriptors by N (a ts_ns-sized seq is
                // always rejected).
                let seq = u64::try_from(
                    feed_store
                        .udp_seq
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                )
                .unwrap_or(0)
                    % FAN_CAP;
                if !fan.publish(seq, &tick) {
                    feed_store
                        .udp_bad
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    continue;
                }
                let Some(dran) = fan.drain_one() else {
                    continue;
                };
                let mut segment = feed_store
                    .segment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if segment.push(&dran) {
                    feed_store
                        .udp_ticks
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
    });
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/ticks/latest/{n}", get(ticks_latest))
        .route("/stats", get(stats))
        .with_state(store);

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

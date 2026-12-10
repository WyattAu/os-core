/* omniosk-kernel NATIVE link script (ADR-0023): the Limine-boot-protocol
   artifact. Higher-half linked (slide 0 — Limine's "non-relocatable
   executables must already request higher-half" clause); base revision 0
   gives the 0x1000-4GiB identity map, so every physical address in the
   kernel keeps working unchanged. The kernel_main symbol (no_mangle,
   ELF entry) IS the native entry: the BSP runs kernel_main directly;
   the parked APs enter limine_ap_entry (the stub) via the MP
   contract's goto_address publication. The .limine_reqs section carries the request
   frames (base revision, entry point, framebuffer, memory map, RSDP,
   MP, HHDM, executable address). */
ENTRY(kernel_main)

SECTIONS
{
    /* Higher-half base: 0xffffffff80000000 + the 1 MiB offset keeps
       kernel-internal offsets identical to the identity build. */
    . = 0xffffffff80100000;

    /DISCARD/ : {
        /* The 32-bit mb2/PVH entry cannot live at higher-half VAs
           (32-bit absolute addressing) and is never entered on the
           native path: Limine jumps to limine_entry64 via the Entry
           Point request. */
        *(.multiboot)
        *(.note.pvh)
        *(.text.boot)
        *(.data.memmap)
        *(.data.farjump)
        *(.data.page_tables)
        *(.data.gdt)
    }

    .text : {
        KEEP(*(.text.boot))
        *(.text .text.*)
    }

    /* Limine rejects PHDRs with different permissions sharing one
       4 KiB page — every permission group starts on its own page. */
    . = ALIGN(4K);

    .rodata : {
        *(.rodata .rodata.*)
    }

    . = ALIGN(4K);

    .data : {
        /* The request frames must be WRITABLE (Limine fills the
           response pointers in memory) and share a page only with
           other RW content — Limine rejects mixed-permission pages. */
        KEEP(*(.data.req_frames))
        *(.data .data.*)
    }

    /* The section Limine scans: a NULL-terminated list of u64
       POINTERS to the request frames (base-revision-0 ELF contract;
       Limine's elf64_load_section dereferences each word as a
       request address). QUAD resolves at link time — no relocations,
       no const-eval constraint on the Rust side. */
    .limine_reqs : {
        QUAD(req_entry_point)
        QUAD(req_framebuffer)
        QUAD(req_memmap)
        QUAD(req_rsdp)
        QUAD(req_mp)
        QUAD(req_hhdm)
        QUAD(req_exec_addr)
        QUAD(0)
    }

    .bss : {
        __bss_start = .;
        *(COMMON)
        *(.bss .bss.*)
        __bss_end = .;
        __bss_size = (__bss_end - __bss_start + 3) & ~3;
    }

    /DISCARD/ : {
        *(.eh_frame)
        *(.comment)
    }
}

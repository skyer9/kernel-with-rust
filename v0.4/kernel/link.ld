/*
 * Raspberry Pi 4 펌웨어는 kernel8.img를 물리 주소 0x80000에 그대로 올리고
 * 그 시작 주소로 점프한다. 따라서 _start가 이미지의 맨 앞에 와야 한다.
 *
 * MMU는 4KB 페이지마다 권한을 정하므로, 권한이 다른 영역은 페이지 경계에서 나눈다.
 */
ENTRY(_start)

PAGE_SIZE = 4096;

/* 스택은 이미지 아래에 둔다. 스택 바로 아래는 비워 두어, 넘치면 예외가 나게 한다. */
__exception_stack_start = 0x20000;
__exception_stack_end   = 0x24000;
__stack_start = 0x40000;
__stack_end   = 0x80000;

SECTIONS
{
    . = 0x80000;

    __text_start = .;
    .text : {
        KEEP(*(.text._start))
        *(.text .text.*)
    }
    . = ALIGN(PAGE_SIZE);
    __text_end = .;

    .rodata : {
        *(.rodata .rodata.*)
    }
    .eh_frame_hdr : { *(.eh_frame_hdr) }
    .eh_frame : { *(.eh_frame) }
    . = ALIGN(PAGE_SIZE);
    __rodata_end = .;

    .data : {
        *(.data .data.*)
        *(.got .got.*)
    }

    /* 장치와 함께 쓰는 메모리. 캐시하지 않으므로 따로 모은다. boot.s가 .bss와 함께 0으로 채운다. */
    .dma (NOLOAD) : ALIGN(PAGE_SIZE) {
        __bss_start = .;
        __dma_start = .;
        *(.bss.dma)
        . = ALIGN(PAGE_SIZE);
        __dma_end = .;
    }

    .bss (NOLOAD) : ALIGN(PAGE_SIZE) {
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(PAGE_SIZE);
        __bss_end = .;
    }

    /* mmu.rs는 처음 2MB만 4KB 페이지로 나누고, 그 뒤부터 힙으로 쓴다. */
    ASSERT(__bss_end <= 0x200000, "kernel image does not fit below the heap")

    /DISCARD/ : {
        *(.comment .comment.*)
    }
}

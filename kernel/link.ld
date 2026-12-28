/*
 * Raspberry Pi 4 펌웨어는 kernel8.img를 물리 주소 0x80000에 그대로 올리고
 * 그 시작 주소로 점프한다. 따라서 _start가 이미지의 맨 앞에 와야 한다.
 */
ENTRY(_start)

SECTIONS
{
    . = 0x80000;

    /* 부트 코어 스택: 0x80000 아래 방향으로 자란다. */
    __boot_core_stack_end = .;

    .text : {
        KEEP(*(.text._start))
        *(.text .text.*)
    }

    .rodata : ALIGN(8) {
        *(.rodata .rodata.*)
    }

    .data : ALIGN(8) {
        *(.data .data.*)
        *(.got .got.*)
    }

    /* boot.s가 16바이트 단위로 0을 채우므로 시작/끝을 16바이트 정렬한다. */
    .bss (NOLOAD) : ALIGN(16) {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(16);
        __bss_end = .;
    }

    /DISCARD/ : {
        *(.comment .comment.*)
    }
}

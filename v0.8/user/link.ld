/*
 * 모든 프로그램은 같은 주소에서 실행된다. 프로그램마다 페이지 테이블이 달라서 겹치지 않는다.
 * 주소는 kernel/src/arch/aarch64/address_space.rs의 USER_START와 같아야 한다.
 */
ENTRY(_start)

SECTIONS
{
    . = 0x4000000000;

    .text : { *(.text .text.*) }

    /* 권한이 다른 영역은 페이지 경계에서 나눈다. */
    . = ALIGN(4096);
    .rodata : { *(.rodata .rodata.*) }

    . = ALIGN(4096);
    .data : { *(.data .data.*) *(.got .got.*) }
    .bss : { *(.bss .bss.*) *(COMMON) }

    /DISCARD/ : { *(.comment .comment.*) *(.eh_frame .eh_frame_hdr) }
}

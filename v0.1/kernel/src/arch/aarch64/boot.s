// 커널 진입점. 펌웨어가 0x80000으로 점프하면 여기서 시작한다.
// MMU와 캐시는 꺼져 있고, 예외 레벨은 EL2이다.

.section .text._start

.global _start
_start:
    // 코어 0만 부팅을 계속하고 나머지는 재운다.
    mrs     x1, MPIDR_EL1
    and     x1, x1, #0b11
    cbnz    x1, .L_park

    // .bss를 0으로 채운다. (Rust는 static이 0으로 초기화되어 있다고 가정한다.)
    adrp    x0, __bss_start
    add     x0, x0, :lo12:__bss_start
    adrp    x1, __bss_end
    add     x1, x1, :lo12:__bss_end
.L_bss_loop:
    cmp     x0, x1
    b.hs    .L_rust
    stp     xzr, xzr, [x0], #16
    b       .L_bss_loop

.L_rust:
    // 스택 포인터 설정 후 Rust로 점프한다.
    adrp    x0, __boot_core_stack_end
    add     x0, x0, :lo12:__boot_core_stack_end
    mov     sp, x0
    b       _start_rust

.L_park:
    wfe
    b       .L_park

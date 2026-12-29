// 커널 진입점. 펌웨어가 0x80000으로 점프하면 여기서 시작한다.
// MMU와 캐시는 꺼져 있고, 예외 레벨은 EL2이다.
//
// "C:"로 시작하는 줄은 바로 아래 어셈블리와 같은 일을 하는 C 코드이다. 이해를 돕는 예제일 뿐
// 빌드에는 쓰이지 않는다. read_sysreg()와 write_sysreg()는 시스템 레지스터를 읽고 쓰는 함수,
// sp로 시작하는 변수는 스택 포인터라고 생각하면 된다. 진짜 C만으로는 둘 다 다룰 수 없어서
// 어셈블리가 필요하다.
//
// 이 파일은 global_asm!의 틀 문자열이므로 주석에도 중괄호를 쓰면 안 된다.

.section .text._start

.global _start
_start:
    // 코어 0만 부팅을 계속하고 나머지는 재운다.
    // C: if ((read_sysreg(MPIDR_EL1) & 3) != 0)
    // C:     park();
    mrs     x1, MPIDR_EL1
    and     x1, x1, #0b11
    cbnz    x1, .L_park

    // .bss를 0으로 채운다. (Rust는 static이 0으로 초기화되어 있다고 가정한다.)
    // C: for (uint64_t *p = __bss_start; p < __bss_end; p += 2)
    // C:     p[0] = p[1] = 0;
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
    // C: sp = __boot_core_stack_end;
    // C: _start_rust();  // 돌아오지 않는다
    adrp    x0, __boot_core_stack_end
    add     x0, x0, :lo12:__boot_core_stack_end
    mov     sp, x0
    b       _start_rust

.L_park:
    // C: for (;;)
    // C:     wfe();  // 이벤트가 올 때까지 잔다
    wfe
    b       .L_park

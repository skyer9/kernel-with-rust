// 커널 진입점. 펌웨어가 0x80000으로 점프하면 여기서 시작한다.
// MMU와 캐시는 꺼져 있고, 예외 레벨은 EL2이다. EL1으로 내려간 뒤 Rust로 넘어간다.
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

    // CurrentEL의 비트 3:2가 예외 레벨이다.
    // C: uint64_t el = (read_sysreg(CurrentEL) >> 2) & 3;
    // C: if (el < 2)
    // C:     goto el1;
    // C: if (el > 2)
    // C:     park();
    mrs     x0, CurrentEL
    cmp     x0, #(2 << 2)
    b.lo    .L_el1          // 이미 EL1
    b.hi    .L_park         // EL3에서 시작하는 환경은 지원하지 않는다.

    // EL2(하이퍼바이저)에서 할 일은 EL1(커널)이 쓸 환경을 정하는 것뿐이다.
    // C: write_sysreg(HCR_EL2, 1UL << 31);
    // C: write_sysreg(CNTHCTL_EL2, 3);
    // C: write_sysreg(CNTVOFF_EL2, 0);
    mov     x0, #(1 << 31)  // RW: EL1을 64비트로 실행. 나머지 0: EL1의 동작을 가로채지 않음
    msr     HCR_EL2, x0
    mov     x0, #0b11       // EL1이 물리 카운터와 물리 타이머를 직접 쓰게 허용
    msr     CNTHCTL_EL2, x0
    msr     CNTVOFF_EL2, xzr
    // EL1이 MIDR/MPIDR을 읽으면 이 두 레지스터의 값이 보인다. 실제 값을 넣어 둔다.
    // C: write_sysreg(VPIDR_EL2, read_sysreg(MIDR_EL1));
    // C: write_sysreg(VMPIDR_EL2, read_sysreg(MPIDR_EL1));
    mrs     x0, MIDR_EL1
    msr     VPIDR_EL2, x0
    mrs     x0, MPIDR_EL1
    msr     VMPIDR_EL2, x0

    // EL1의 MMU와 캐시를 끈 상태로 시작한다. (1로 정해진 예약 비트만 켠 값)
    // C: write_sysreg(SCTLR_EL1, 0x30d00800);
    movz    x0, #0x0800
    movk    x0, #0x30d0, lsl #16
    msr     SCTLR_EL1, x0

    // "EL1에서 온 예외"를 처리하고 돌아가는 것처럼 꾸며 EL1으로 내려간다.
    // C: write_sysreg(SPSR_EL2, 0x3c5);
    // C: write_sysreg(ELR_EL2, (uint64_t)el1);
    // C: eret();  // EL1으로 바뀌면서 el1 자리로 간다
    mov     x0, #0x3c5      // 예외와 인터럽트를 모두 막음(0x3c0), EL1에서 실행(0b0101)
    msr     SPSR_EL2, x0
    adr     x0, .L_el1
    msr     ELR_EL2, x0
    eret

.L_el1:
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
    // 스택을 두 개 쓴다. 예외가 나면 CPU가 SP_EL1로 바꾸므로, 평소에는 SP_EL0을 쓴다.
    // 그러면 평소의 스택이 넘치거나 망가져도 예외를 처리할 수 있다.
    // C: sp_el1 = __exception_stack_end;
    // C: write_sysreg(SPSel, 0);  // 이제부터 sp는 sp_el0이다
    // C: sp_el0 = __stack_end;
    // C: _start_rust();  // 돌아오지 않는다
    ldr     x0, =__exception_stack_end
    mov     sp, x0          // 지금의 sp는 SP_EL1
    msr     SPSel, #0
    ldr     x0, =__stack_end
    mov     sp, x0          // 이제부터 sp는 SP_EL0
    b       _start_rust

.L_park:
    // C: for (;;)
    // C:     wfe();  // 이벤트가 올 때까지 잔다
    wfe
    b       .L_park

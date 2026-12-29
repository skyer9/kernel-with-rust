// 커널 진입점. 펌웨어가 0x80000으로 점프하면 코어 0이 _start에서 시작한다.
// 나머지 코어는 smp.rs가 깨우면 _start_secondary에서 시작한다.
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
    // 보통 펌웨어가 코어 0만 보낸다. 다른 코어가 와도 여기서는 재운다.
    // C: if ((read_sysreg(MPIDR_EL1) & 3) != 0)
    // C:     park();
    mrs     x1, MPIDR_EL1
    and     x1, x1, #0b11
    cbnz    x1, .L_park
    // C: enter_el1(primary);  // x20 = primary
    adr     x20, .L_primary
    b       .L_enter_el1

.global _start_secondary
_start_secondary:
    // C: enter_el1(secondary);  // x20 = secondary
    adr     x20, .L_secondary

// EL1으로 내려가 x20의 주소로 간다. 코어마다 따로 해야 한다.
.L_enter_el1:
    // CurrentEL의 비트 3:2가 예외 레벨이다.
    // C: uint64_t el = (read_sysreg(CurrentEL) >> 2) & 3;
    // C: if (el > 2)
    // C:     park();
    // C: if (el < 2)
    // C:     next();  // next는 x20
    mrs     x0, CurrentEL
    cmp     x0, #(2 << 2)
    b.hi    .L_park         // EL3에서 시작하는 환경은 지원하지 않는다.
    b.eq    .L_from_el2
    br      x20             // 이미 EL1

.L_from_el2:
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
    // C: write_sysreg(ELR_EL2, (uint64_t)next);
    // C: eret();  // EL1으로 바뀌면서 next 자리로 간다
    mov     x0, #0x3c5      // 예외와 인터럽트를 모두 막음(0x3c0), EL1에서 실행(0b0101)
    msr     SPSR_EL2, x0
    msr     ELR_EL2, x20
    eret

.L_primary:
    // .bss를 0으로 채운다. (Rust는 static이 0으로 초기화되어 있다고 가정한다.)
    // C: for (uint64_t *p = __bss_start; p < __bss_end; p += 2)
    // C:     p[0] = p[1] = 0;
    adrp    x0, __bss_start
    add     x0, x0, :lo12:__bss_start
    adrp    x1, __bss_end
    add     x1, x1, :lo12:__bss_end
.L_bss_loop:
    cmp     x0, x1
    b.hs    .L_bss_done
    stp     xzr, xzr, [x0], #16
    b       .L_bss_loop

.L_bss_done:
    // 스택을 두 개 쓴다. 예외가 나면 CPU가 SP_EL1로 바꾸므로, 평소에는 SP_EL0을 쓴다.
    // 그러면 평소의 스택이 넘치거나 망가져도 예외를 처리할 수 있다.
    // C: sp_el1 = __exception_stacks_start + EXCEPTION_STACK_SLOT;
    // C: write_sysreg(SPSel, 0);  // 이제부터 sp는 sp_el0이다
    // C: sp_el0 = __stack_end;
    // C: _start_rust();  // 돌아오지 않는다
    ldr     x0, =__exception_stacks_start
    add     x0, x0, #EXCEPTION_STACK_SLOT
    mov     sp, x0          // 지금의 sp는 SP_EL1
    msr     SPSel, #0
    ldr     x0, =__stack_end
    mov     sp, x0          // 이제부터 sp는 SP_EL0
    b       _start_rust

.L_secondary:
    // 코어 0의 준비가 끝날 때까지 잔다. (smp.rs의 start)
    // C: while (*(volatile uint32_t *)&SECONDARY_GATE == 0)
    // C:     wfe();
    ldr     x0, =SECONDARY_GATE
.L_wait_gate:
    ldr     w1, [x0]
    cbnz    w1, .L_gate_open
    wfe
    b       .L_wait_gate
.L_gate_open:
    // 캐시를 켠 뒤에 스택을 쓰기 시작한다. (이유는 mmu.rs의 enable_mmu)
    // C: enable_mmu();
    bl      enable_mmu

    // 코어마다 자기 스택을 쓴다. 코어 n의 스택은 n번째 칸의 끝에서 시작한다.
    // C: uint64_t core = read_sysreg(MPIDR_EL1) & 3;
    // C: sp_el1 = __exception_stacks_start + core * EXCEPTION_STACK_SLOT + EXCEPTION_STACK_SLOT;
    // C: write_sysreg(SPSel, 0);
    mrs     x0, MPIDR_EL1
    and     x0, x0, #0b11
    ldr     x1, =__exception_stacks_start
    mov     x2, #EXCEPTION_STACK_SLOT
    madd    x1, x0, x2, x1
    add     sp, x1, x2
    msr     SPSel, #0
    // 코어 0은 다른 스택을 쓰므로 코어 1이 첫 칸을 쓴다.
    // C: sp_el0 = __idle_stacks_start + core * IDLE_STACK_SLOT;
    // C: _start_secondary_rust();  // 돌아오지 않는다
    ldr     x1, =__idle_stacks_start
    mov     x2, #IDLE_STACK_SLOT
    madd    x1, x0, x2, x1
    mov     sp, x1
    b       _start_secondary_rust

.L_park:
    // C: for (;;)
    // C:     wfe();  // 이벤트가 올 때까지 잔다
    wfe
    b       .L_park

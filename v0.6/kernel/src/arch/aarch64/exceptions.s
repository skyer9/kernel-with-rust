// 예외 벡터 표. 예외가 생기면 CPU가 (VBAR_EL1 + 정해진 위치)로 점프한다.
//
// 항목은 16개이고 하나가 0x80바이트이다. 4개씩 묶여 있으며,
// 묶음은 예외가 생긴 곳을, 묶음 안의 순서는 종류(동기, IRQ, FIQ, SError)를 뜻한다.

// 예외가 나면 CPU가 예외 전용 스택(SP_EL1)으로 바꾼다. 아래의 sp는 모두 그 스택이다.

// ExceptionContext(exceptions.rs)의 크기. 스택 포인터는 16의 배수여야 한다.
.equ CONTEXT_SIZE, 288

.macro VECTOR index
.balign 0x80
    // 중단된 코드의 레지스터를 덮어쓰기 전에 저장한다.
    sub     sp, sp, #CONTEXT_SIZE
    stp     x0, x1, [sp]
    mov     x0, #\index
    b       .L_exception_common
.endm

.section .text

.balign 0x800
.global exception_vectors
exception_vectors:
.irp index, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    VECTOR \index
.endr

.balign 0x80
.L_exception_common:
    stp     x2, x3, [sp, #16 * 1]
    stp     x4, x5, [sp, #16 * 2]
    stp     x6, x7, [sp, #16 * 3]
    stp     x8, x9, [sp, #16 * 4]
    stp     x10, x11, [sp, #16 * 5]
    stp     x12, x13, [sp, #16 * 6]
    stp     x14, x15, [sp, #16 * 7]
    stp     x16, x17, [sp, #16 * 8]
    stp     x18, x19, [sp, #16 * 9]
    stp     x20, x21, [sp, #16 * 10]
    stp     x22, x23, [sp, #16 * 11]
    stp     x24, x25, [sp, #16 * 12]
    stp     x26, x27, [sp, #16 * 13]
    stp     x28, x29, [sp, #16 * 14]
    mrs     x1, ELR_EL1
    stp     x30, x1, [sp, #16 * 15]
    mrs     x1, SPSR_EL1
    mrs     x2, ESR_EL1
    stp     x1, x2, [sp, #16 * 16]
    mrs     x1, FAR_EL1
    mrs     x2, SP_EL0
    stp     x1, x2, [sp, #16 * 17]

    // handle_exception(index: x0, context: x1)
    mov     x1, sp
    bl      handle_exception

    // 저장한 값을 되돌리고, 중단된 곳으로 돌아간다. 태스크가 바뀌었다면 값도 바뀌어 있다.
    ldr     x1, [sp, #16 * 17 + 8]
    msr     SP_EL0, x1
    ldp     x1, x2, [sp, #16 * 16]
    msr     SPSR_EL1, x1
    ldp     x30, x1, [sp, #16 * 15]
    msr     ELR_EL1, x1
    ldp     x28, x29, [sp, #16 * 14]
    ldp     x26, x27, [sp, #16 * 13]
    ldp     x24, x25, [sp, #16 * 12]
    ldp     x22, x23, [sp, #16 * 11]
    ldp     x20, x21, [sp, #16 * 10]
    ldp     x18, x19, [sp, #16 * 9]
    ldp     x16, x17, [sp, #16 * 8]
    ldp     x14, x15, [sp, #16 * 7]
    ldp     x12, x13, [sp, #16 * 6]
    ldp     x10, x11, [sp, #16 * 5]
    ldp     x8, x9, [sp, #16 * 4]
    ldp     x6, x7, [sp, #16 * 3]
    ldp     x4, x5, [sp, #16 * 2]
    ldp     x2, x3, [sp, #16 * 1]
    ldp     x0, x1, [sp]
    add     sp, sp, #CONTEXT_SIZE
    eret

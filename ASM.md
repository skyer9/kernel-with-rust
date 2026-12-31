# 커널 어셈블리 이해하기

이 커널의 어셈블리를 읽는 데 필요한 내용을 정리한 문서입니다. AArch64 전체가 아니라 **이 커널이 실제로 쓰는 것**만 다룹니다. 코드는 [v0.5](v0.5/)를 기준으로 합니다. v0.6에서 추가된 명령(`dc cvau`, `ic ivau`, `at`, `tlbi aside1is`)은 [v0.6 가이드](GUIDE_0.6.md)에서 설명합니다.

1. [어셈블리가 필요한 이유](#1-어셈블리가-필요한-이유)
2. [레지스터](#2-레지스터)
3. [기본 명령](#3-기본-명령)
4. [함수 호출과 스택](#4-함수-호출과-스택)
5. [시스템 레지스터](#5-시스템-레지스터)
6. [특수 명령](#6-특수-명령)
7. [어셈블러 문법](#7-어셈블러-문법)
8. [Rust와 연결하기](#8-rust와-연결하기)
9. [boot.s 읽기](#9-boots-읽기)
10. [exceptions.s 읽기](#10-exceptionss-읽기)
11. [enable_mmu 읽기](#11-enable_mmu-읽기)
12. [직접 확인하기](#12-직접-확인하기)

급하게 찾을 때는 [3장](#3-기본-명령), [5장](#5-시스템-레지스터), [6장](#6-특수-명령)의 표를 보세요.

---

## 1. 어셈블리가 필요한 이유

대부분은 Rust로 작성했고, Rust로 할 수 없는 일만 어셈블리로 합니다.

| 이유 | 코드 |
|---|---|
| 스택이 없으면 Rust 함수를 부를 수 없음 | [boot.s](v0.5/kernel/src/arch/aarch64/boot.s) |
| 중단된 코드의 레지스터를 하나도 바꾸지 않고 저장해야 함 | [exceptions.s](v0.5/kernel/src/arch/aarch64/exceptions.s) |
| MMU를 켜는 동안 스택을 쓰면 안 됨 | [mmu.rs](v0.5/kernel/src/arch/aarch64/mmu.rs)의 `enable_mmu` |
| Rust에 없는 CPU 명령을 써야 함 | [cpu.rs](v0.5/kernel/src/arch/aarch64/cpu.rs), [timer.rs](v0.5/kernel/src/arch/aarch64/timer.rs) 등의 `asm!` |

---

## 2. 레지스터

레지스터는 CPU 안에 있는 작은 저장 공간입니다. 계산은 레지스터에서만 하고, 메모리의 값은 레지스터로 읽어 온 뒤에 씁니다.

| 이름 | 원래 용어 | 용도 |
|---|---|---|
| `x0`~`x30` | e**x**tended word (64비트) | 64비트 범용 레지스터 31개 |
| `w0`~`w30` | **w**ord (32비트) | `x0`~`x30` 의 아래쪽 32비트. `w`에 쓰면 위쪽 32비트는 0이 됨 |
| `xzr`, `wzr` | **Z**ero **R**egister | 읽으면 항상 0, 쓰면 버려짐 |
| `sp` | **S**tack **P**ointer | 스택 포인터. 16의 배수여야 함 |
| `pc` | **P**rogram **C**ounter | 실행 중인 명령의 주소. 직접 쓸 수 없고 분기 명령으로 바꿈 |
| `x30` (`lr`) | **L**ink **R**egister | 함수가 끝나면 돌아갈 주소 |
| N, Z, C, V 플래그 | **N**egative, **Z**ero, **C**arry, o**V**erflow | `cmp`의 결과. 조건 분기가 사용 |

### x와 w에 들어가는 값

레지스터는 비트만 담습니다. 그 값이 숫자인지 주소인지는 값을 쓰는 명령이 정합니다.

| | `x0`~`x30` | `w0`~`w30` |
|---|---|---|
| 크기 | 64비트 (8바이트) | 32비트 (4바이트) |
| 부호 없는 정수 | 0 ~ 2^64-1 | 0 ~ 2^32-1 |
| 부호 있는 정수 | -2^63 ~ 2^63-1 | -2^31 ~ 2^31-1 |
| Rust 타입 | `u64`, `i64`, `usize`, 포인터 | `u32`, `i32`, `u8`, `bool` 등 |

`w0`은 별도의 레지스터가 아니라 `x0`의 아래쪽 절반을 부르는 이름입니다. 그래서 한쪽을 바꾸면 다른 쪽도 바뀝니다.

```asm
ldr     x0, =0x1122334455667788
mov     w1, w0          // w1 = 0x55667788 (아래쪽만 읽음)
mov     w0, #1          // x0 = 1 (위쪽 32비트는 0이 됨)
```

주소는 64비트이므로 항상 `x`에 넣습니다. `w`는 32비트 값을 다룰 때 씁니다. Pi 4의 장치 레지스터는 대부분 32비트라서 `ldr w1, [x0]`처럼 4바이트만 읽습니다. `x1`로 읽으면 옆에 있는 장치 레지스터까지 읽게 됩니다.

### sp는 실제로 두 개

EL1에서 `sp`라는 이름은 `SPSel` 레지스터의 값에 따라 다른 레지스터를 가리킵니다.

| `SPSel` | `sp`의 실체 | 이 커널에서의 용도 |
|---|---|---|
| 0 | `SP_EL0` | 평소의 코드 (태스크마다 다른 스택) |
| 1 | `SP_EL1` | 예외 처리 (코어마다 하나) |

예외가 나면 CPU가 자동으로 `SPSel`을 1로 바꿉니다. 그래서 평소의 스택이 망가져도 예외를 처리할 수 있습니다. 자세한 내용은 [v0.4 가이드 4장](GUIDE_0.4.md#4-예외-전용-스택)에 있습니다.

---

## 3. 기본 명령

명령은 대부분 `명령 결과, 입력1, 입력2` 순서입니다. `#`이 붙은 것은 숫자입니다. 표의 "원래 용어"는 약어를 풀어 쓴 것이고, 굵은 글자가 명령 이름에 쓰인 부분입니다.

### 값 넣기와 계산

| 명령 | 원래 용어 | 뜻 |
|---|---|---|
| `mov x0, #3` | **Mov**e | `x0 = 3` |
| `movz x0, #0x0800` | **Mov**e wide with **Z**ero | `x0 = 0x0800`. 나머지 비트는 0 |
| `movk x0, #0x30d0, lsl #16` | **Mov**e wide with **K**eep, **L**ogical **S**hift **L**eft | 비트 16~31만 `0x30d0`으로 바꾸고 나머지는 유지 |
| `add x0, x0, x1` / `sub` | **Add** / **Sub**tract | 더하기 / 빼기 |
| `madd x1, x0, x2, x1` | **M**ultiply-**Add** | `x1 = x0 * x2 + x1` |
| `and x0, x0, #0b11` / `orr` | Bitwise **AND** / Bitwise **OR** | 비트 AND / 비트 OR |

명령 하나는 항상 4바이트라서 64비트 숫자가 통째로 들어가지 않습니다. 그래서 큰 숫자는 `movz`와 `movk`로 **16비트씩** 나눠 넣습니다. 넣을 자리는 `lsl`로 0, 16, 32, 48 중에서 고릅니다. 64비트를 모두 채우려면 명령이 네 개 필요합니다.

```asm
movz    x0, #0x7788             // 비트 0~15. 나머지 비트는 모두 0이 됨
movk    x0, #0x5566, lsl #16    // 비트 16~31
movk    x0, #0x3344, lsl #32    // 비트 32~47
movk    x0, #0x1122, lsl #48    // 비트 48~63 → x0 = 0x1122334455667788
```

값이 0인 조각은 `movz`가 이미 0으로 만들었으므로 건너뜁니다. boot.s가 `SCTLR_EL1`에 넣는 값은 `0x30d00800`이라 위쪽 32비트가 0이고, 그래서 명령 두 개로 끝납니다.

나눠 넣는 대신 `ldr x0, =값`([아래](#주소-구하기))을 쓸 수도 있습니다.

### 비트 조작

시스템 레지스터는 64비트 안에 여러 설정을 모아 둡니다. 그래서 값 전체가 아니라 **몇 비트만** 읽거나 바꿀 일이 많습니다. 비트 번호는 오른쪽 끝이 0번이고, "비트 3:2"는 3번과 2번 비트를 뜻합니다.

숫자는 세 가지 방법으로 적습니다.

| 표기 | 뜻 | 예 |
|---|---|---|
| `0b` | 2진수. 비트를 그대로 적음 | `0b11` = 비트 1과 0이 1 |
| `0x` | 16진수. 한 자리가 비트 4개 | `0x3c5` = `0b0011_1100_0101` |
| `값 << n` | 값을 왼쪽으로 n칸 옮김 | `1 << 31` = 비트 31만 1, `2 << 2` = `0b1000` |

`#(1 << 31)`의 `<<`는 CPU가 아니라 어셈블러가 미리 계산합니다. 숫자 `0x80000000`을 적은 것과 같고, 몇 번 비트인지 알아보기 쉽습니다.

**일부만 꺼내기: `and`.** 두 비트가 모두 1일 때만 1이 됩니다. 원하는 자리만 1인 값(마스크)과 `and` 하면 나머지는 0이 됩니다.

```asm
mrs     x1, MPIDR_EL1       // 예: 0x80000002 (코어 2)
and     x1, x1, #0b11       // 비트 1:0만 남김 → x1 = 2
```

**일부만 켜기: `orr`.** 하나라도 1이면 1이 됩니다. 마스크가 1인 자리는 켜지고, 0인 자리는 원래 값을 유지합니다. 시스템 레지스터의 일부만 바꿀 때는 `enable_mmu`처럼 읽고, 고치고, 다시 씁니다.

```asm
mrs     x0, SCTLR_EL1       // 읽기
ldr     x1, =0x100d         // 비트 0(MMU), 2(데이터 캐시), 3(스택 정렬 검사), 12(명령 캐시)
orr     x0, x0, x1          // 네 비트만 켜기
msr     SCTLR_EL1, x0       // 쓰기
```

**가운데 있는 값 읽기.** 예외 레벨은 `CurrentEL`의 비트 3:2에 있습니다. Rust 코드([cpu.rs](v0.5/kernel/src/arch/aarch64/cpu.rs))는 `(el >> 2) & 0b11`처럼 오른쪽으로 옮긴 뒤 두 비트만 남깁니다. boot.s는 값을 옮기는 대신 비교할 숫자를 옮깁니다. 나머지 비트가 모두 0이라서 가능한 방법입니다.

```asm
mrs     x0, CurrentEL       // EL2라면 0b1000
cmp     x0, #(2 << 2)       // 2 = 0b0010, (2 << 2)  = 0b1000
```

### 메모리 읽고 쓰기

| 명령 | 원래 용어 | 뜻 |
|---|---|---|
| `ldr x1, [x0]` | **L**oa**d** **R**egister | 주소 `x0`에서 8바이트를 읽어 `x1`에 |
| `ldr w1, [x0]` | **L**oa**d** **R**egister | 주소 `x0`에서 4바이트를 읽어 `w1`에 |
| `str xzr, [x0]` | **St**ore **R**egister | 주소 `x0`에 0을 8바이트로 쓰기 |
| `ldp x2, x3, [sp, #16]` | **L**oa**d** **P**air | 주소 `sp + 16`에서 레지스터 두 개를 한 번에 읽기 |
| `stp x2, x3, [sp, #16]` | **St**ore **P**air | 레지스터 두 개를 한 번에 쓰기 |

`[ ]` 안이 주소입니다. 주소를 계산하는 방법은 세 가지입니다.

| 표기 | 접근하는 주소 | 접근 후의 `x0` |
|---|---|---|
| `[x0, #16]` | `x0 + 16` | 그대로 |
| `[x0], #16` | `x0` | `x0 + 16` |
| `[x0, #-16]!` | `x0 - 16` | `x0 - 16` |

boot.s의 `stp xzr, xzr, [x0], #16`은 "16바이트를 0으로 채우고 다음 자리로 이동"을 명령 하나로 합니다.

### 주소 구하기

명령 하나는 4바이트라서 64비트 주소가 통째로 들어가지 않습니다. 그래서 `adr`와 `adrp`는 주소 대신 **지금 위치에서의 거리**를 명령에 담고, 실행할 때 주소를 계산해 레지스터에 넣습니다. 거리를 담는 자리는 둘 다 21비트(부호 1비트 + 20비트)이고, 세는 단위가 다릅니다.

- `adr`: 1바이트 단위로 셉니다. 2^20 × 1바이트 = ±1MB
- `adrp`: 4KB 페이지 단위로 셉니다. 2^20 × 4KB = ±4GB. 페이지의 시작 주소만 나오므로, 페이지 안의 위치(0~4095)는 `add`와 `:lo12:`로 더합니다.

`ldr x0, =이름`은 거리로 계산하지 않고, 메모리에 적어 둔 64비트 주소를 그대로 읽습니다. 이름이 아무리 멀어도 되지만 메모리를 한 번 읽습니다.

| 명령 | 원래 용어 | 뜻 | 한계 |
|---|---|---|---|
| `adr x0, 이름` | **Ad**d**r**ess | 지금 위치에서의 거리로 주소를 구함 | ±1MB 안 |
| `adrp x0, 이름` | **Ad**d**r**ess of **P**age | 주소가 속한 4KB 페이지의 시작을 구함 | ±4GB 안 |
| `add x0, x0, :lo12:이름` | **Add**, **lo**w **12** bits | `adrp`로 구한 값에 페이지 안의 위치(아래 12비트)를 더함 | `adrp`와 한 쌍 |
| `ldr x0, =이름` | **L**oa**d** **R**egister | 어셈블러가 근처에 적어 둔 값을 읽음 | 메모리를 한 번 읽음 |

### 분기

| 명령 | 원래 용어 | 뜻 |
|---|---|---|
| `b 이름` | **B**ranch | 그곳으로 이동 |
| `bl 이름` | **B**ranch with **L**ink | 돌아올 주소를 `x30`에 넣고 이동 (함수 호출) |
| `br x20` | **B**ranch to **R**egister | `x20`에 있는 주소로 이동 |
| `ret` | **Ret**urn | `x30`에 있는 주소로 이동 (함수 끝) |
| `cbz x1, 이름` / `cbnz` | **C**ompare and **B**ranch on **Z**ero / on **N**on**z**ero | `x1`이 0이면 / 0이 아니면 이동 |
| `cmp x0, x1` | **C**o**mp**are | 두 값을 비교해 플래그에 기록 |
| `b.eq` / `b.hi` / `b.hs` | **B**ranch if **Eq**ual / **Hi**gher / **H**igher or **S**ame | 직전의 `cmp`에서 `x0`이 같으면 / 크면 / 크거나 같으면 이동 (부호 없는 비교) |

---

## 4. 함수 호출과 스택

Rust와 어셈블리가 서로를 부르려면 레지스터를 쓰는 약속이 같아야 합니다. 이 약속을 **AAPCS64**라고 하고, Rust에서는 `extern "C"`가 이 약속을 따릅니다.

| 레지스터 | 약속 |
|---|---|
| `x0`~`x7` | 인자를 순서대로 전달. 결과는 `x0` |
| `x0`~`x18` | 함수가 마음대로 바꿔도 됨. 필요하면 **부르는 쪽**이 저장 |
| `x19`~`x28` | 바꿨다면 돌아가기 전에 **불린 함수**가 되돌림 |
| `x29` | 프레임 포인터. `x19`~`x28`처럼 되돌려야 함 |
| `x30` | 돌아갈 주소 |

예를 들어 exceptions.s는 `x0`에 벡터 번호, `x1`에 저장한 레지스터의 주소를 넣고 `handle_exception(vector, context)`를 부릅니다.

**예외는 함수 호출이 아닙니다.** 아무 명령 사이에나 끼어들므로 중단된 코드가 레지스터를 미리 저장할 수 없습니다. 그래서 exceptions.s는 약속과 관계없이 `x0`~`x30`을 모두 저장합니다.

### 스택

스택은 높은 주소에서 낮은 주소로 자랍니다. 자리를 만들 때는 `sp`를 빼고, 돌려줄 때는 더합니다.

```asm
sub     sp, sp, #32         // 32바이트 자리 만들기
stp     x0, x1, [sp]        // 저장
ldp     x0, x1, [sp]        // 되돌리기
add     sp, sp, #32         // 자리 돌려주기
```

`sp`가 16의 배수가 아닌 상태로 메모리에 접근하면 `misaligned SP` 예외가 납니다.

---

## 5. 시스템 레지스터

CPU의 설정과 상태를 담은 레지스터입니다. `ldr`이나 `mov`로는 접근할 수 없고 전용 명령을 씁니다.

| 명령 | 원래 용어 | 뜻 |
|---|---|---|
| `mrs x0, 이름` | **M**ove to **R**egister from **S**ystem register | 시스템 레지스터 → 범용 레지스터 (읽기) |
| `msr 이름, x0` | **M**ove to **S**ystem register from **R**egister | 범용 레지스터 → 시스템 레지스터 (쓰기) |

이름 끝의 `_EL1`은 그 레지스터를 쓸 수 있는 **가장 낮은 예외 레벨**입니다. 예외 레벨(EL)은 CPU의 권한 단계로, 숫자가 클수록 권한이 큽니다. 펌웨어는 커널을 EL2에서 시작하고, 커널은 EL1으로 내려가 실행됩니다.

시스템 레지스터는 **코어마다 따로** 있습니다. 그래서 같은 설정을 코어 4개가 각각 해야 합니다.

표의 "원래 용어"는 [3장](#3-기본-명령)처럼 굵은 글자가 이름에 쓰인 부분입니다. 여러 레지스터에 붙는 `_EL0`, `_EL1`, `_EL2`는 뺐습니다. `MPIDR`의 `ID`는 공식 이름에 나오지 않지만 **ID**entification(식별)을 뜻합니다.

### CPU 상태

| 레지스터 | 원래 용어 | 내용 |
|---|---|---|
| `CurrentEL` | **Current** **E**xception **L**evel | 현재 예외 레벨 (비트 3:2) |
| `MPIDR_EL1` | **M**ulti**p**rocessor Affinity **R**egister | 코어 번호 (Pi 4에서는 비트 1:0) |
| `MIDR_EL1` | **M**ain **ID** **R**egister | CPU의 종류 |
| `SPSel` | **S**tack **P**ointer **Sel**ect | `sp`로 쓸 레지스터 ([2장](#2-레지스터)) |
| `DAIF` | **D**ebug, SError(**A**synchronous), **I**RQ, **F**IQ | 예외를 막는 비트 4개: D(디버그), A(SError), I(IRQ), F(FIQ). 1이면 막음 |
| `DAIFSet`, `DAIFClr` | `DAIF` **Set** / `DAIF` **Cl**ea**r** | `DAIF`의 일부만 켜거나 끔. `msr DAIFClr, #0b0010`은 IRQ 허용 |

### 예외

| 레지스터 | 원래 용어 | 내용 |
|---|---|---|
| `VBAR_EL1` | **V**ector **B**ase **A**ddress **R**egister | 예외 벡터 표의 주소 |
| `ELR_EL1` | **E**xception **L**ink **R**egister | 예외가 끝나면 돌아갈 주소 |
| `SPSR_EL1` | **S**aved **P**rogram **S**tatus **R**egister | 예외가 나기 전의 CPU 상태 (플래그, `DAIF`, 예외 레벨) |
| `ESR_EL1` | **E**xception **S**yndrome **R**egister | 예외의 원인 |
| `FAR_EL1` | **F**ault **A**ddress **R**egister | 접근하려다 실패한 메모리 주소 |

### 메모리

| 레지스터 | 원래 용어 | 내용 |
|---|---|---|
| `SCTLR_EL1` | **S**ystem **C**on**t**ro**l** **R**egister | MMU와 캐시를 켜는 스위치 |
| `TTBR0_EL1` | **T**ranslation **T**able **B**ase **R**egister **0** | 페이지 테이블의 주소 |
| `TCR_EL1` | **T**ranslation **C**ontrol **R**egister | 가상 주소의 크기, 페이지의 크기 |
| `MAIR_EL1` | **M**emory **A**ttribute **I**ndirection **R**egister | 캐시 방식의 목록. 페이지 테이블은 이 목록의 번호를 씀 |

### 타이머

| 레지스터 | 원래 용어 | 내용 |
|---|---|---|
| `CNTFRQ_EL0` | **C**ou**nt**er-timer **Fr**e**q**uency | 카운터의 주파수 |
| `CNTPCT_EL0` | **C**ou**nt**er-timer **P**hysical **C**oun**t** | 현재 카운터 값 |
| `CNTP_CVAL_EL0` | **C**ou**nt**er-timer **P**hysical Timer **C**ompare**Val**ue | 카운터가 이 값이 되면 인터럽트 발생 |
| `CNTP_CTL_EL0` | **C**ou**nt**er-timer **P**hysical Timer **C**on**t**ro**l** | 타이머 켜기, 끄기 |

### EL2에서 EL1으로 내려갈 때만 쓰는 것

| 레지스터 | 원래 용어 | 내용 |
|---|---|---|
| `HCR_EL2` | **H**ypervisor **C**onfiguration **R**egister | EL1을 64비트로 실행할지, EL1의 동작을 EL2가 가로챌지 |
| `CNTHCTL_EL2`, `CNTVOFF_EL2` | **C**ou**nt**er-timer **H**ypervisor **C**on**t**ro**l** / **C**ou**nt**er-timer **V**irtual **Off**set | EL1의 타이머 사용 허용, 가상 카운터의 차이 |
| `VPIDR_EL2`, `VMPIDR_EL2` | **V**irtualization **P**rocessor **ID** **R**egister / **V**irtualization **M**ulti**p**rocessor **ID** **R**egister | EL1에서 `MIDR_EL1`, `MPIDR_EL1`을 읽으면 보일 값 |
| `SPSR_EL2`, `ELR_EL2` | `SPSR_EL1`, `ELR_EL1`과 같음 (EL2용) | `eret`으로 내려갈 때의 CPU 상태와 주소 |

**예: `HCR_EL2` 설정하기.** EL2는 원래 하이퍼바이저의 자리라서, `HCR_EL2`에는 EL1을 감시하는 스위치가 모여 있습니다. 그중 몇 개만 보면 다음과 같습니다.

| 비트 | 이름 | 원래 용어 | 1이면 | 이 커널 |
|---|---|---|---|---|
| 31 | `RW` | **R**egister **W**idth | EL1을 64비트(AArch64)로 실행. 0이면 32비트 | 1 |
| 13 | `TWI` | **T**rap **W**F**I** | EL1이 `wfi`로 잠들려 하면 EL2로 예외 발생 | 0 |
| 4 | `IMO` | **I**RQ **M**ask **O**verride | IRQ를 EL1이 아니라 EL2가 받음 | 0 |
| 0 | `VM` | **V**irtual **M**achine (공식 설명은 Virtualization enable) | EL1의 주소를 EL2의 페이지 테이블로 한 번 더 변환 | 0 |

이 커널은 하이퍼바이저를 쓰지 않으므로 `RW`만 켭니다. boot.s의 코드입니다.

```asm
mov     x0, #(1 << 31)      // RW만 1, 나머지는 모두 0
msr     HCR_EL2, x0
```

`orr`로 한 비트만 켜지 않고 값 전체를 씁니다. 펌웨어가 어떤 값을 남겼든 가로채기를 모두 끄기 위해서입니다. 여기서 쓴 값은 뒤에 나오는 `eret`으로 EL1에 내려갈 때 확실히 반영되므로 `isb`는 필요 없습니다.

비교를 위해, 하이퍼바이저라면 다음처럼 여러 비트를 함께 켭니다. 이 커널에는 없는 코드입니다.

```asm
ldr     x0, =((1 << 31) | (1 << 13) | (1 << 4))     // RW, TWI, IMO
msr     HCR_EL2, x0                                 // wfi와 IRQ를 EL2가 가로챔
```

이렇게 하려면 EL2의 벡터 표(`VBAR_EL2`)와 예외 처리 코드도 있어야 합니다. 이 커널은 준비하지 않았으므로 이 비트들을 켜면 첫 `wfi`나 IRQ에서 엉뚱한 곳으로 점프합니다.

이름이 `_EL2`로 끝나므로 EL1으로 내려간 뒤에는 읽을 수도 쓸 수도 없습니다. 시도하면 EL1에서 동기 예외가 납니다. 그래서 `eret` 전에 설정을 마쳐야 합니다.

**예: `VPIDR_EL2`, `VMPIDR_EL2` 설정하기.** EL2가 있으면 EL1에서 `MIDR_EL1`(CPU 종류), `MPIDR_EL1`(코어 번호)을 읽을 때 실제 값이 아니라 `VPIDR_EL2`, `VMPIDR_EL2`에 적힌 값이 대신 보입니다. 하이퍼바이저가 게스트 OS에게 실제와 다른 CPU 정보를 보여주려고 만든 기능이라서, 이름의 `V`는 **V**irtual입니다.

이 커널은 가상화를 쓰지 않지만 EL2를 거쳐 가는 이상 이 리다이렉션을 피할 수 없고, `VPIDR_EL2`/`VMPIDR_EL2`는 전원이 켜진 직후 값이 정해져 있지 않습니다. 그대로 두면 EL1에서 `MPIDR_EL1`을 읽어 코어 번호를 확인하는 코드([boot.s](v0.5/kernel/src/arch/aarch64/boot.s)의 코어 판별)가 엉뚱한 값을 받습니다. 그래서 내려가기 전에 진짜 값을 그대로 복사해 둡니다.

```asm
mrs     x0, MIDR_EL1
msr     VPIDR_EL2, x0      // EL1이 MIDR_EL1을 읽으면 이 값이 보이게
mrs     x0, MPIDR_EL1
msr     VMPIDR_EL2, x0      // EL1이 MPIDR_EL1을 읽으면 이 값이 보이게
```

가짜 값을 보여주는 기능 자체는 끌 수 없으니, 가짜 값을 진짜 값과 똑같이 맞춰서 EL1에서 봤을 때 차이가 없도록 만드는 방법입니다. `HCR_EL2`의 비트들과 달리 이 두 레지스터는 "기능을 끈다"가 아니라 "원래 값을 그대로 복원한다"는 용도로 씁니다.

---

## 6. 특수 명령

### 예외와 대기

| 명령 | 원래 용어 | 뜻 | 쓰는 곳 |
|---|---|---|---|
| `eret` | **E**xception **Ret**urn | `ELR`의 주소와 `SPSR`의 상태로 돌아감 | 예외 처리 끝, EL1으로 내려가기 |
| `svc #0` | **S**uper**v**isor **C**all | 일부러 예외를 일으킴 | 태스크가 쉬거나 끝날 때 |
| `wfi` | **W**ait **F**or **I**nterrupt | 인터럽트가 올 때까지 잠 | 할 일이 없는 코어 |
| `wfe` | **W**ait **F**or **E**vent | 이벤트가 올 때까지 잠 | 부팅을 기다리는 코어, 멈춘 코어 |
| `sev` | **S**end **Ev**ent | 모든 코어에 이벤트를 보냄 | 나머지 코어 깨우기 |
| `hlt #0xf000` | **H**a**lt** | QEMU에 요청을 보냄 (semihosting) | QEMU 종료 ([power.rs](v0.5/kernel/src/bsp/raspberrypi/power.rs)) |

`wfe`는 다른 이유로도 깨어날 수 있습니다. 그래서 항상 반복문 안에서 쓰고, 깨어나면 조건을 다시 확인합니다.

### 배리어

CPU는 빠르게 실행하려고 명령의 순서를 바꾸거나 결과를 늦게 반영합니다. 순서가 중요한 곳에는 배리어를 넣습니다.

| 명령 | 원래 용어 | 뜻 | 쓰는 곳 |
|---|---|---|---|
| `dsb sy` | **D**ata **S**ynchronization **B**arrier, full **Sy**stem | 앞의 메모리 접근과 캐시·TLB 정리가 모두 끝날 때까지 기다림 | 장치에 일을 시키기 전, 다른 코어를 깨우기 전 |
| `isb` | **I**nstruction **S**ynchronization **B**arrier | 다음 명령부터 새로 읽어 와 실행함. 앞에서 바꾼 시스템 레지스터가 확실히 반영됨 | MMU를 켠 직후, 타이머 설정 후 |

### 캐시와 TLB

| 명령 | 원래 용어 | 뜻 |
|---|---|---|
| `dc ivac, x0` | **D**ata **C**ache: **I**nvalidate by **V**irtual **A**ddress to point of **C**oherency | 주소 `x0`이 들어 있는 데이터 캐시 한 줄을 버림 |
| `ic iallu` | **I**nstruction **C**ache: **I**nvalidate **All** to point of **U**nification | 이 코어의 명령 캐시를 모두 버림 |
| `tlbi vmalle1` | **TLB** **I**nvalidate: by **VM**ID, **All**, **E**L**1** | 이 코어가 기억해 둔 주소 변환 결과(TLB)를 모두 버림 |

---

## 7. 어셈블러 문법

점(`.`)으로 시작하는 줄은 CPU 명령이 아니라 어셈블러에게 하는 지시입니다.

| 표기 | 뜻 |
|---|---|
| `// ...` | 주석 |
| `이름:` | 라벨. 그 자리의 주소에 이름을 붙임 |
| `.L이름:` | 이 파일 안에서만 쓰는 라벨. 심벌 목록에 나오지 않음 |
| `.global 이름` | 다른 파일(Rust 포함)에서 쓸 수 있게 함 |
| `.section .text._start` | 이어지는 코드를 넣을 섹션. [link.ld](v0.5/kernel/link.ld)가 이 섹션을 이미지의 맨 앞에 둠 |
| `.balign 0x80` | 주소가 0x80의 배수가 되도록 빈 곳을 채움 |
| `.equ 이름, 값` | 상수 |
| `.macro 이름 인자` ... `.endm` | 매크로. 본문에서는 `\인자`로 사용 |
| `.irp 변수, 값들` ... `.endr` | 값마다 본문을 한 번씩 반복 |
| `.ltorg` | `ldr x0, =값`의 값들을 이 자리에 적음 |

---

## 8. Rust와 연결하기

### 파일을 통째로 넣기: `global_asm!`

```rust
global_asm!(include_str!("exceptions.s"));
```

어셈블리에서 부르는 Rust 함수에는 `#[unsafe(no_mangle)]`과 `extern "C"`를 붙입니다. 앞의 것은 이름이 바뀌지 않게 하고, 뒤의 것은 [4장](#4-함수-호출과-스택)의 약속을 따르게 합니다.

Rust의 상수와 변수는 `const`와 `sym`으로 넘깁니다. [boot.rs](v0.5/kernel/src/arch/aarch64/boot.rs)는 스택 한 칸의 크기를, `enable_mmu`는 페이지 테이블의 주소를 이렇게 넘깁니다.

### 함수 안에 넣기: `asm!`

```rust
let mpidr: usize;
unsafe { asm!("mrs {}, MPIDR_EL1", out(reg) mpidr, options(nomem, nostack)) };
```

| 표기 | 뜻 |
|---|---|
| `{}` | 컴파일러가 고른 레지스터가 들어갈 자리 |
| `in(reg) 값` | 값을 레지스터에 넣고 시작 |
| `out(reg) 변수` | 끝난 뒤 레지스터의 값을 변수에 저장 |
| `out(reg) _` | 임시로 쓰고 버릴 레지스터 |
| `in("x0") 값` | 레지스터를 직접 지정 |
| `options(nostack)` | 스택을 쓰지 않음 |
| `options(nomem)` | 메모리를 읽거나 쓰지 않음 |
| `options(noreturn)` | 끝나지 않음 |

**`nomem`은 조심해서 써야 합니다.** 이것을 붙이면 컴파일러가 앞뒤의 메모리 접근을 이 명령 너머로 옮길 수 있습니다. 그래서 `dsb`, 인터럽트를 켜고 끄는 명령, `svc`에는 붙이지 않았습니다.

---

## 9. boot.s 읽기

[boot.s](v0.5/kernel/src/arch/aarch64/boot.s)에는 입구가 두 개 있고, EL1으로 내려가는 코드를 함께 씁니다. 파일 안의 `C:` 주석은 바로 아래 어셈블리와 같은 일을 하는 C 코드입니다.

```
코어 0   : _start           → x20 = .L_primary   ┐
                                                 ├→ .L_enter_el1 → x20의 주소로
코어 1~3 : _start_secondary → x20 = .L_secondary ┘
```

### EL1으로 내려가기

예외 레벨을 낮추는 방법은 `eret`뿐입니다. 그래서 예외를 처리하고 돌아가는 것처럼 꾸밉니다.

```asm
mov     x0, #0x3c5
msr     SPSR_EL2, x0        // "돌아갈" CPU 상태
msr     ELR_EL2, x20        // "돌아갈" 주소
eret
```

`0x3c5`는 다음을 뜻합니다.

| 비트 | 값 | 뜻 |
|---|---|---|
| 9~6 (D, A, I, F) | `1111` | 예외와 인터럽트를 모두 막음 |
| 3~0 | `0101` | EL1에서 `SP_EL1` 사용 |

새 태스크의 상태인 `0x244`([exceptions.rs](v0.5/kernel/src/arch/aarch64/exceptions.rs)의 `TASK_SPSR`)도 같은 방법으로 읽습니다. D와 F만 막고, `0100`이므로 EL1에서 `SP_EL0`을 씁니다.

### 코어 0: `.L_primary`

1. `.bss`를 0으로 채웁니다. `x0`은 현재 위치, `x1`은 끝입니다. `b.hs`로 끝에 닿았는지 확인합니다.
2. `SP_EL1`에 예외 전용 스택을 넣습니다.
3. `msr SPSel, #0`으로 바꾼 뒤 `sp`에 평소의 스택을 넣습니다. 같은 `mov sp, x0`이지만 이번에는 `SP_EL0`에 들어갑니다.
4. `b _start_rust`로 Rust에 넘어갑니다. 돌아올 일이 없으므로 `bl`이 아니라 `b`를 씁니다.

### 코어 1~3: `.L_secondary`

1. `SECONDARY_GATE`가 0이 아닐 때까지 `wfe`로 기다립니다.
2. `enable_mmu`를 부릅니다. 이때는 아직 스택이 없습니다. `bl`은 돌아올 주소를 스택이 아닌 `x30`에 넣으므로 문제가 없습니다.
3. 코어 번호로 자기 스택을 계산합니다. `madd x1, x0, x2, x1`은 `시작 주소 + 코어 번호 × 칸의 크기`입니다.
4. `b _start_secondary_rust`로 Rust에 넘어갑니다.

---

## 10. exceptions.s 읽기

### 벡터 표

예외가 나면 CPU는 `VBAR_EL1 + 정해진 위치`로 점프합니다. 표에는 주소가 아니라 **코드**가 들어 있습니다. 항목은 16개이고 하나가 0x80바이트(명령 32개)입니다.

| 위치 | 번호 | 예외가 난 곳 |
|---|---|---|
| `0x000`~ | 0~3 | 현재 EL, `SP_EL0` 사용 중 (평소의 커널) |
| `0x200`~ | 4~7 | 현재 EL, `SP_EL1` 사용 중 (예외 처리 중) |
| `0x400`~ | 8~11 | 낮은 EL, 64비트 |
| `0x600`~ | 12~15 | 낮은 EL, 32비트 |

각 묶음은 동기 예외, IRQ, FIQ, SError 순서입니다. 그래서 타이머 인터럽트는 1번, `svc`와 잘못된 메모리 접근은 0번입니다.

레지스터를 모두 저장하는 코드는 한 항목에 들어가기에 길어서, 각 항목은 번호만 `x0`에 넣고 `.L_exception_common`으로 갑니다. `x0`과 `x1`은 그 전에 저장합니다.

### 저장하는 순서

`sp`를 288만큼 빼서 자리를 만듭니다. 순서는 Rust의 `ExceptionContext`와 같아야 합니다.

| 위치 | 내용 |
|---|---|
| `sp + 0` | `x0`, `x1` |
| `sp + 16` ~ `sp + 224` | `x2`~`x29` (두 개씩) |
| `sp + 240` | `x30`, `ELR_EL1` |
| `sp + 256` | `SPSR_EL1`, `ESR_EL1` |
| `sp + 272` | `FAR_EL1`, `SP_EL0` |

### 되돌리는 순서

1. `SP_EL0`, `SPSR_EL1`, `ELR_EL1`을 먼저 되돌립니다. 이때 `x1`, `x2`를 임시로 씁니다.
2. `x30`부터 거꾸로 되돌리고, 임시로 쓴 `x1`과 `x2`는 마지막에 되돌립니다.
3. `sp`를 되돌리고 `eret`으로 돌아갑니다.

`handle_exception`이 저장된 값을 다른 태스크의 것으로 바꿨다면, 같은 코드가 그 태스크로 돌아갑니다. 태스크 전환에 어셈블리가 더 필요하지 않은 이유입니다. ([v0.5 가이드 3장](GUIDE_0.5.md#3-태스크-바꾸기))

---

## 11. enable_mmu 읽기

[mmu.rs](v0.5/kernel/src/arch/aarch64/mmu.rs)의 끝에 있습니다. 순서가 중요한 코드입니다.

| 순서 | 명령 | 이유 |
|---|---|---|
| 1 | `msr MAIR_EL1`, `TCR_EL1`, `TTBR0_EL1` | 켜기 전에 설정을 모두 마침 |
| 2 | `isb` | 위의 설정을 반영 |
| 3 | `tlbi vmalle1`, `ic iallu` | 옛 주소 변환 결과와 명령 캐시를 버림 |
| 4 | `dsb sy`, `isb` | 버리는 일이 끝날 때까지 기다림 |
| 5 | `mrs` → `orr` → `msr SCTLR_EL1` | 다른 비트는 그대로 두고 MMU와 캐시만 켬 |
| 6 | `isb` | 다음 명령부터 MMU를 거침 |

MMU를 켜는 순간에도 다음 명령은 같은 주소에서 읽어야 합니다. 이 커널은 가상 주소와 물리 주소를 같게 연결했으므로 그대로 이어서 실행됩니다.

---

## 12. 직접 확인하기

아래 명령은 프로젝트의 최상위 폴더에서 PowerShell로 실행합니다.

### 컴파일된 코드 보기

```powershell
cargo xtask build
$objdump = (Get-ChildItem "$(rustc --print sysroot)\lib\rustlib\*\bin\llvm-objdump.exe").FullName
$kernel = "target\aarch64-unknown-none-softfloat\release\kernel-v0-5"
& $objdump -d --no-show-raw-insn --disassemble-symbols=enable_mmu $kernel   # 함수 하나
& $objdump -d --no-show-raw-insn $kernel > kernel.asm                       # 전체
```

`kernel.asm`은 다 본 뒤에 지우세요. 소스와 다르게 보이는 곳이 있습니다.

| 소스 | 결과 | 이유 |
|---|---|---|
| `ldr x1, ={flags}` | `mov x1, #0x100d` | 명령 하나에 들어가는 값이라 어셈블러가 바꿈 |
| `adrp` + `add` | `nop` + `adr` | 가까운 주소라 링커가 바꿈 |
| `supervisor_call(Call::Yield, 0)` | `mov x0, xzr` / `mov x1, xzr` / `svc #0` | 함수를 부르지 않고 그 자리에 펼침 (인라인) |

이름이 `_RNv...`인 것은 Rust 함수입니다. 컴파일러가 모듈 경로를 포함해 이름을 바꾼 것입니다. (맹글링)

### 예외 기록 보기

```powershell
cargo xtask qemu -d int -D int.log
```

`shutdown`으로 끝낸 뒤 `int.log`를 열면 예외가 모두 기록되어 있습니다. 1ms마다 쌓이므로 짧게 실행하세요. 다음은 기록의 일부입니다. 주소는 빌드마다 다릅니다.

```
Exception return from AArch64 EL2 to AArch64 EL1 PC 0x8006c     ← boot.s의 eret

Taking exception 2 [SVC] on CPU 1
...with ESR 0x15/0x56000000                                     ← 원인: 0x15 = svc
...with SPSR 0x244                                              ← 태스크의 상태
...with ELR 0x827b4                                             ← svc의 다음 명령
...to EL1 PC 0x8b800 PSTATE 0x3c5                               ← 벡터 0번
```

같은 기록에서 IRQ는 `0x8b880`으로 갑니다. 벡터 표의 시작(`0x8b800`)에서 0x80바이트 뒤, 곧 1번 항목입니다.

### 더 알아보기

- [Arm Architecture Reference Manual](https://developer.arm.com/documentation/ddi0487/latest): 모든 명령과 시스템 레지스터의 공식 설명
- [AAPCS64](https://github.com/ARM-software/abi-aa/blob/main/aapcs64/aapcs64.rst): 함수 호출 약속
- [Rust Reference: Inline assembly](https://doc.rust-lang.org/reference/inline-assembly.html): `asm!`, `global_asm!`의 문법

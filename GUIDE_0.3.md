# v0.3 가이드: 예외와 인터럽트

v0.3은 v0.2의 셸에 세 가지를 더한 커널입니다.

- **예외 벡터:** 커널에 오류가 나면 조용히 멈추지 않고 원인을 출력합니다.
- **EL1에서 실행:** 하이퍼바이저 권한(EL2)에서 커널 권한(EL1)으로 내려갑니다.
- **타이머 인터럽트:** 1ms마다 신호를 받습니다. 덕분에 입력을 기다리는 동안 CPU가 쉽니다.

1. [실행하기](#1-실행하기)
2. [코드 실행 과정](#2-코드-실행-과정)
3. [직접 바꿔 보기](#3-직접-바꿔-보기)

화면, USB, 셸은 [GUIDE_0.2.md](GUIDE_0.2.md)에서 설명했습니다. 여기서는 새로 생긴 부분만 다룹니다.

> **검증 상태:** QEMU 11.2.0(`raspi4b`)에서는 동작을 확인했습니다. 실제 보드에서는 아직 확인하지 않았습니다.

---

## 1. 실행하기

v0.3의 코드는 [v0.3](v0.3/) 폴더에 있습니다. **이 문서의 명령은 `v0.3` 폴더에서 실행합니다.**

```powershell
cd v0.3
cargo xtask qemu        # 터미널로 입출력
cargo xtask qemu -device qemu-xhci,id=x,bus=pcie.1 -device usb-kbd,bus=x.0 -display gtk   # 화면과 USB 키보드
```

실제 보드에서 실행하는 방법은 [v0.2 가이드 2장](GUIDE_0.2.md#2-실제-raspberry-pi-4에서-실행하기)과 같습니다. `cargo xtask deploy`만 `v0.3` 폴더에서 실행하세요.

### 확인할 것

부팅 메시지에서 두 줄이 달라졌습니다.

```
  exception level : EL1
  timer interrupt : 1000 Hz
```

**`uptime`** 은 타이머 인터럽트가 온 횟수도 보여 줍니다. 두 번 실행해 보면 1초에 1000씩 늘어납니다.

```
> uptime
3.482s, 3120 timer interrupts
```

**`crash`** 는 일부러 CPU 예외를 일으킵니다. 원인과 레지스터를 출력하고 멈춥니다. QEMU는 종료 코드 1로 끝나고, 실제 보드는 전원을 다시 켜야 합니다.

```
> crash

[CPU EXCEPTION] data abort (alignment fault)
  vector : synchronous, current EL
  ESR    : 0x0000000096000021  cause
  ELR    : 0x000000000008493c  instruction address
  FAR    : 0x000000000007f4f1  memory address
  SPSR   : 0x0000000060000245  CPU state
  x0  000000000007f520  x1  000000000007f85d  x2  0000000000000000
  ...
```

작업 관리자에서 QEMU의 CPU 사용량도 비교해 보세요. v0.2는 코어 하나를 계속 다 쓰지만, v0.3은 입력을 기다리는 동안 거의 쓰지 않습니다. (개발 PC에서 측정한 값은 코어 하나의 102%와 6%입니다.)

### 문제 해결

| 증상 | 확인할 것 |
|---|---|
| `timer interrupt : error: not received` | 인터럽트가 CPU까지 오지 않는 것입니다. 셸은 v0.2처럼 쉬지 않고 확인하는 방식으로 계속 동작합니다. |
| `[CPU EXCEPTION] SError` | 장치나 메모리가 접근을 거부했다는 뜻입니다. 늦게 보고되므로 `ELR`은 실제 원인보다 뒤의 명령일 수 있습니다. v0.2에서는 이 오류가 보이지 않았습니다. |
| 메시지 없이 멈춤 | 스택 포인터가 망가지면 상태를 저장할 곳이 없어 메시지를 출력하지 못합니다. |

---

## 2. 코드 실행 과정

### 전체 흐름

```
_start (EL2)                   boot.s         코어 0만 진행
  │   eret
  ▼
.L_el1 (EL1)                   boot.s         .bss 초기화, 스택 설정
  ▼
kernel_main                    main.rs
  ├─ Pl011::init()
  ├─ exceptions::init()        벡터 표 등록        ← 새로 추가
  ├─ 화면, 보드 정보, USB       v0.2와 같음
  ├─ interrupts::init()        GIC와 타이머 켜기    ← 새로 추가
  └─ shell::run()              입력이 없으면 wfi로 쉼
          ▲
          │ 1ms마다 끼어들었다가 돌아감
     타이머 인터럽트 → 벡터 표 → handle_exception → interrupts::handle
```

### 2.1 EL2에서 EL1으로 ([boot.s](v0.3/kernel/src/arch/aarch64/boot.s))

ARM CPU에는 권한 단계가 있습니다. 숫자가 클수록 권한이 높습니다.

| 단계 | 보통 실행되는 것 |
|---|---|
| EL0 | 응용 프로그램 |
| **EL1** | **운영체제 커널** |
| EL2 | 하이퍼바이저 (가상 머신 관리) |
| EL3 | 보안 펌웨어 |

펌웨어는 커널을 EL2에서 시작합니다. 커널은 원래 EL1에서 실행되도록 설계되었고, 나중에 응용 프로그램(EL0)을 실행할 때도 EL1이 자연스럽습니다. 그래서 내려갑니다.

1. **EL1의 환경을 정합니다.** 64비트로 실행하고(`HCR_EL2`), 타이머를 직접 쓰게 하고(`CNTHCTL_EL2`), MMU와 캐시는 끈 상태로 둡니다(`SCTLR_EL1`).
2. **돌아갈 곳을 꾸밉니다.** 아래 단계로 내려가는 방법은 "예외 처리를 마치고 돌아가기"뿐입니다. 그래서 EL1에서 온 예외를 처리한 것처럼 `SPSR_EL2`(돌아갈 상태)와 `ELR_EL2`(돌아갈 주소)를 채웁니다.
3. **`eret`를 실행합니다.** CPU가 EL1으로 바뀌며 `.L_el1`부터 이어집니다.

### 2.2 예외 벡터 ([exceptions.s](v0.3/kernel/src/arch/aarch64/exceptions.s), [exceptions.rs](v0.3/kernel/src/arch/aarch64/exceptions.rs))

**예외**는 CPU가 하던 일을 멈추고 정해진 코드로 점프하는 것입니다. 점프할 곳을 모아 둔 표가 **벡터 표**이고, 그 주소를 `VBAR_EL1`에 등록합니다. v0.2까지는 이 표가 없어서 예외가 나면 엉뚱한 주소로 점프해 멈춘 것처럼 보였습니다.

표의 항목은 16개입니다. 예외가 생긴 곳 4가지 × 종류 4가지입니다.

| 종류 | 뜻 | 이 커널의 처리 |
|---|---|---|
| 동기 | 방금 실행한 명령의 오류 | 상태 출력 후 멈춤 |
| IRQ | 장치의 인터럽트 | 처리하고 하던 일로 돌아감 |
| FIQ | 우선 처리하는 인터럽트 | 쓰지 않음. 오면 오류로 처리 |
| SError | 늦게 보고되는 메모리 오류 | 상태 출력 후 멈춤 |

예외는 **아무 명령 사이에나** 끼어듭니다. 그래서 어셈블리 코드가 먼저 모든 범용 레지스터를 스택에 저장하고, Rust 함수 `handle_exception()`을 부른 뒤, 되돌려 놓고 `eret`로 돌아갑니다. 하나라도 빠뜨리면 중단됐던 코드가 엉뚱한 값으로 계산을 이어 갑니다.

원인은 레지스터에 남습니다.

- `ESR_EL1`: 예외의 종류와 자세한 이유. `Cause`가 읽을 수 있는 말로 바꿉니다.
- `ELR_EL1`: 예외가 난 명령의 주소
- `FAR_EL1`: 접근하려던 메모리 주소. 메모리 접근 오류에서만 의미가 있습니다.

`crash`는 8로 나누어떨어지지 않는 주소에서 8바이트를 읽습니다. MMU가 꺼져 있으면 CPU가 모든 메모리를 장치처럼 다루기 때문에 이런 접근은 오류가 됩니다. 위의 예에서도 `FAR`가 `...f1`로 끝납니다.

### 2.3 타이머 인터럽트가 오기까지 ([gic.rs](v0.3/kernel/src/drivers/gic.rs), [timer.rs](v0.3/kernel/src/arch/aarch64/timer.rs), [interrupts.rs](v0.3/kernel/src/interrupts.rs))

세 곳을 모두 켜야 인터럽트가 옵니다.

```
타이머 ─────────→ GIC-400 ─────────→ CPU
"시간이 됐다"      "30번이 왔다"       DAIF의 I 비트가 0이면 받음
CNTP_CTL_EL0      gic::enable(30)     enable_interrupts()
```

- **타이머:** 카운터가 `CNTP_CVAL_EL0`의 값에 이르면 신호를 켭니다. 알람 시계와 같습니다.
- **GIC-400:** 여러 장치의 인터럽트를 모아 번호를 붙여 CPU에 전달합니다. EL1 물리 타이머는 30번입니다.
- **CPU:** 부팅할 때 막아 둔 인터럽트를 마지막에 허용합니다.

인터럽트가 오면 `interrupts::handle()`이 네 단계로 처리합니다.

1. GIC에서 번호를 읽습니다. (`acknowledge`)
2. 다음 알람을 1ms 뒤로 옮깁니다. 이때 타이머의 신호가 꺼집니다. 옮기지 않으면 돌아가자마자 같은 인터럽트가 다시 옵니다.
3. 틱 수를 1 늘립니다.
4. GIC에 끝났다고 알립니다. (`finish`)

다음 알람은 "지금"이 아니라 **직전 알람**에 1ms를 더해 정합니다. 지금을 기준으로 하면 처리하는 데 걸린 시간만큼 계속 밀립니다.

`interrupts::init()`은 켠 뒤에 틱이 실제로 오는지 확인합니다. 오지 않는데 CPU를 재우면 영원히 깨어나지 않기 때문입니다.

### 2.4 쉬면서 기다리기 ([input.rs](v0.3/kernel/src/shell/input.rs))

v0.2의 `read_byte()`는 입력이 올 때까지 쉬지 않고 반복했습니다. 이제는 입력이 없으면 `interrupts::idle()`이 `wfi`(wait for interrupt) 명령으로 CPU를 재웁니다. 1ms 뒤 타이머 인터럽트가 깨우면 입력을 다시 확인합니다.

1ms로 정한 이유는 시리얼 때문입니다. 수신 버퍼는 16바이트이고, 115200 baud에서는 1ms에 약 12바이트가 들어옵니다. 더 오래 자면 버퍼가 넘칠 수 있습니다.

키보드와 시리얼은 아직 인터럽트를 쓰지 않습니다. 깨어날 때마다 새 입력이 있는지 묻습니다.

### 2.5 인터럽트 처리기에서 조심할 것

처리기는 다른 코드가 일하던 중간에 실행됩니다. 그래서 두 가지 규칙을 지킵니다.

- **함께 쓰는 값은 원자적 변수로만 다룹니다.** 틱 수 `TICKS`는 처리기만 바꾸고 다른 코드는 읽기만 합니다.
- **`println!`을 쓰지 않습니다.** 셸이 출력하던 줄 중간에 글자가 섞이기 때문입니다. (멈추기 직전의 오류 메시지는 예외입니다.)

### 2.6 코드 읽는 순서

1. [boot.s](v0.3/kernel/src/arch/aarch64/boot.s): EL1으로 내려가기
2. [exceptions.s](v0.3/kernel/src/arch/aarch64/exceptions.s) → [exceptions.rs](v0.3/kernel/src/arch/aarch64/exceptions.rs): 벡터 표와 오류 출력
3. [interrupts.rs](v0.3/kernel/src/interrupts.rs) → [gic.rs](v0.3/kernel/src/drivers/gic.rs) → [timer.rs](v0.3/kernel/src/arch/aarch64/timer.rs): 인터럽트

### v0.2와 비교하기

프로젝트의 최상위 폴더에서 실행하면 바뀐 부분만 볼 수 있습니다.

```powershell
git diff --no-index v0.2/kernel v0.3/kernel
```

---

## 3. 직접 바꿔 보기

**1. 다른 예외 일으키기.** [exceptions.rs](v0.3/kernel/src/arch/aarch64/exceptions.rs)의 `trigger()`에서 `asm!` 부분을 `asm!("brk #1");`로 바꾸면 원인이 `BRK instruction`으로 나옵니다. `asm!("udf #0");`은 `undefined instruction`입니다.

**2. 틱 간격 바꾸기.** [interrupts.rs](v0.3/kernel/src/interrupts.rs)의 `TICKS_PER_SECOND`를 `100`으로 바꾸고 `uptime`을 확인합니다. 10ms마다 깨어나므로, 터미널에 긴 글을 붙여넣으면 글자가 더 많이 빠질 수 있습니다.

**3. 인터럽트가 없을 때 보기.** `TIMER_INTERRUPT`를 `29`로 바꾸면 `error: not received`가 나옵니다. 그래도 셸은 동작합니다.

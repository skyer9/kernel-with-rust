# v0.1 가이드: 부팅 → 10초 대기 → 종료

v0.1은 운영체제 없이 **Raspberry Pi 4 모델 B**를 부팅해 시리얼로 글자를 출력하고, 10초를 센 뒤 스스로 종료하는 가장 작은 커널입니다.

이 문서는 다음 내용을 설명합니다.

1. [QEMU에서 실행하기](#1-qemu에서-실행하기)
2. [실제 Raspberry Pi 4에서 실행하기](#2-실제-raspberry-pi-4에서-실행하기)
3. [코드 실행 과정](#3-코드-실행-과정)
4. [v0.2에서 바뀐 파일](#v02에서-바뀐-파일)

> **검증 상태:** QEMU 11.2.0(`raspi4b`)에서는 동작을 확인했습니다. 실제 보드에서는 아직 확인하지 않았으므로, 2장은 문서와 코드를 근거로 한 절차입니다.

## 소스 코드 위치

v0.1의 코드는 [v0.1](v0.1/) 폴더에 있습니다. **이 문서의 명령은 모두 이 폴더에서 실행합니다.** 다른 폴더에서 실행하면 최신 버전인 v0.2가 빌드됩니다.

```powershell
cd v0.1
```

---

## 1. QEMU에서 실행하기

### 준비

```powershell
winget install Rustlang.Rustup
winget install SoftwareFreedomConservancy.QEMU
```

Rust를 설치한 뒤에는 터미널과 VS Code를 다시 실행하세요.
크로스 컴파일 타깃과 `llvm-tools`는 `rust-toolchain.toml`에 적혀 있어 rustup이 설치합니다.

### 실행

`v0.1` 폴더에서 실행합니다.

```powershell
cargo xtask qemu
```

이 명령은 커널을 QEMU용으로 빌드해 `target/v0.1/kernel8-qemu.img`를 만들고, 다음과 같이 QEMU를 실행합니다.

```
qemu-system-aarch64 -M raspi4b -serial stdio -display none -semihosting -kernel target/v0.1/kernel8-qemu.img
```

| 옵션 | 의미 |
|---|---|
| `-M raspi4b` | Raspberry Pi 4B 보드를 에뮬레이션 |
| `-serial stdio` | 보드의 시리얼 출력을 현재 터미널에 연결 |
| `-display none` | 화면 창을 띄우지 않음 |
| `-semihosting` | 커널이 QEMU에 종료를 요청할 수 있게 함 |
| `-kernel` | 실행할 커널 이미지 |

### 예상 출력

```
kernel-with-rust v0.1.0
  exception level : EL2
  timer frequency : 62500000 Hz

shutting down in 10s...
shutting down in 9s...
...
shutting down in 1s...
uptime 10.011s, bye!
```

### 확인할 것

- 카운트다운이 1초 간격으로 나온다.
- `bye!` 뒤에 QEMU가 저절로 끝나고 프롬프트로 돌아온다.
- 바로 이어서 `echo $LASTEXITCODE`를 실행하면 `0`이 나온다.

중간에 멈추려면 `Ctrl+C`를 누릅니다.

### 문제 해결

| 증상 | 해결 |
|---|---|
| `failed to start "qemu-system-aarch64"` | QEMU를 설치합니다. 다른 경로에 설치했다면 `$env:QEMU = "D:\...\qemu-system-aarch64.exe"`로 지정합니다. |
| `llvm-objcopy.exe not found` | `rustup component add llvm-tools` |
| 셸(`>`)이 나옴 | v0.2가 실행된 것입니다. `v0.1` 폴더에서 실행했는지 확인합니다. |
| 출력이 전혀 없음 | `cargo xtask qemu -d int`로 예외가 반복해서 발생하는지 확인합니다. |

---

## 2. 실제 Raspberry Pi 4에서 실행하기

### 준비물

- Raspberry Pi 4 모델 B, USB-C 전원 어댑터 (5V 3A)
- microSD 카드와 카드 리더
- USB-TTL 시리얼 케이블, **3.3V 신호용**
- 시리얼 터미널 프로그램 (PuTTY 등)

v0.1은 HDMI로 아무것도 출력하지 않습니다. 결과를 보려면 시리얼 케이블이 꼭 필요합니다.

### 2.1 SD 카드 만들기

Pi 3용으로 만든 SD 카드는 펌웨어 파일이 달라서 그대로 쓸 수 없습니다.

1. SD 카드를 **FAT32**로 포맷합니다. **카드의 내용이 모두 지워지므로** 필요한 파일은 먼저 백업하세요.
   32GB보다 큰 카드는 Windows 기본 포맷 창에 FAT32가 나오지 않을 수 있습니다. 그럴 때는 Raspberry Pi Imager의 지우기(Erase) 기능을 사용합니다.
2. 펌웨어 파일 3개를 받아 SD 카드에 넣습니다. 아래에서 `E:`는 실제 SD 카드의 드라이브 문자로 바꾸세요.

   ```powershell
   $sd = "E:\"
   foreach ($f in "start4.elf", "fixup4.dat", "bcm2711-rpi-4-b.dtb") {
       Invoke-WebRequest "https://github.com/raspberrypi/firmware/raw/master/boot/$f" -OutFile "$sd$f"
   }
   ```

3. 커널을 빌드해서 복사합니다.

   ```powershell
   cargo xtask deploy E:\
   ```

   실기기용 `kernel8.img`와 `config.txt`가 복사됩니다. 같은 이름의 파일은 덮어씁니다. 펌웨어 파일이 빠져 있으면 경고가 나옵니다.

SD 카드에는 다음 5개 파일이 있어야 합니다.

| 파일 | 역할 |
|---|---|
| `start4.elf` | GPU 펌웨어. 설정을 읽고 커널을 메모리에 올림 |
| `fixup4.dat` | `start4.elf`와 짝을 이루는 메모리 설정 데이터 |
| `bcm2711-rpi-4-b.dtb` | 보드의 하드웨어 구성 정보. 펌웨어가 읽음 |
| `config.txt` | 펌웨어 설정: 64비트 모드, 커널 파일 이름과 주소, 시리얼 클럭 |
| `kernel8.img` | 우리가 만든 커널 |

Pi 3에 필요했던 `bootcode.bin`은 필요 없습니다. Pi 4는 그 역할을 하는 부트로더가 보드의 EEPROM에 들어 있습니다.

복사가 끝나면 Windows에서 **꺼내기**를 한 뒤 카드를 뽑습니다.

### 2.2 시리얼 케이블 연결

**파이의 전원을 끈 상태에서** 연결합니다. TX와 RX는 서로 엇갈리게 연결합니다.

| 파이 핀 (헤더 번호) | 케이블 |
|---|---|
| GND (6번) | GND |
| GPIO14 / TXD (8번) | RX |
| GPIO15 / RXD (10번) | TX |

> **주의:** 케이블의 5V(VCC, 보통 빨간 선)는 연결하지 마세요. GPIO 핀은 3.3V용이라 5V가 들어가면 보드가 손상될 수 있습니다.

### 2.3 터미널 열고 전원 넣기

1. 케이블을 PC에 꽂고 **장치 관리자 → 포트(COM & LPT)** 에서 포트 번호(예: `COM3`)를 확인합니다.
2. 터미널을 **115200 baud, 8N1, 흐름 제어 없음**으로 엽니다. PuTTY라면 다음과 같습니다.

   ```powershell
   putty -serial COM3 -sercfg 115200,8,n,1,N
   ```

3. SD 카드를 꽂고 파이의 전원을 넣습니다. 출력은 부팅 직후 시작되므로 터미널을 먼저 열어 두어야 합니다.

### 2.4 예상 결과

QEMU와 같은 내용이 나오며, 두 가지가 다릅니다.

- `timer frequency`가 `54000000 Hz`입니다.
- `uptime`에는 커널이 시작되기 전의 시간이 포함될 수 있어 QEMU보다 클 수 있습니다.

`bye!` 뒤에는 보드가 다시 부팅하지 않고 멈춰 있어야 합니다.
**전원이 완전히 차단되는 것은 아니며** 전원 LED는 켜져 있을 수 있습니다. 이제 전원 케이블을 뽑아도 됩니다. 다시 실행하려면 전원을 뺐다가 꽂습니다.

### 문제 해결

| 증상 | 확인할 것 |
|---|---|
| 아무 출력도 없음 | TX/RX가 엇갈려 있는지, GND가 연결됐는지, COM 포트 번호가 맞는지, SD 카드에 5개 파일이 모두 있는지 확인합니다. |
| 초록색 LED가 규칙적으로 깜빡임 | [커널이 시작되기 전](#전원을-켜고-커널이-시작되기까지)에 실패했다는 신호입니다. 4번씩 깜빡이면 `start4.elf`를 찾지 못한 것입니다. 펌웨어 파일을 다시 받습니다. |
| 글자가 깨짐 | 터미널 속도가 115200인지, SD 카드의 `config.txt`에 `init_uart_clock=48000000`이 있는지 확인합니다. |
| `bye!` 뒤에 배너가 다시 나옴 | 펌웨어가 halt 요청을 처리하지 않고 재부팅한 것입니다. 펌웨어 파일 3개를 같은 버전으로 다시 받습니다. |
| QEMU에서만 됨 | `kernel8-qemu.img`를 복사하지 않았는지 확인합니다. 실기기에는 `deploy`가 복사하는 `kernel8.img`를 써야 합니다. |

---

## 3. 코드 실행 과정

### 한눈에 보기

v0.1은 **켜지고, 글자를 출력하고, 10초를 센 뒤, 스스로 꺼지는** 커널입니다. 운영체제가 해 주던 일을 직접 하는 것이 핵심입니다.

1. **펌웨어가 커널을 메모리에 올립니다.** GPU가 먼저 깨어나 SD 카드의 `kernel8.img`를 `0x80000`에 복사하고, CPU가 그 주소부터 실행하게 합니다. ([아래 설명](#전원을-켜고-커널이-시작되기까지))
2. **`_start`가 Rust를 실행할 환경을 만듭니다.** 코어 하나만 남기고, 전역 변수 영역을 0으로 채우고, 스택을 정합니다. ([3.2](#32-_start-첫-명령-boots))
3. **`kernel_main`이 본래 할 일을 합니다.** 시리얼을 준비해 글자를 출력하고, CPU의 카운터를 보면서 1초씩 10번 기다립니다. ([3.3](#33-uart-초기화-gpiors-uart_pl011rs) ~ [3.5](#35-10초-기다리기-timerrs))
4. **`power_off`가 종료합니다.** 실기기는 "다시 부팅하지 말고 멈춰라"라는 표시를 남기고 리셋하고, QEMU는 프로세스를 끝냅니다. ([3.6](#36-종료-powerrs))

**아직 없는 것:** 화면 출력, 키보드 입력, 인터럽트, 메모리 보호(MMU), 멀티코어. 화면과 키보드는 v0.2에서 추가합니다([로드맵](docs/ROADMAP.md)).

### 전원을 켜고 커널이 시작되기까지

우리 코드가 실행되기 전에 GPU가 먼저 일합니다. `start4.elf`는 우리 코드가 호출하지 않습니다. **보드의 EEPROM에 있는 부트로더가 SD 카드에서 찾아 실행합니다.** (공개된 부팅 방식을 정리한 것이며, 부트로더와 `start4.elf`의 소스는 공개되지 않았습니다.)

```
전원 ON
 │
 ├─ ① 부트 ROM            칩 안에 고정된 코드 (GPU가 실행)
 │      EEPROM에서 부트로더를 읽어 실행
 │
 ├─ ② EEPROM 부트로더      보드의 플래시 메모리에 저장됨 (GPU가 실행)
 │      RAM을 켜고, 부팅 순서 설정에 따라 SD 카드를 확인
 │      FAT 파티션의 start4.elf와 fixup4.dat를 RAM에 올리고 실행
 │
 ├─ ③ start4.elf          GPU 펌웨어 (GPU가 실행)
 │      config.txt를 읽고 kernel8.img를 0x80000에 올림
 │      ARM CPU의 리셋을 풂
 │
 └─ ④ _start              ARM이 실행하는 우리 코드
```

- **파일 이름으로 찾습니다.** 그래서 `start4.elf`는 SD 카드의 맨 위 폴더에 이 이름 그대로 있어야 합니다.
- **ARM용 프로그램이 아닙니다.** 안에는 GPU(VideoCore)의 명령어가 들어 있습니다.
- **커널이 시작된 뒤에도 계속 실행됩니다.** v0.1은 이 펌웨어에 부탁할 일이 없지만, v0.2는 화면과 USB를 켤 때 요청을 보냅니다.
- **Pi 3과 다른 점:** Pi 3은 ②의 부트로더가 SD 카드의 `bootcode.bin`이었고, 그것이 `start.elf`를 불러왔습니다.
- **QEMU는 ①~③을 건너뜁니다.** 커널을 직접 `0x80000`에 올리므로 펌웨어 파일이 필요 없습니다.

③에서 올릴 파일과 주소는 [config.txt](v0.1/boot/config.txt)의 `kernel`과 `kernel_address`가 정합니다. 링커 스크립트 [link.ld](v0.1/kernel/link.ld)는 `_start`를 이미지의 맨 앞에 두어, 첫 명령이 정확히 `0x80000`에 오게 합니다. ④의 [boot.s](v0.1/kernel/src/arch/aarch64/boot.s)는 코어 0만 남기고, 전역 변수 영역(`.bss`)을 0으로 채우고, 스택을 정한 뒤 Rust로 넘어갑니다. 자세한 내용은 [3.2](#32-_start-첫-명령-boots)에 있습니다.

### 전체 흐름

```
전원 ON
  │
  ▼
GPU 펌웨어       EEPROM 부트로더 → start4.elf → config.txt 읽기
  │              kernel8.img를 0x80000에 올리고 ARM 코어 시작
  ▼
_start           boot.s    코어 0만 진행, .bss 초기화, 스택 설정
  ▼
_start_rust      boot.rs   첫 Rust 함수
  ▼
kernel_main      main.rs   ① UART 초기화
  │                        ② 배너 출력
  │                        ③ 1초 대기 × 10
  │                        ④ 출력이 다 나갈 때까지 대기
  ▼
power_off        power.rs  실기기: 워치독 리셋 후 halt
                           QEMU: semihosting으로 프로세스 종료
```

### 3.1 빌드: Rust 코드가 `kernel8.img`가 되기까지

1. **컴파일:** `aarch64-unknown-none-softfloat` 타깃으로 빌드합니다. `none`은 운영체제가 없다는 뜻입니다. 표준 라이브러리는 쓸 수 없으므로 `#![no_std]`와 `#![no_main]`을 선언하고 `core`만 사용합니다.
2. **링크:** [v0.1/kernel/link.ld](v0.1/kernel/link.ld)가 메모리 배치를 정합니다. 펌웨어는 이미지의 첫 바이트부터 실행하므로 `_start`를 맨 앞인 `0x80000`에 둡니다.
3. **변환:** `llvm-objcopy`가 ELF 파일을 raw 바이너리로 바꿉니다. 펌웨어는 ELF를 해석하지 않고 파일을 그대로 메모리에 복사하기 때문입니다.

메모리는 다음과 같이 사용합니다.

```
0xFE00_0000 ~   주변장치 레지스터 (UART, GPIO, 워치독 등)
                ...
                .bss       0으로 초기화되는 전역 변수
                .data      초깃값이 있는 전역 변수
                .rodata    상수, 문자열
0x0008_0000     .text      코드 (_start가 맨 앞)
0x0008_0000 ↓   스택       아래 방향으로 자람
```

### 3.2 `_start`: 첫 명령 ([boot.s](v0.1/kernel/src/arch/aarch64/boot.s))

이 시점에는 스택이 없어서 Rust 함수를 실행할 수 없습니다. 그래서 어셈블리로 환경을 준비합니다. MMU와 캐시는 꺼져 있고, 권한은 하이퍼바이저 수준인 EL2입니다.

1. **코어 고르기:** `MPIDR_EL1`에서 코어 번호를 읽어, 0번이 아니면 `wfe` 루프에서 재웁니다. 여러 코어가 같은 스택을 쓰면 서로의 데이터를 망가뜨리기 때문입니다. 펌웨어가 코어 1~3을 미리 대기시키는 경우에도 안전하도록 두는 장치입니다.
2. **`.bss` 지우기:** Rust는 이 영역의 변수가 0이라고 가정합니다. 보통은 운영체제가 해 주는 일이지만 여기서는 직접 합니다.
3. **스택 설정:** `sp`를 `0x80000`으로 정합니다. 스택은 아래로 자라므로 위쪽에 있는 커널 코드와 겹치지 않습니다.
4. **Rust로 이동:** `_start_rust`로 점프하고, 이 함수가 `kernel_main`을 호출합니다. 돌아갈 곳이 없으므로 두 함수의 반환 타입은 `!`(반환하지 않음)입니다.

### 3.3 UART 초기화 ([gpio.rs](v0.1/kernel/src/drivers/gpio.rs), [uart_pl011.rs](v0.1/kernel/src/drivers/uart_pl011.rs))

`Pl011::init()`이 시리얼 포트를 준비합니다.

1. **핀 연결:** GPIO14와 15를 ALT0 기능으로 바꿔 PL011 UART에 연결하고, 풀업을 켭니다. 케이블이 없을 때 RX 핀의 신호가 흔들리지 않게 하기 위해서입니다.
2. **속도 설정:** UART 클럭 48MHz를 나눠 115200 baud를 만듭니다.
   `48,000,000 / (16 × 115,200) = 26.0417`이므로 정수부는 `26`, 소수부는 `0.0417 × 64 ≈ 3`입니다.
3. **형식 설정:** 8비트 데이터, 패리티 없음, 정지 비트 1개(8N1)로 정하고 FIFO와 송수신을 켭니다.

장치를 다루는 방법은 **특정 메모리 주소를 읽고 쓰는 것**뿐입니다(MMIO). 컴파일러가 이런 접근을 생략하지 않도록 [mmio.rs](v0.1/kernel/src/drivers/mmio.rs)에서 `read_volatile`과 `write_volatile`을 사용합니다.

### 3.4 `println!`이 글자를 내보내는 과정 ([console/mod.rs](v0.1/kernel/src/console/mod.rs))

```
println!("...")
  → console::_print        서식 처리 (core::fmt)
  → Pl011::write_str       '\n' 앞에 '\r' 추가
  → Pl011::write_byte      송신 FIFO에 자리가 날 때까지 기다린 뒤 1바이트 쓰기
```

`core::fmt::Write`를 구현하면 `{}` 같은 서식 기능은 `core`가 처리해 줍니다. 우리는 문자열을 내보내는 부분만 작성합니다.

### 3.5 10초 기다리기 ([timer.rs](v0.1/kernel/src/arch/aarch64/timer.rs))

ARM Generic Timer는 일정한 속도로 증가하는 카운터입니다.

- `CNTFRQ_EL0`: 1초에 증가하는 횟수 (실기기 54MHz, QEMU 62.5MHz)
- `CNTPCT_EL0`: 현재 카운터 값

`spin_for`는 시작할 때의 값을 기억하고, 목표만큼 증가할 때까지 반복해서 확인합니다. 주파수를 레지스터에서 읽으므로 QEMU와 실기기에서 모두 1초가 맞습니다.
CPU를 쉬게 하지 않는 단순한 방식(busy wait)이며, 타이머 인터럽트는 이후 버전에서 다룹니다.

### 3.6 종료 ([power.rs](v0.1/kernel/src/bsp/raspberrypi/power.rs))

먼저 `Pl011::flush()`로 마지막 글자까지 전송되기를 기다립니다. 바로 종료하면 FIFO에 남은 글자가 사라집니다.
그다음 `power_off()`를 호출합니다. 동작은 빌드할 때 cargo feature `qemu`로 정해집니다.

**실기기:** 라즈베리파이에는 소프트웨어로 전원을 끊는 회로가 없어서 펌웨어의 도움을 받습니다.

1. `PM_RSTS`에 `0x555`를 기록합니다. 펌웨어가 "부팅하지 말고 멈춰라"로 해석하는 값(partition 63)입니다.
2. `PM_WDOG`에 짧은 제한 시간을 설정합니다.
3. `PM_RSTC`에 전체 리셋을 요청합니다. 곧 워치독이 보드를 리셋합니다.
4. 다시 시작한 펌웨어가 `PM_RSTS`를 확인하고, 커널을 올리지 않고 멈춥니다.

**QEMU:** `hlt #0xf000` 명령으로 semihosting의 `SYS_EXIT`를 호출합니다. QEMU가 이를 받아 종료 코드 0으로 끝납니다.

### 3.7 오류가 났을 때 ([panic.rs](v0.1/kernel/src/panic.rs))

`panic!`이 발생하면 `[KERNEL PANIC]`과 함께 위치와 메시지를 출력합니다. 그 뒤 실기기는 그 자리에서 멈추고, QEMU는 종료 코드 1로 끝납니다.

잘못된 메모리 접근 같은 **CPU 예외**는 아직 처리하지 않습니다. 예외 벡터가 없어서 이때는 메시지 없이 멈춘 것처럼 보입니다.

### 3.8 코드 읽는 순서

코드를 직접 따라가 보려면 실행되는 순서대로 읽는 것이 좋습니다.

1. [boot.s](v0.1/kernel/src/arch/aarch64/boot.s): 첫 명령부터 Rust로 넘어가기까지
2. [main.rs](v0.1/kernel/src/main.rs): 커널이 하는 일 전체
3. [uart_pl011.rs](v0.1/kernel/src/drivers/uart_pl011.rs): 글자 출력
4. [timer.rs](v0.1/kernel/src/arch/aarch64/timer.rs): 시간 재기
5. [power.rs](v0.1/kernel/src/bsp/raspberrypi/power.rs): 종료

---

## 직접 바꿔 보기

[v0.1/kernel/src/main.rs](v0.1/kernel/src/main.rs)를 수정하고 `cargo xtask qemu`로 확인해 보세요.

- `SHUTDOWN_DELAY_SECS`를 `3`으로 바꿔 대기 시간 줄이기
- `Pl011::init()` 다음에 `println!`으로 원하는 문장 출력하기
- 카운트다운 앞에 `panic!("test");`를 넣고 패닉 메시지와 종료 코드 확인하기

---

## v0.2에서 바뀐 파일

같은 이름의 파일을 두 폴더에서 비교하면 커널이 어떻게 자랐는지 볼 수 있습니다.

| 파일 | v0.2에서 바뀐 점 |
|---|---|
| main.rs ([v0.1](v0.1/kernel/src/main.rs), [v0.2](v0.2/kernel/src/main.rs)) | 카운트다운 대신 화면, USB, 셸을 시작 |
| console/mod.rs ([v0.1](v0.1/kernel/src/console/mod.rs), [v0.2](v0.2/kernel/src/console/mod.rs)) | 화면에도 출력 |
| uart_pl011.rs ([v0.1](v0.1/kernel/src/drivers/uart_pl011.rs), [v0.2](v0.2/kernel/src/drivers/uart_pl011.rs)) | 입력을 받는 `read_byte` 추가 |
| timer.rs ([v0.1](v0.1/kernel/src/arch/aarch64/timer.rs), [v0.2](v0.2/kernel/src/arch/aarch64/timer.rs)) | 제한 시간이 있는 `wait_until` 추가 |
| cpu.rs ([v0.1](v0.1/kernel/src/arch/aarch64/cpu.rs), [v0.2](v0.2/kernel/src/arch/aarch64/cpu.rs)) | `data_sync_barrier` 추가 |
| power.rs ([v0.1](v0.1/kernel/src/bsp/raspberrypi/power.rs), [v0.2](v0.2/kernel/src/bsp/raspberrypi/power.rs)) | `reboot` 추가 |
| memory_map.rs ([v0.1](v0.1/kernel/src/bsp/raspberrypi/memory_map.rs), [v0.2](v0.2/kernel/src/bsp/raspberrypi/memory_map.rs)) | 메일박스, USB, PCIe 주소 추가 |

VS Code에서는 탐색기에서 두 파일을 함께 선택하고 오른쪽 클릭 → **선택한 항목 비교**를 누릅니다. 터미널에서는 다음과 같이 비교합니다.

```powershell
git diff --no-index v0.1/kernel/src/main.rs v0.2/kernel/src/main.rs   # 프로젝트 폴더에서 실행
```

> `v0.1-boot` 태그에 있는 코드는 이 폴더의 원본이며 Raspberry Pi 3용입니다.

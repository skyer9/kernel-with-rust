# kernel-with-rust

**Raspberry Pi 4 모델 B**에서 직접 동작하는 Rust 교육용 커널입니다.
운영체제 없이(bare-metal) 전원이 켜진 직후의 CPU를 Rust로 다루면서, 커널이 하는 일을 처음부터 하나씩 만들어 봅니다.

## 기능

| 버전 | 기능 | 상태 |
|---|---|---|
| **v0.1** | 부팅 → 시리얼(UART) 출력 → 10초 카운트다운 → 시스템 종료 | 완료 (QEMU 검증) |
| **v0.2** | HDMI 모니터 출력 + USB 키보드 입력 + `shutdown` 명령을 받는 셸 | 구현 완료 (QEMU 검증), 실기기 확인 전 ([docs/ROADMAP.md](docs/ROADMAP.md)) |
| **v0.3** | 예외 벡터(오류 원인 출력) + EL1에서 실행 + 타이머 인터럽트 | 구현 완료 (QEMU 검증), 실기기 확인 전 |
| **v0.4** | MMU(메모리 권한, 캐시) + 힙(`Vec`, `String`) | 구현 완료 (QEMU 검증), 실기기 확인 전 |
| **v0.5** | 멀티코어 + 스케줄러(태스크) | 구현 완료 (QEMU 검증), 실기기 확인 전 |
| **v0.6** | 사용자 모드(EL0) 프로그램 + 시스템 콜 + 프로그램별 메모리 | 구현 완료 (QEMU 검증), 실기기 확인 전 |
| **v0.7** | SD 카드의 파일 읽기(FAT32) + 프로그램의 키보드 입력 | 구현 완료 (QEMU 검증), 실기기 확인 전 |
| **v0.8** | 카드에 파일 쓰기 + 파일 시스템 콜 + 프로그램이 다른 프로그램 실행 | 구현 완료 (QEMU 검증), 실기기 확인 전 |

현재 코드를 실행하면 시리얼 터미널과 화면에 다음과 같이 출력되고, 명령을 입력할 수 있습니다.

```
enabling MMU...

kernel-with-rust v0.8.0-dev
  exception level : EL1
  timer frequency : 62500000 Hz
  heap            : 64 MiB
  board revision  : 0xb03115
  ARM memory      : 960 MiB at 0x0
  PCIe device     : 1b36:000d, class 0c0330
  USB controller  : xHCI 1.00, 8 ports
  USB device 1    : 0627:0001 [keyboard], high-speed, root port 5
  USB keyboard    : ready (device 1)
  SD card         : FAT32, 62 MiB
  timer interrupt : 1000 Hz
  cores           : 4 of 4

type `help` for a list of commands
> help
  help      show this list
  uptime    show time since power on
  history   show recent commands
  memory    show the memory map and heap usage
  ls        list files on the SD card
  cat       show a text file
  write     write a line of text to a file
  rm        remove a file
  run       run a program from the SD card
  kill      stop a program by its task id
  tasks     show running tasks
  work      start a task that keeps a core busy
  primes    compare 1, 2 and 4 cores on the same job
  keytest   show what you type on the USB keyboard
  crash     cause a CPU exception on purpose
  reboot    restart the system
  shutdown  power off the system
> shutdown
bye!
```

명령은 USB 키보드와 시리얼 어느 쪽으로든 입력할 수 있습니다. 실기기에서는 키보드를 USB-A 단자에 꽂습니다 (실제 보드에서는 아직 확인하지 않았습니다).
키보드는 부팅할 때 꽂혀 있어야 합니다. 실행 중에 꽂은 키보드는 인식하지 않습니다.

- **QEMU:** `shutdown`을 입력하면 QEMU 프로세스가 종료됩니다.
- **실기기:** `shutdown`을 입력하면 보드가 halt 상태로 멈춥니다. Linux에서 `poweroff`를 실행한 것과 같은 상태입니다.

버전마다 소스 코드 폴더와 설명 문서가 따로 있습니다.

| 버전 | 소스 코드 | 설명 |
|---|---|---|
| v0.1 | [v0.1/kernel/src](v0.1/kernel/src/) | [GUIDE_0.1.md](GUIDE_0.1.md) |
| v0.2 | [v0.2/kernel/src](v0.2/kernel/src/) | [GUIDE_0.2.md](GUIDE_0.2.md) |
| v0.3 | [v0.3/kernel/src](v0.3/kernel/src/) | [GUIDE_0.3.md](GUIDE_0.3.md) |
| v0.4 | [v0.4/kernel/src](v0.4/kernel/src/) | [GUIDE_0.4.md](GUIDE_0.4.md) |
| v0.5 | [v0.5/kernel/src](v0.5/kernel/src/) | [GUIDE_0.5.md](GUIDE_0.5.md) |
| v0.6 | [v0.6/kernel/src](v0.6/kernel/src/), [v0.6/user/src](v0.6/user/src/) | [GUIDE_0.6.md](GUIDE_0.6.md) |
| v0.7 | [v0.7/kernel/src](v0.7/kernel/src/), [v0.7/user/src](v0.7/user/src/) | [GUIDE_0.7.md](GUIDE_0.7.md) |
| v0.8 | [v0.8/kernel/src](v0.8/kernel/src/), [v0.8/user/src](v0.8/user/src/) | [GUIDE_0.8.md](GUIDE_0.8.md) |

어셈블리 코드(`boot.s`, `exceptions.s`, `asm!`)를 읽는 방법은 [ASM.md](ASM.md)에 정리했습니다.

## 준비물

**소프트웨어 (Windows)**

```powershell
winget install Rustlang.Rustup
winget install SoftwareFreedomConservancy.QEMU
```

설치한 뒤에는 터미널과 VS Code를 다시 실행해야 PATH가 반영됩니다.
크로스 컴파일 타깃(`aarch64-unknown-none-softfloat`)과 `llvm-tools`는 [rust-toolchain.toml](rust-toolchain.toml)에 적혀 있어서, 첫 빌드 때 rustup이 자동으로 설치합니다.

**하드웨어 (실기기에서 실행할 때)**

- Raspberry Pi 4 모델 B
- microSD 카드 (FAT32로 포맷)
- USB-TTL 시리얼 케이블 (3.3V): 파이 GPIO14(TX) → 케이블 RX, GPIO15(RX) → 케이블 TX, GND → GND
- 시리얼 터미널 프로그램 (PuTTY 등): 115200 baud, 8N1

## 사용법

**명령을 실행한 폴더의 버전**이 빌드됩니다. 예를 들어 `v0.1` 폴더에서는 v0.1이 빌드됩니다. 최상위 폴더에서는 최신 버전인 v0.8이 빌드됩니다.

```powershell
cargo xtask qemu        # QEMU(raspi4b)에서 빌드하고 실행. 현재 터미널로 입출력
cargo xtask qemu -display gtk   # 위와 같고, 보드의 화면을 창으로 표시 (키보드가 없으므로 입력은 터미널에)
# USB 키보드와 화면 연결. QEMU 창에서 바로 타이핑
cargo xtask qemu -device qemu-xhci,id=x,bus=pcie.1 -device usb-kbd,bus=x.0 -display gtk
cargo xtask build       # 실기기용 이미지 target/v0.8/kernel8.img 생성
cargo xtask deploy E:\  # 실기기용으로 빌드해서 SD 카드(E:)에 커널, 설정, 프로그램 복사
```

이전 버전을 실행하려면 폴더만 옮기면 됩니다.

```powershell
cd v0.1
cargo xtask qemu
```

`cargo xtask qemu` 뒤에 붙인 인자는 QEMU에 그대로 전달됩니다 (예: `cargo xtask qemu -d int`).
QEMU가 PATH에 없으면 `C:\Program Files\qemu`에서 찾고, 환경변수 `QEMU`로 경로를 직접 지정할 수도 있습니다.

### 실기기용 SD 카드 만들기

1. SD 카드를 FAT32로 포맷합니다.
2. [raspberrypi/firmware/boot](https://github.com/raspberrypi/firmware/tree/master/boot)에서 `start4.elf`, `fixup4.dat`, `bcm2711-rpi-4-b.dtb`를 받아 SD 카드에 복사합니다.
3. `cargo xtask deploy <SD카드 드라이브>`를 실행합니다. 펌웨어 파일이 빠져 있으면 경고가 나옵니다.
4. 시리얼 케이블을 연결하고 터미널을 연 뒤 전원을 넣습니다.

## 작동 원리

최신 버전인 v0.8의 코드를 기준으로 설명합니다.

### 1. 부팅 ([v0.8/kernel/src/arch/aarch64/boot.s](v0.8/kernel/src/arch/aarch64/boot.s))

1. 전원이 들어오면 ARM CPU가 아니라 **GPU(VideoCore)** 가 먼저 깨어납니다. GPU는 보드의 EEPROM에 있는 부트로더를 실행하고, 부트로더가 SD 카드의 `start4.elf` 펌웨어를 실행합니다.
2. 펌웨어가 [v0.8/boot/config.txt](v0.8/boot/config.txt)를 읽습니다. `arm_64bit=1`이므로 `kernel8.img`를 메모리 `0x80000`에 올리고 코어 0을 그곳으로 보냅니다. 코어 1~3은 재워 둡니다.
3. 코어 0은 **EL2 권한에서, MMU와 캐시가 꺼진 상태로** `_start`부터 실행합니다.
4. `_start`는 다음 순서로 Rust 코드가 돌 수 있는 환경을 만듭니다.
   - EL2에서 **EL1**(커널 권한)으로 내려갑니다.
   - `.bss` 영역을 0으로 채웁니다. Rust는 0으로 초기화된 전역 변수를 이 영역에 두기 때문입니다.
   - 스택 포인터를 `0x80000`으로 설정합니다. 스택은 커널 이미지 아래쪽으로 자랍니다.
   - `_start_rust` → `kernel_main`으로 점프합니다.
5. 초기화가 끝나면 코어 0이 나머지 코어를 출발시킵니다. ([11번](#11-멀티코어와-스케줄러-v08kernelsrctask))

메모리 배치는 링커 스크립트 [v0.8/kernel/link.ld](v0.8/kernel/link.ld)가 정합니다. `_start`가 반드시 `0x80000`에 오도록 맨 앞에 배치합니다.

### 2. 시리얼 출력 ([v0.8/kernel/src/drivers/](v0.8/kernel/src/drivers/))

- **MMIO:** 주변장치는 특정 메모리 주소에 매핑되어 있습니다. BCM2711에서는 `0xFE00_0000`부터입니다. `read_volatile`/`write_volatile`로 그 주소를 읽고 쓰면 장치를 제어할 수 있습니다 (`mmio.rs`).
- **GPIO:** GPIO14/15 핀의 기능을 ALT0로 바꿔 PL011 UART에 연결합니다. 케이블이 없을 때 가짜 입력이 들어오지 않도록 풀업도 켭니다 (`gpio.rs`).
- **PL011 UART:** 통신 속도(115200)와 데이터 형식(8N1)을 설정하고, 송신 FIFO가 비면 한 바이트씩 씁니다 (`uart_pl011.rs`).
- **console:** `core::fmt::Write`를 구현해서 `println!` 매크로로 서식 있는 문자열을 출력합니다.

### 3. 시간 재기 ([v0.8/kernel/src/arch/aarch64/timer.rs](v0.8/kernel/src/arch/aarch64/timer.rs))

ARM Generic Timer를 사용합니다. `CNTPCT_EL0`는 일정한 속도로 증가하는 카운터이고, `CNTFRQ_EL0`는 그 주파수입니다 (실기기 54MHz, QEMU 62.5MHz).
`경과 시간 = 카운터 증가량 / 주파수`로 계산합니다. `uptime` 명령과 메일박스의 응답 제한 시간에 사용합니다.

### 4. 종료와 재부팅 ([v0.8/kernel/src/bsp/raspberrypi/power.rs](v0.8/kernel/src/bsp/raspberrypi/power.rs))

라즈베리파이에는 소프트웨어로 전원을 끊는 회로가 없습니다. 그래서 환경별로 다르게 처리하고, cargo feature로 고릅니다.

- **실기기 (기본):** 워치독의 리셋 상태 레지스터(`PM_RSTS`)에 "partition 63"을 기록한 뒤 워치독 리셋을 일으킵니다. 펌웨어는 이 값을 보고 커널을 다시 부팅하지 않고 멈춥니다. Linux가 쓰는 것과 같은 방법입니다.
- **QEMU (`--features qemu`):** semihosting의 `SYS_EXIT` 호출로 QEMU 프로세스를 종료합니다. `cargo xtask qemu`가 이 feature를 자동으로 켭니다.
- **재부팅 (`reboot`):** "partition 63" 표시 없이 워치독 리셋만 일으킵니다. QEMU도 워치독을 에뮬레이션하므로 양쪽이 같은 코드를 씁니다.

### 5. 메일박스 ([v0.8/kernel/src/drivers/mailbox.rs](v0.8/kernel/src/drivers/mailbox.rs))

GPU 펌웨어에 요청을 보내는 통로입니다. 메모리에 요청 버퍼를 만들고 그 주소를 메일박스 레지스터에 쓰면, 펌웨어가 같은 버퍼에 응답을 채워 줍니다.
보드 리비전과 메모리 크기를 조회하고, 프레임버퍼를 할당받는 데 사용합니다. 메모리 크기는 GPU에 할당된 몫을 뺀 값이라 환경마다 다릅니다 (QEMU는 960 MiB).

### 6. 화면 출력 ([v0.8/kernel/src/console/](v0.8/kernel/src/console/))

- **프레임버퍼** ([framebuffer.rs](v0.8/kernel/src/drivers/framebuffer.rs)): 메일박스로 1024×768, 32비트 화면을 요청하면 펌웨어가 메모리 영역을 내줍니다. 그 메모리에 색상 값을 쓰면 해당 픽셀이 바뀝니다.
- **폰트** ([font.rs](v0.8/kernel/src/console/font.rs)): 글자마다 8×8 비트맵이 있고, 비트가 1인 자리에 점을 찍습니다. 세로로 2배 늘려 8×16으로 그리므로 128칸 × 48줄이 나옵니다. ASCII만 지원하고 한글은 `?`로 표시합니다. 폰트는 퍼블릭 도메인인 [font8x8](https://github.com/dhepper/font8x8)을 사용합니다.
- **스크롤** ([screen.rs](v0.8/kernel/src/console/screen.rs)): 화면에 있는 글자를 따로 기억해 두고, 스크롤할 때 바뀐 칸만 다시 그립니다. 프레임버퍼는 캐시하지 않으므로 픽셀을 읽고 옮기는 방식은 느리기 때문입니다.

`println!`은 UART와 화면 양쪽으로 출력합니다. 화면을 준비하지 못하면 UART로만 출력하고 계속 진행합니다.

### 7. 셸 ([v0.8/kernel/src/shell/](v0.8/kernel/src/shell/))

- **줄 입력** ([line_editor.rs](v0.8/kernel/src/shell/line_editor.rs)): 한 글자씩 읽어 버퍼에 모으고, 입력한 글자를 되돌려 보여 줍니다(echo). Enter, 백스페이스, Ctrl+C(줄 취소)를 처리하고 방향키 같은 특수키는 무시합니다. 한 줄은 72자까지입니다.
- **입력 장치** ([input.rs](v0.8/kernel/src/shell/input.rs)): 시리얼과 USB 키보드가 같은 `InputDevice` trait을 구현합니다. 셸은 두 장치를 번갈아 확인하므로 어디에서 온 입력인지 구분하지 않습니다.
- **명령 실행** ([mod.rs](v0.8/kernel/src/shell/mod.rs)): 명령 표에서 이름이 같은 항목을 찾아 함수를 호출합니다. 표에 항목을 추가하면 새 명령이 생기고 `help`에도 자동으로 나옵니다.

### 8. USB ([v0.8/kernel/src/drivers/usb/](v0.8/kernel/src/drivers/usb/))

Pi 4에는 USB 컨트롤러가 두 개 있습니다.

| 컨트롤러 | 연결된 단자 | 상태 |
|---|---|---|
| **DWC2** (칩 내장) | USB-C (전원 단자) | 지원 |
| **xHCI** (VL805, PCIe로 연결) | USB-A 4개 | 지원 (USB 2 장치만) |

**PCIe** ([pcie.rs](v0.8/kernel/src/drivers/pcie.rs)): 부팅할 때 PCIe 컨트롤러를 리셋하고, ARM과 장치가 서로의 메모리를 볼 수 있는 주소 창을 연 뒤, 연결된 장치의 레지스터를 `0x6_0000_0000`에 배치합니다. 그러면 xHCI의 레지스터도 다른 주변장치처럼 읽고 쓸 수 있습니다. VL805의 펌웨어는 메일박스로 GPU에 부탁해 올립니다.

xHCI에서 먼저 키보드를 찾고, 없으면 DWC2에서 찾습니다. 장치 열거, 허브, 키보드 코드는 [host.rs](v0.8/kernel/src/drivers/usb/host.rs)를 통해 두 컨트롤러에서 함께 씁니다.

**xHCI** ([xhci/](v0.8/kernel/src/drivers/usb/xhci/mod.rs)): 커널이 할 일을 메모리의 순환 목록(링)에 적고 알리면, 컨트롤러가 읽어서 처리한 뒤 결과를 이벤트 링에 적습니다. 장치의 주소 배정, 재시도, 분할 전송, 전송 시점은 컨트롤러가 맡습니다. SuperSpeed(USB 3) 장치는 지원하지 않고 알림만 출력합니다.

**DWC2 준비** ([dwc2/mod.rs](v0.8/kernel/src/drivers/usb/dwc2/mod.rs)): 부팅할 때 다음 순서로 준비합니다.

1. 메일박스로 USB 전원을 켜고, 버전 레지스터를 읽어 DWC2가 맞는지 확인합니다.
2. 코어를 리셋하고 **호스트 모드**로 바꿉니다. DWC2는 USB 장치 역할도 할 수 있는 컨트롤러이기 때문입니다.
3. 컨트롤러 내부의 FIFO 메모리를 수신용과 송신용으로 나눕니다.
4. 루트 포트에 전원을 넣고, 장치가 있으면 리셋 신호를 보낸 뒤 통신 속도를 읽습니다.

**DWC2 전송** ([dwc2/channel.rs](v0.8/kernel/src/drivers/usb/dwc2/channel.rs)): 상대 장치의 주소, 크기, 메모리 주소를 레지스터에 적으면 컨트롤러가 패킷을 주고받으며 메모리를 직접 읽고 씁니다(DMA). 장치를 제어하는 컨트롤 전송은 요청(SETUP) → 데이터 → 상태 확인의 세 단계입니다.

**장치 열거** ([device.rs](v0.8/kernel/src/drivers/usb/device.rs)): 새 장치는 모두 주소 0으로 응답합니다. 그래서 하나씩 고유한 주소를 주고, 장치가 자신을 설명하는 데이터(디스크립터)를 읽어 제조사/제품 번호와 기능을 알아낸 뒤, 설정을 선택해 사용할 수 있게 합니다.

**허브** ([hub.rs](v0.8/kernel/src/drivers/usb/hub.rs), [bus.rs](v0.8/kernel/src/drivers/usb/bus.rs)): 허브의 각 포트에 전원을 넣고, 연결된 장치를 하나씩 리셋해 열거합니다. 그 장치가 또 허브이면 같은 일을 반복합니다. 장치는 16개까지 지원합니다.

**DWC2 분할 전송** ([dwc2/split.rs](v0.8/kernel/src/drivers/usb/dwc2/split.rs)): 고속(480 Mbit/s) 허브에 연결된 느린(1.5 또는 12 Mbit/s) 장치와는 직접 통신할 수 없습니다. 이때는 허브에 패킷을 맡기고, 나중에 결과를 물어보는 두 단계로 통신합니다. QEMU의 허브는 느린 허브라서 이 코드가 실행되지 않습니다.

**키보드** ([keyboard/](v0.8/kernel/src/drivers/usb/keyboard/), [dwc2/poll.rs](v0.8/kernel/src/drivers/usb/dwc2/poll.rs)): 키보드를 고정된 8바이트 형식(부트 프로토콜)으로 바꾸고, 10ms 이하의 간격으로 새 입력이 있는지 묻습니다. 키보드는 "지금 눌려 있는 키 목록"을 보내므로, 직전 목록과 비교해 새로 눌린 키만 문자로 바꿉니다. 누르고 있을 때의 반복 입력도 커널이 만듭니다. US 자판만 지원하고, Caps Lock은 동작하지만 표시등은 켜지지 않습니다.

USB 초기화에 실패해도 오류만 출력하고 셸은 계속 실행됩니다.

### 9. 예외와 인터럽트 ([v0.8/kernel/src/interrupts.rs](v0.8/kernel/src/interrupts.rs))

- **예외 벡터** ([exceptions.rs](v0.8/kernel/src/arch/aarch64/exceptions.rs)): 잘못된 메모리 접근 같은 오류가 나면 원인과 레지스터를 출력하고 멈춥니다. `crash` 명령으로 시험할 수 있습니다.
- **타이머 인터럽트** ([gic.rs](v0.8/kernel/src/drivers/gic.rs)): 1ms마다 타이머가 GIC-400을 거쳐 CPU에 신호를 보냅니다. 할 일이 없는 코어는 `wfi`로 자다가 이 신호에 깨어납니다.

자세한 내용은 [GUIDE_0.3.md](GUIDE_0.3.md)에 있습니다.

### 10. MMU와 힙 ([v0.8/kernel/src/arch/aarch64/mmu.rs](v0.8/kernel/src/arch/aarch64/mmu.rs))

- **MMU:** 메모리 영역마다 읽기, 쓰기, 실행 권한과 캐시 방식을 정합니다. 지도에 없는 주소나 금지된 접근은 바로 예외가 됩니다. GPU와 USB 컨트롤러가 직접 읽고 쓰는 버퍼는 캐시하지 않습니다.
- **힙** ([heap/](v0.8/kernel/src/heap/)): 64MB를 빈 영역 목록으로 관리합니다. `alloc` 크레이트의 `Vec`, `String`을 쓸 수 있습니다.

자세한 내용은 [GUIDE_0.4.md](GUIDE_0.4.md)에 있습니다.

### 11. 멀티코어와 스케줄러 ([v0.8/kernel/src/task/](v0.8/kernel/src/task/))

- **멀티코어** ([smp.rs](v0.8/kernel/src/smp.rs)): 펌웨어가 재워 둔 코어 1~3을 깨우고, 코어마다 스택, MMU, 타이머를 준비합니다.
- **스케줄러** ([scheduler.rs](v0.8/kernel/src/task/scheduler.rs)): 태스크를 한 줄로 세우고, 코어 4개가 10ms씩 번갈아 실행합니다. 셸도 태스크입니다.

자세한 내용은 [GUIDE_0.5.md](GUIDE_0.5.md)에 있습니다.

### 12. 사용자 모드 ([v0.8/kernel/src/process/](v0.8/kernel/src/process/))

- **프로그램** ([v0.8/user/](v0.8/user/)): 커널과 따로 빌드한 ELF 파일입니다. 낮은 권한(EL0)으로, 프로그램마다 따로 있는 메모리에서 실행됩니다. 잘못된 일을 하면 그 프로그램만 끝납니다.
- **시스템 콜** ([syscall.rs](v0.8/kernel/src/syscall.rs)): 프로그램은 `svc` 명령으로 출력, 파일 읽기, 다른 프로그램 실행 같은 일을 커널에 부탁합니다.

자세한 내용은 [GUIDE_0.6.md](GUIDE_0.6.md)에 있습니다.

### 13. SD 카드와 파일 ([v0.8/kernel/src/fs/](v0.8/kernel/src/fs/))

- **SD 카드** ([sd.rs](v0.8/kernel/src/drivers/sd.rs)): 카드에 명령을 보내 512바이트씩 읽고 씁니다.
- **FAT32** ([fat32.rs](v0.8/kernel/src/fs/fat32.rs)): 폴더에서 파일을 찾고, 흩어진 내용을 모읍니다. `run`은 카드의 `programs` 폴더에서 프로그램을 읽습니다.
- **카드 태스크** ([storage.rs](v0.8/kernel/src/storage.rs)): 카드를 쓰는 일을 한 줄로 세워 하나씩 처리합니다. 부팅에 필요한 파일을 지키기 위해 `data` 폴더의 파일만 고칩니다.
- **프로그램 입력:** 셸이 받은 키보드 입력을 실행 중인 프로그램에 전달합니다.

자세한 내용은 [GUIDE_0.7.md](GUIDE_0.7.md)와 [GUIDE_0.8.md](GUIDE_0.8.md)에 있습니다.

### 14. 빌드 ([xtask/src/main.rs](xtask/src/main.rs))

1. `cargo build --target aarch64-unknown-none-softfloat`로 ELF 파일을 만듭니다.
   - `softfloat` 타깃은 부동소수점/SIMD 명령을 만들지 않습니다. 그래서 FPU를 따로 켜지 않아도 안전합니다.
2. Rust에 포함된 `llvm-objcopy`로 ELF를 raw 바이너리(`kernel8.img`)로 변환합니다. 펌웨어는 ELF를 해석하지 못하고 파일을 메모리에 그대로 복사하기 때문입니다.
3. 프로그램도 빌드해서 SD 카드에 복사하거나(`deploy`), QEMU에 연결할 카드 이미지에 넣습니다. 이미지는 [fatfs](https://crates.io/crates/fatfs) 크레이트로 만듭니다.

## 프로젝트 구조

```
kernel-with-rust/
├─ Cargo.toml                 workspace (버전별 kernel과 user, xtask)
├─ rust-toolchain.toml        Rust 버전, 타깃, 컴포넌트 고정
├─ .cargo/config.toml         `cargo xtask` 별칭
├─ v0.1/                      부팅 → 10초 대기 → 종료
├─ v0.2/                      화면 + USB 키보드 + 셸
├─ v0.3/                      예외, 인터럽트
├─ v0.4/                      MMU, 힙
├─ v0.5/                      멀티코어, 스케줄러
├─ v0.6/                      사용자 모드, 시스템 콜
├─ v0.7/                      SD 카드, FAT32, 프로그램 입력
├─ v0.8/                      파일 쓰기, 프로그램이 프로그램 실행
│  ├─ abi.rs                  커널과 프로그램의 시스템 콜 약속
│  ├─ user/                   프로그램과 그 라이브러리
│  ├─ sdcard/                 SD 카드에 함께 넣을 파일
│  ├─ boot/config.txt         Raspberry Pi 펌웨어 설정
│  └─ kernel/
│     ├─ build.rs             링커 스크립트 연결
│     ├─ link.ld              메모리 배치 (0x80000 시작)
│     └─ src/
│        ├─ main.rs           kernel_main: 초기화 후 셸 태스크 시작
│        ├─ panic.rs          패닉 처리
│        ├─ interrupts.rs     인터럽트 처리, 1ms 틱
│        ├─ sync.rs           락
│        ├─ smp.rs            나머지 코어 깨우기
│        ├─ task/             태스크, 스케줄러
│        ├─ process/          프로그램 올리기, 끝내기
│        ├─ syscall.rs        시스템 콜
│        ├─ fs/               FAT32
│        ├─ storage.rs        카드를 다루는 태스크
│        ├─ heap/             힙 할당자
│        ├─ shell/            줄 입력, 명령 실행
│        ├─ console/          print!/println!, 화면 콘솔, 폰트
│        ├─ arch/aarch64/     CPU 의존 코드: boot.s, exceptions, mmu, cpu, timer
│        ├─ bsp/raspberrypi/  보드 의존 코드: 주변장치 주소, 종료
│        └─ drivers/          mmio, gic, gpio, mailbox, framebuffer, uart_pl011, sd, pcie, usb
├─ xtask/                     빌드/실행/배포 도우미 (모든 버전이 함께 사용)
└─ docs/ROADMAP.md            v0.2 이후 계획
```

**`arch`와 `bsp`를 나눈 이유:** CPU 아키텍처(AArch64)에만 의존하는 코드와 보드(Raspberry Pi 4)에만 의존하는 코드를 분리했습니다. 나중에 다른 보드를 지원할 때 `bsp`만 바꾸면 됩니다.

## 다음 단계

v0.8까지 구현했고, 실제 Pi 4에서 확인하는 일이 남았습니다. PCIe 연결과 VL805의 펌웨어 로드는 QEMU가 흉내 내지 않으므로 실기기 확인이 꼭 필요합니다. SD 카드도 실기기에서는 QEMU와 다른 컨트롤러에 연결되어 있습니다.
단계별 내용은 [docs/ROADMAP.md](docs/ROADMAP.md)에 있습니다.

## 참고 자료

- [rust-embedded/rust-raspberrypi-OS-tutorials](https://github.com/rust-embedded/rust-raspberrypi-OS-tutorials)
- [BCM2711 ARM Peripherals 데이터시트](https://datasheets.raspberrypi.com/bcm2711/bcm2711-peripherals.pdf)
- [Raspberry Pi config.txt 문서](https://www.raspberrypi.com/documentation/computers/config_txt.html)

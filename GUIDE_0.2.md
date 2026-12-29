# v0.2 가이드: 모니터와 USB 키보드로 쓰는 셸

v0.2는 화면에 글자를 출력하고, USB 키보드로 명령을 입력받는 커널입니다. 대상 보드는 **Raspberry Pi 4 모델 B**입니다. `shutdown`을 입력하면 종료합니다.
이 문서는 다음 세 가지를 설명합니다.

1. [QEMU에서 실행하기](#1-qemu에서-실행하기)
2. [실제 Raspberry Pi 4에서 실행하기](#2-실제-raspberry-pi-4에서-실행하기)
3. [코드 실행 과정](#3-코드-실행-과정)

부팅, 시리얼, 타이머, 종료의 기초는 [GUIDE_0.1.md](GUIDE_0.1.md)에서 설명했습니다. 여기서는 v0.2에서 새로 생긴 부분을 다룹니다.

> **검증 상태:** QEMU 11.2.0(`raspi4b`)에서는 동작을 확인했습니다. 실제 보드에서는 아직 확인하지 않았습니다. 2장은 문서와 코드를 근거로 한 절차입니다.

---

## 1. QEMU에서 실행하기

v0.2의 코드는 [v0.2](v0.2/) 폴더에 있습니다. 이 문서의 명령은 프로젝트의 최상위 폴더나 `v0.2` 폴더에서 실행합니다. (`v0.1` 폴더에서 실행하면 v0.1이 빌드됩니다.)

준비물(Rust, QEMU)은 [v0.1 가이드](GUIDE_0.1.md#1-qemu에서-실행하기)와 같습니다.

### 실행

```powershell
cargo xtask qemu -device qemu-xhci,id=x,bus=pcie.1 -device usb-kbd,bus=x.0 -display gtk
```

QEMU 창이 뜨면 창을 클릭하고 바로 명령을 입력합니다. 같은 내용이 터미널에도 나오며, 터미널에서 입력해도 됩니다.

| 옵션 | 의미 |
|---|---|
| `-device qemu-xhci,id=x,bus=pcie.1` | PCIe에 USB 컨트롤러(xHCI)를 연결. 실제 Pi 4의 USB-A 단자와 같은 구성 |
| `-device usb-kbd,bus=x.0` | 그 컨트롤러에 USB 키보드를 연결. 없으면 터미널로만 입력할 수 있음 |
| `-display gtk` | 보드의 HDMI 화면을 창으로 표시. 없으면 터미널에만 출력 |

### 예상 화면

```
kernel-with-rust v0.2.0-dev
  exception level : EL2
  timer frequency : 62500000 Hz
  board revision  : 0xb03115
  ARM memory      : 960 MiB at 0x0
  PCIe device     : 1b36:000d, class 0c0330
  USB controller  : xHCI 1.00, 8 ports
  USB device 1    : 0627:0001 [keyboard], high-speed, root port 5
  USB keyboard    : ready (device 1)

type `help` for a list of commands
>
```

### 명령

| 명령 | 하는 일 |
|---|---|
| `help` | 명령 목록 |
| `uptime` | 전원이 켜진 뒤 흐른 시간 |
| `keytest` | USB 키보드로 입력한 글자를 그대로 표시 (Esc 또는 시리얼 입력으로 종료) |
| `reboot` | 재부팅 |
| `shutdown` | 종료. QEMU 창이 닫히고 프롬프트로 돌아옴 |

**편집 키:** Enter(실행), 백스페이스(한 글자 지우기), Ctrl+C(줄 취소). 방향키는 무시합니다.

### 다른 USB 구성 시험하기

```powershell
# 허브를 거쳐 연결 (실제 Pi 4와 비슷한 구성)
cargo xtask qemu -device qemu-xhci,id=x,bus=pcie.1 -device usb-hub,bus=x.0,port=1 -device usb-kbd,bus=x.0,port=1.1

# 다른 컨트롤러(DWC2, 실기기의 USB-C 단자)에 연결
cargo xtask qemu -device usb-kbd
cargo xtask qemu -device usb-kbd -device usb-mouse   # 장치 여러 개 (마우스는 인식만 함)
```

DWC2에 연결하면 키보드 앞에 허브가 하나 더 나옵니다. QEMU가 자동으로 끼워 넣는 것이므로 정상입니다.

### 문제 해결

| 증상 | 해결 |
|---|---|
| 창에서 입력이 안 됨 | 창을 클릭했는지, `-device` 옵션 두 개를 모두 붙였는지, 부팅 메시지에 `USB keyboard : ready`가 있는지 확인합니다. |
| 특수문자가 다르게 나옴 | US 자판만 지원합니다. |
| 한글이 `?`로 나옴 | 화면 폰트에 ASCII만 있습니다. |
| 터미널에 붙여넣은 글자가 일부 빠짐 | 시리얼 수신 버퍼가 16바이트라 한꺼번에 많이 보내면 넘칩니다. 직접 입력하거나 짧게 나눠 붙여넣습니다. |

---

## 2. 실제 Raspberry Pi 4에서 실행하기

### 준비물

- Raspberry Pi 4 모델 B, USB-C 전원 어댑터 (5V 3A)
- microSD 카드와 카드 리더
- USB 키보드, HDMI 모니터와 **micro HDMI** 케이블
- USB-TTL 시리얼 케이블 (**3.3V**). 키보드와 모니터가 되면 없어도 되지만, 처음 확인할 때는 문제를 찾기 위해 꼭 준비하세요.

### SD 카드 만들기

Pi 3용으로 만든 SD 카드는 펌웨어 파일이 달라서 그대로 쓸 수 없습니다.

1. SD 카드를 **FAT32**로 포맷합니다. **카드의 내용이 모두 지워지므로** 필요한 파일은 먼저 백업하세요.
2. 펌웨어 파일 3개를 받습니다. `E:`는 실제 SD 카드의 드라이브 문자로 바꾸세요.

   ```powershell
   $sd = "E:\"
   foreach ($f in "start4.elf", "fixup4.dat", "bcm2711-rpi-4-b.dtb") {
       Invoke-WebRequest "https://github.com/raspberrypi/firmware/raw/master/boot/$f" -OutFile "$sd$f"
   }
   ```

3. 커널과 `config.txt`를 복사합니다.

   ```powershell
   cargo xtask deploy E:\
   ```

| 파일 | 역할 |
|---|---|
| `start4.elf` | GPU 펌웨어. 설정을 읽고 커널을 메모리에 올림 |
| `fixup4.dat` | `start4.elf`와 짝을 이루는 메모리 설정 데이터 |
| `bcm2711-rpi-4-b.dtb` | 보드의 하드웨어 구성 정보. 펌웨어가 읽음 |
| `config.txt` | 펌웨어 설정 |
| `kernel8.img` | 우리가 만든 커널 |

Pi 3에 필요했던 `bootcode.bin`은 필요 없습니다. Pi 4는 첫 부트로더가 보드의 EEPROM에 들어 있습니다.

### 연결하고 켜기

1. **전원을 끈 상태에서** 시리얼 케이블을 연결합니다. 핀 위치는 Pi 3과 같습니다: GND(6번) → GND, GPIO14(8번) → 케이블 RX, GPIO15(10번) → 케이블 TX. **5V 선(보통 빨간색)은 연결하지 마세요.** 보드가 손상될 수 있습니다.
2. 터미널을 115200 baud, 8N1로 엽니다. 예: `putty -serial COM3 -sercfg 115200,8,n,1,N`
3. 모니터는 USB-C 전원 단자에 가까운 쪽 micro HDMI(HDMI0)에 연결하고 켜 둡니다.
4. USB 키보드를 **USB-A 단자**에 꽂습니다. 검은색(USB 2)과 파란색(USB 3) 어느 쪽이든 됩니다. 부팅한 뒤에 꽂으면 인식하지 않습니다.
5. 전원을 넣습니다.

### 예상 결과

QEMU와 비슷하지만 다음이 다를 것입니다.

- `timer frequency`가 `54000000 Hz`입니다.
- `board revision`은 보드의 메모리 용량과 생산 시기에 따라 다릅니다.
- `ARM memory`는 1GB보다 작게 나옵니다. 메모리가 더 많은 보드여도 첫 번째 영역만 표시하기 때문입니다.
- `PCIe device`에 `1106:3483, class 0c0330`(VL805)이 나옵니다.
- 키보드 앞에 보드 내장 허브(`2109:3431 [hub], high-speed`)가 나오고, 키보드는 그 허브의 포트에 나옵니다.
- 키보드의 번호와 속도는 제품에 따라 다릅니다. 대개 `low-speed`나 `full-speed`입니다.

### 확인 순서

1. 시리얼에 배너가 나온다 → 부팅과 UART
2. 모니터에 같은 내용이 나온다 → 메일박스와 프레임버퍼
3. `PCIe device`에 `1106:3483`이 나온다 → PCIe 연결
4. `USB controller`에 `xHCI`와 버전이 나온다 → 주소 창, VL805 펌웨어, 컨트롤러 초기화
5. `2109:3431 [hub]`가 나온다 → 링과 전송(DMA)
6. `[keyboard]`와 `USB keyboard : ready`가 나온다 → 내장 허브를 거친 통신
7. `keytest`에서 글자가 나온다 → 키 입력
8. 키보드로 `uptime`, `reboot`가 동작하고, `shutdown`으로 멈춘 뒤 다시 부팅하지 않는다

중간에 막히면 시리얼 출력에서 `PCIe`와 `USB`로 시작하는 줄을 모두 기록해 두세요. 어느 단계의 문제인지 알 수 있습니다.

### 문제 해결

| 증상 | 확인할 것 |
|---|---|
| 아무 출력도 없음 | TX/RX가 엇갈려 있는지, GND가 연결됐는지, SD 카드에 5개 파일이 모두 있는지 확인합니다. |
| 초록색 LED가 규칙적으로 깜빡임 | [커널이 시작되기 전](#전원을-켜고-커널이-시작되기까지)에 실패했다는 신호입니다. 4번씩 깜빡이면 `start4.elf`를 찾지 못한 것입니다. 펌웨어 파일을 다시 받습니다. |
| 시리얼에는 나오는데 모니터는 검은 화면 | HDMI0 단자인지, 모니터를 켠 상태에서 전원을 넣었는지 확인합니다. 시리얼에 `screen unavailable`이 있으면 화면 할당에 실패한 것입니다. |
| `PCIe device : error: ...` | `link down`이면 USB 칩과 연결되지 않은 것이고, `USB firmware load failed`이면 `start4.elf`가 오래된 것일 수 있습니다. 셸은 계속 쓸 수 있습니다. |
| `USB controller : error: xHCI ...` | 컨트롤러가 응답하지 않는 것입니다. VL805 펌웨어가 올라가지 않았을 수 있습니다. 셸은 시리얼로 계속 쓸 수 있습니다. |
| `SuperSpeed device not supported` | USB 3 저장장치 같은 장치가 꽂혀 있습니다. 지원하지 않을 뿐 문제는 아닙니다. |
| 허브는 나오는데 키보드가 안 나옴 | 키보드를 뽑았다 꽂고 다시 부팅합니다. 다른 단자나 다른 키보드로도 확인합니다. |

---

## 3. 코드 실행 과정

### 한눈에 보기

v0.2는 **화면을 켜고, USB 키보드를 찾고, 명령을 기다리는** 커널입니다.

1. **메일박스로 GPU 펌웨어에 부탁합니다.** 화면 메모리를 받고, 보드 정보를 묻고, USB 전원을 켭니다. ([3.1](#31-메일박스-mailboxrs))
2. **화면에 글자를 그립니다.** 받은 메모리에 폰트 모양대로 점을 찍습니다. ([3.2](#32-화면에-글자-그리기-framebufferrs-screenrs))
3. **USB 장치를 찾습니다.** 컨트롤러를 켜고, 허브를 따라가며 장치마다 주소를 주고 무엇인지 묻습니다. ([3.3](#33-usb-컨트롤러-켜기-dwc2modrs) ~ [3.6](#36-허브-따라가기-hubrs-busrs))
4. **키보드에 계속 묻습니다.** "지금 눌린 키"를 주기적으로 읽어 문자로 바꿉니다. ([3.8](#38-키-입력을-문자로-keyboard))
5. **셸이 명령을 실행합니다.** 글자를 모아 한 줄이 되면 명령 표에서 찾아 실행합니다. ([3.9](#39-셸-shell))

**아직 없는 것:** 인터럽트, 메모리 보호(MMU), 멀티코어, 동적 메모리 할당, 실행 중 USB 장치 인식. 이후 계획은 [로드맵](docs/ROADMAP.md)에 있습니다.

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
- **커널이 시작된 뒤에도 계속 실행됩니다.** 메일박스 요청([3.1](#31-메일박스-mailboxrs))에 답하는 쪽이 이 펌웨어입니다.
- **Pi 3과 다른 점:** Pi 3은 ②의 부트로더가 SD 카드의 `bootcode.bin`이었고, 그것이 `start.elf`를 불러왔습니다.
- **QEMU는 ①~③을 건너뜁니다.** 커널을 직접 `0x80000`에 올리므로 펌웨어 파일이 필요 없습니다.

③에서 올릴 파일과 주소는 [config.txt](v0.2/boot/config.txt)의 `kernel`과 `kernel_address`가 정합니다. 링커 스크립트 [link.ld](v0.2/kernel/link.ld)는 `_start`를 이미지의 맨 앞에 두어, 첫 명령이 정확히 `0x80000`에 오게 합니다. ④의 [boot.s](v0.2/kernel/src/arch/aarch64/boot.s)는 코어 0만 남기고, 전역 변수 영역(`.bss`)을 0으로 채우고, 스택을 정한 뒤 Rust로 넘어갑니다.

### 전체 흐름

```
_start → _start_rust → kernel_main
  │
  ├─ Pl011::init()               시리얼 준비
  ├─ console::init_screen()      메일박스 → 프레임버퍼 → 화면 콘솔
  ├─ 배너, print_board_info()    메일박스로 보드 정보 조회
  ├─ init_usb()
  │    ├─ init_xhci()            PCIe 연결, xHCI 컨트롤러 초기화 (키보드가 없으면 init_dwc2())
  │    ├─ Bus::scan()            루트 포트 → 허브 → 하위 장치 열거
  │    └─ Bus::into_keyboard()   키보드 준비
  └─ shell::run(keyboard)        입력 대기 → 명령 실행 (반복)
```

화면이나 USB가 실패해도 오류만 출력하고 계속 진행합니다. 마지막까지 시리얼로는 쓸 수 있게 하기 위해서입니다.

### 3.1 메일박스 ([mailbox.rs](v0.2/kernel/src/drivers/mailbox.rs))

라즈베리파이에서는 화면과 전원을 GPU 펌웨어가 관리합니다. ARM은 메일박스라는 통로로 요청을 보냅니다.

1. 메모리에 요청 버퍼를 만듭니다. "화면 크기는 1024×768", "USB 전원을 켜라" 같은 항목(태그)을 여러 개 담을 수 있습니다.
2. 버퍼의 주소를 메일박스 레지스터에 씁니다.
3. 펌웨어가 **같은 버퍼에** 응답을 덮어쓰고 주소를 돌려줍니다.

주의할 점이 두 가지 있습니다.

- **정렬:** 주소의 하위 4비트를 채널 번호로 쓰므로, 버퍼는 16바이트로 정렬해야 합니다.
- **버스 주소:** GPU는 메모리를 다른 주소로 봅니다. 그래서 ARM 주소에 `0xC000_0000`을 더해 넘깁니다. 뒤에 나오는 USB 컨트롤러도 마찬가지입니다.

### 3.2 화면에 글자 그리기 ([framebuffer.rs](v0.2/kernel/src/drivers/framebuffer.rs), [screen.rs](v0.2/kernel/src/console/screen.rs))

**프레임버퍼**는 화면의 점 하나하나가 4바이트에 대응하는 메모리입니다. `0x00RRGGBB` 값을 쓰면 그 점의 색이 바뀝니다. (x, y) 위치의 주소는 `시작 주소 + y × 한 줄의 바이트 수 + x × 4`입니다.

**글자**는 8×8 비트맵 폰트([font.rs](v0.2/kernel/src/console/font.rs))로 그립니다. 비트가 1인 자리에만 점을 찍습니다. 세로로 2배 늘려 8×16으로 그리므로 화면에 128칸 × 48줄이 들어갑니다.

```
'A'의 비트맵     ..##....   0x0C   (최하위 비트가 왼쪽)
                 .####...   0x1E
                 ##..##..   0x33
                 ##..##..   0x33
                 ######..   0x3F
                 ##..##..   0x33
                 ##..##..   0x33
                 ........   0x00
```

**스크롤**은 화면을 복사하지 않습니다. 캐시가 꺼져 있어 픽셀을 읽고 옮기면 느리기 때문입니다. 대신 어떤 글자가 어디에 있는지 기억해 두고, 바뀐 칸만 다시 그립니다.

`println!`은 시리얼에 먼저, 그다음 화면에 출력합니다. 화면 쪽에서 문제가 생겨도 시리얼에는 기록이 남습니다.

### 3.3 USB 컨트롤러 켜기 ([dwc2/mod.rs](v0.2/kernel/src/drivers/usb/dwc2/mod.rs))

Pi 4에는 USB 컨트롤러가 두 개 있습니다.

```
ARM ─┬─ DWC2 컨트롤러 ── 루트 포트 ── USB-C 단자 (전원과 겸용)
     └─ PCIe ── VL805 (xHCI 컨트롤러) ── USB-A 단자 4개
```

xHCI에서 먼저 키보드를 찾고, 없으면 DWC2를 확인합니다. 두 컨트롤러는 다루는 방법이 전혀 다르지만, [host.rs](v0.2/kernel/src/drivers/usb/host.rs)가 차이를 가려서 3.5, 3.6, 3.8의 코드는 함께 씁니다.

USB의 원리는 DWC2 쪽이 더 잘 보입니다. 커널이 패킷 하나하나를 직접 다루기 때문입니다. 그래서 DWC2로 먼저 설명하고, xHCI는 [3.10](#310-xhci-pi-4의-usb-a-단자-xhci)에서 다룹니다.

`Dwc2::new()`가 메일박스로 전원을 켜고, 컨트롤러를 리셋하고, 호스트(장치를 제어하는 쪽) 모드로 바꿉니다. `connect_root_port()`는 루트 포트에 장치가 있으면 리셋 신호를 60ms 동안 보내고 속도를 확인합니다.

USB에는 세 가지 속도가 있습니다. 이 구분이 3.7에서 중요해집니다.

| 이름 | 속도 | 예 |
|---|---|---|
| low-speed | 1.5 Mbit/s | 키보드, 마우스 |
| full-speed | 12 Mbit/s | 키보드, 오디오 |
| high-speed | 480 Mbit/s | 저장장치, USB 2.0 허브 |

### 3.4 장치와 대화하기 ([channel.rs](v0.2/kernel/src/drivers/usb/dwc2/channel.rs))

모든 USB 장치는 **컨트롤 전송**에 답합니다. 세 단계로 이루어집니다.

1. **SETUP:** 8바이트 요청을 보냅니다. 예: "장치 정보를 18바이트 보내라"
2. **DATA:** 데이터를 받습니다. 없을 수도 있습니다.
3. **STATUS:** 반대 방향으로 빈 패킷을 보내 끝났다고 확인합니다.

컨트롤러의 **채널** 레지스터에 상대 주소, 크기, 메모리 주소를 적고 활성화하면, 하드웨어가 패킷을 주고받으며 메모리를 직접 읽고 씁니다(DMA). 커널은 채널이 멈출 때까지 기다렸다가 이유를 확인합니다. 통신 오류이면 3번까지 시도하고, 거부(STALL)이면 바로 오류로 처리합니다.

DMA 버퍼는 스택이 아닌 고정된 자리에 둡니다. 채널이 늦게 멈춰 하드웨어가 뒤늦게 값을 쓰더라도 다른 데이터가 망가지지 않게 하기 위해서입니다.

### 3.5 장치 열거 ([device.rs](v0.2/kernel/src/drivers/usb/device.rs), [protocol.rs](v0.2/kernel/src/drivers/usb/protocol.rs))

새로 연결된 장치는 모두 **주소 0**으로 답합니다. 그래서 한 번에 하나씩만 리셋하고 바로 고유한 주소를 줍니다.

1. 장치 디스크립터의 앞 8바이트를 읽어 최대 패킷 크기를 알아냅니다.
2. 새 주소를 줍니다 (`SET_ADDRESS`).
3. 장치 디스크립터 전체를 읽습니다. 제조사/제품 번호가 들어 있습니다.
4. 구성 디스크립터를 읽습니다. 장치의 기능(허브, 키보드 등)과 통신 창구(엔드포인트) 목록이 들어 있습니다.
5. 설정을 선택합니다 (`SET_CONFIGURATION`). 이제 장치를 쓸 수 있습니다.

디스크립터는 외부에서 온 데이터이므로 길이와 종류를 확인한 뒤에만 사용합니다.

### 3.6 허브 따라가기 ([hub.rs](v0.2/kernel/src/drivers/usb/hub.rs), [bus.rs](v0.2/kernel/src/drivers/usb/bus.rs))

허브도 USB 장치입니다. 컨트롤 전송으로 각 포트의 전원을 켜고, 연결 여부를 묻고, 리셋합니다. 리셋된 장치는 주소 0으로 답하므로 3.5의 과정으로 열거합니다.

`Bus::scan()`은 찾은 장치를 목록에 추가하면서 목록을 앞에서부터 훑습니다. 허브를 만나면 그 포트의 장치가 목록 뒤에 붙으므로, 재귀 호출 없이도 모든 허브를 거칩니다.

한 포트가 실패하면 두 번째 시도를 하고, 그래도 안 되면 **그 포트를 끕니다**. 주소 0에 남은 장치가 다음 장치의 열거를 방해하지 않게 하기 위해서입니다.

### 3.7 분할 전송 ([split.rs](v0.2/kernel/src/drivers/usb/dwc2/split.rs), [poll.rs](v0.2/kernel/src/drivers/usb/dwc2/poll.rs))

고속 허브 뒤에 있는 느린 장치와는 직접 대화할 수 없습니다. 허브에 심부름을 시킵니다.

```
시작 분할(SSPLIT):  "이 패킷을 3번 포트 장치에 전해 줘"   → 허브: 접수(ACK)
                      (허브가 느린 속도로 키보드와 통신)
완료 분할(CSPLIT):  "결과 나왔어?"                          → 허브: 아직(NYET)
완료 분할(CSPLIT):  "결과 나왔어?"                          → 허브: 데이터
```

상태에 따라 다음에 할 일은 `split.rs`의 `next_step()`이 정합니다. 하드웨어를 건드리지 않는 순수 함수로 만들어, 실기기 없이도 논리를 시험할 수 있게 했습니다.

키 입력 확인(`poll.rs`)은 더 까다롭습니다. 1ms 프레임을 125µs짜리 마이크로프레임 8개로 나눠, 0번에서 시작 분할을, 2~5번에서 완료 분할을 보내야 합니다.

QEMU의 허브는 full-speed라서 이 코드가 실행되지 않으며, 실기기에서도 확인하지 못했습니다. xHCI는 분할 전송을 하드웨어가 대신 처리합니다.

### 3.8 키 입력을 문자로 ([keyboard/](v0.2/kernel/src/drivers/usb/keyboard/mod.rs))

USB 키보드는 먼저 신호를 보내지 못합니다. 커널이 10ms 이하의 간격으로 새 입력이 있는지 묻습니다. 있으면 8바이트가 옵니다.

```
[보조키 비트] [예약] [눌린 키 1] ... [눌린 키 6]
   0x02        0x00    0x04    0    0    0    0    0      → Shift + A
```

이것은 "A가 눌렸다"는 사건이 아니라 **지금 눌려 있는 키의 목록**입니다. 그래서 [keymap.rs](v0.2/kernel/src/drivers/usb/keyboard/keymap.rs)는 직전 목록과 비교해 새로 나타난 키만 문자로 바꿉니다. 키를 누르고 있을 때의 반복 입력(0.5초 뒤부터 40ms 간격)도 커널이 만듭니다.

### 3.9 셸 ([shell/](v0.2/kernel/src/shell/mod.rs))

- **[input.rs](v0.2/kernel/src/shell/input.rs):** 시리얼과 키보드가 같은 `InputDevice` trait을 구현합니다. 셸은 두 장치를 번갈아 확인하므로 어디서 온 글자인지 신경 쓰지 않습니다. 사용자를 기다리는 동안 CPU는 `read_byte()`의 반복문에 머뭅니다.
- **[line_editor.rs](v0.2/kernel/src/shell/line_editor.rs):** 글자를 버퍼에 모으고 화면에 되돌려 보여 줍니다(echo). Enter를 누르면 한 줄이 완성됩니다.
- **[mod.rs](v0.2/kernel/src/shell/mod.rs):** 명령 표 `COMMANDS`에서 이름이 같은 항목을 찾아 함수를 호출합니다.

`shutdown`의 종료 방법은 [v0.1 가이드 3.6](GUIDE_0.1.md#36-종료-powerrs)과 같습니다. `reboot`은 "멈춰라" 표시 없이 리셋만 하는 것입니다.

### 3.10 xHCI: Pi 4의 USB-A 단자 ([xhci/](v0.2/kernel/src/drivers/usb/xhci/mod.rs))

**먼저 PCIe를 켭니다** ([pcie.rs](v0.2/kernel/src/drivers/pcie.rs)). xHCI 컨트롤러(VL805)는 별도의 칩이고 PCIe로 연결되어 있습니다. 연결을 확인하고 주소 창을 열면 VL805의 레지스터가 `0x6_0000_0000`에 나타납니다. VL805의 펌웨어는 메일박스로 GPU에 부탁해 올립니다.

**일을 시키는 방법이 다릅니다.** DWC2는 레지스터에 전송을 하나씩 적지만, xHCI는 메모리에 있는 순환 목록인 **링**으로 대화합니다 ([ring.rs](v0.2/kernel/src/drivers/usb/xhci/ring.rs)).

```
커널 ── 명령 링 ──────→ 컨트롤러     "새 장치에 주소를 줘"
커널 ── 전송 링 ──────→ 컨트롤러     "이 장치에서 18바이트 읽어 줘" (엔드포인트마다 하나)
커널 ←── 이벤트 링 ─── 컨트롤러     "끝났어, 결과는 성공"
```

1. 커널이 링에 할 일(TRB, 16바이트)을 적습니다.
2. **도어벨** 레지스터에 써서 새 일이 있다고 알립니다.
3. 컨트롤러가 일을 처리하고 이벤트 링에 결과를 적습니다.

새 항목인지는 항목마다 있는 **사이클 비트**로 압니다. 쓰는 쪽은 링을 한 바퀴 돌 때마다 이 비트의 값을 뒤집습니다. 그래서 읽는 쪽은 기대한 값이면 새 항목, 아니면 지난 바퀴의 항목이라고 판단합니다.

**컨트롤러가 더 많은 일을 합니다.** 주소 배정, 재시도, 분할 전송, 키보드를 확인하는 시점을 컨트롤러가 맡습니다. 대신 커널은 장치의 속도와 위치, 거쳐 온 허브를 **컨텍스트**라는 구조체로 알려 줍니다 ([context.rs](v0.2/kernel/src/drivers/usb/xhci/context.rs)).

**오류가 나면 엔드포인트가 멈춥니다.** 그대로 두면 다음 전송도 진행되지 않습니다. 그래서 `recover_endpoint()`가 엔드포인트를 리셋하고, 실패한 항목 다음부터 읽게 합니다 ([transfer.rs](v0.2/kernel/src/drivers/usb/xhci/transfer.rs)).

### 3.11 코드 읽는 순서

1. [main.rs](v0.2/kernel/src/main.rs): 전체 순서
2. [shell/mod.rs](v0.2/kernel/src/shell/mod.rs) → [line_editor.rs](v0.2/kernel/src/shell/line_editor.rs): 하드웨어와 무관해서 읽기 쉬움
3. [mailbox.rs](v0.2/kernel/src/drivers/mailbox.rs) → [framebuffer.rs](v0.2/kernel/src/drivers/framebuffer.rs) → [screen.rs](v0.2/kernel/src/console/screen.rs): 화면
4. [usb/mod.rs](v0.2/kernel/src/drivers/usb/mod.rs) → [protocol.rs](v0.2/kernel/src/drivers/usb/protocol.rs) → [device.rs](v0.2/kernel/src/drivers/usb/device.rs): USB의 개념
5. [bus.rs](v0.2/kernel/src/drivers/usb/bus.rs) → [hub.rs](v0.2/kernel/src/drivers/usb/hub.rs) → [keyboard/](v0.2/kernel/src/drivers/usb/keyboard/mod.rs): 장치 찾기와 입력
6. [dwc2/mod.rs](v0.2/kernel/src/drivers/usb/dwc2/mod.rs) → [channel.rs](v0.2/kernel/src/drivers/usb/dwc2/channel.rs) → [split.rs](v0.2/kernel/src/drivers/usb/dwc2/split.rs) → [poll.rs](v0.2/kernel/src/drivers/usb/dwc2/poll.rs): 패킷 단위의 하드웨어 제어
7. [pcie.rs](v0.2/kernel/src/drivers/pcie.rs) → [xhci/ring.rs](v0.2/kernel/src/drivers/usb/xhci/ring.rs) → [transfer.rs](v0.2/kernel/src/drivers/usb/xhci/transfer.rs) → [context.rs](v0.2/kernel/src/drivers/usb/xhci/context.rs): Pi 4의 USB-A 단자

---

## 직접 바꿔 보기

**1. 글자색 바꾸기.** [screen.rs](v0.2/kernel/src/console/screen.rs)의 `FOREGROUND`를 `Color(0x0000_FF00)`으로 바꾸면 초록색이 됩니다.

**2. 명령 추가하기.** [shell/mod.rs](v0.2/kernel/src/shell/mod.rs)에 함수를 추가합니다.

```rust
fn hello(_: &mut Shell) {
    println!("hello from the kernel!");
}
```

`COMMANDS`의 개수를 `5`에서 `6`으로 바꾸고 항목을 추가합니다. `help`에도 자동으로 나옵니다.

```rust
    Command {
        name: "hello",
        description: "say hello",
        run: hello,
    },
```

**3. 반복 입력 속도 바꾸기.** [keymap.rs](v0.2/kernel/src/drivers/usb/keyboard/keymap.rs)의 `REPEAT_DELAY`와 `REPEAT_INTERVAL`을 바꾸고, 키를 누른 채로 차이를 확인합니다.

# v0.2 가이드: 모니터와 USB 키보드로 쓰는 셸

v0.2는 화면에 글자를 출력하고, USB 키보드로 명령을 입력받는 커널입니다. `shutdown`을 입력하면 종료합니다.
이 문서는 다음 세 가지를 설명합니다.

1. [QEMU에서 실행하기](#1-qemu에서-실행하기)
2. [실제 Raspberry Pi 3에서 실행하기](#2-실제-raspberry-pi-3에서-실행하기)
3. [코드 실행 과정](#3-코드-실행-과정)

부팅, 시리얼, 타이머, 종료의 기초는 [GUIDE_0.1.md](GUIDE_0.1.md)에서 설명했습니다. 여기서는 v0.2에서 새로 생긴 부분을 다룹니다.

> **검증 상태:** QEMU 11.2.0에서는 동작을 확인했습니다. **실제 보드에서는 아직 확인하지 않았습니다.** 특히 실기기의 키보드 입력에 필요한 [분할 전송](#37-분할-전송-splitrs-pollrs)은 QEMU에서 실행되지 않아, 한 번도 실행된 적이 없는 코드입니다. 2장은 문서와 코드를 근거로 한 절차입니다.

---

## 1. QEMU에서 실행하기

준비물(Rust, QEMU)은 [v0.1 가이드](GUIDE_0.1.md#1-qemu에서-실행하기)와 같습니다.

### 실행

```powershell
cargo xtask qemu -device usb-kbd -display gtk
```

QEMU 창이 뜨면 창을 클릭하고 바로 명령을 입력합니다. 같은 내용이 터미널에도 나오며, 터미널에서 입력해도 됩니다.

| 옵션 | 의미 |
|---|---|
| `-device usb-kbd` | USB 키보드를 연결. 없으면 터미널로만 입력할 수 있음 |
| `-display gtk` | 보드의 HDMI 화면을 창으로 표시. 없으면 터미널에만 출력 |

### 예상 화면

```
kernel-with-rust v0.2.0-dev
  exception level : EL2
  timer frequency : 62500000 Hz
  board revision  : 0xa02082
  ARM memory      : 960 MiB at 0x0
  USB controller  : DWC2 2.94a
  USB device 1    : 0409:55aa [hub], full-speed
  USB device 2    : 0627:0001 [keyboard], full-speed, hub 1 port 1
  USB keyboard    : ready (device 2)

type `help` for a list of commands
>
```

키보드 하나만 연결했는데 허브가 함께 나오는 것은 정상입니다. QEMU가 허브를 자동으로 끼워 넣습니다.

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
cargo xtask qemu -device usb-kbd,port=1              # 허브 없이 직접 연결
cargo xtask qemu -device usb-kbd -device usb-mouse   # 장치 여러 개 (마우스는 인식만 함)
```

### 문제 해결

| 증상 | 해결 |
|---|---|
| 창에서 입력이 안 됨 | 창을 클릭했는지, `-device usb-kbd`를 붙였는지, 부팅 메시지에 `USB keyboard : ready`가 있는지 확인합니다. |
| 특수문자가 다르게 나옴 | US 자판만 지원합니다. |
| 한글이 `?`로 나옴 | 화면 폰트에 ASCII만 있습니다. |
| 터미널에 붙여넣은 글자가 일부 빠짐 | 시리얼 수신 버퍼가 16바이트라 한꺼번에 많이 보내면 넘칩니다. 직접 입력하거나 짧게 나눠 붙여넣습니다. |

---

## 2. 실제 Raspberry Pi 3에서 실행하기

### 준비물

- Raspberry Pi 3B 또는 3B+, 전원 어댑터
- microSD 카드 (FAT32)와 카드 리더
- HDMI 모니터와 케이블
- USB 키보드 (US 자판 기준)
- **권장:** USB-TTL 시리얼 케이블 (3.3V)

모니터와 키보드만으로도 쓸 수 있게 만들었지만, 아직 실기기에서 확인하지 않았습니다. 화면이 나오지 않거나 키보드가 동작하지 않을 때 원인을 보려면 시리얼 케이블이 필요합니다.

### 순서

1. SD 카드를 만듭니다. 방법은 [v0.1 가이드 2.1](GUIDE_0.1.md#21-sd-카드-만들기)과 같습니다. v0.1에서 만든 카드가 있으면 포맷하지 않고 커널만 새로 복사하면 됩니다.

   ```powershell
   cargo xtask deploy E:\   # E:는 실제 SD 카드의 드라이브 문자로
   ```

   v0.2에서 `config.txt`도 바뀌었는데, 이 명령이 함께 복사합니다.
2. 시리얼 케이블이 있으면 [v0.1 가이드 2.2~2.3](GUIDE_0.1.md#22-시리얼-케이블-연결)대로 연결하고 터미널을 엽니다. **케이블의 5V 선은 연결하지 마세요.**
3. **전원을 넣기 전에** 모니터와 키보드를 연결합니다. 모니터는 켜 둡니다. 펌웨어가 부팅할 때 모니터를 확인하고, 커널도 부팅할 때만 키보드를 찾기 때문입니다.
4. 전원을 넣습니다.

### 예상 결과

QEMU와 비슷하지만 다음이 다를 것입니다.

- `timer frequency`가 `19200000 Hz`입니다.
- `USB controller`의 버전이 다릅니다 (Pi 3는 `2.80a`로 알려져 있습니다).
- 보드에 내장된 장치가 더 나옵니다. Pi 3B라면 허브(`0424:9514`)와 유선 랜(`0424:ec00`, `[other]`)입니다. Pi 3B+는 허브가 두 단계입니다.
- 내장 허브는 `high-speed`이고, 키보드는 대개 `low-speed`나 `full-speed`입니다.

### 확인 순서

앞 단계가 되어야 다음 단계가 됩니다. 안 되는 곳이 있으면 거기서부터 원인을 찾습니다.

1. 시리얼에 배너가 나온다 → 부팅과 UART
2. 모니터에 같은 내용이 나온다 → 메일박스와 프레임버퍼
3. `USB controller`에 버전이 나온다 → USB 전원과 컨트롤러 리셋
4. `USB device 1`에 `[hub]`가 나온다 → 컨트롤 전송
5. `[keyboard]`가 나온다 → 허브 드라이버. 키보드가 `high-speed`가 아니면 **분할 전송**도 동작한 것
6. `USB keyboard : ready` 뒤에 `keytest`로 글자가 나온다 → 입력 확인 (주기적인 분할 전송)
7. `shutdown`으로 멈춘다

### 문제 해결

| 증상 | 확인할 것 |
|---|---|
| 시리얼에는 나오는데 모니터는 검은 화면 | 모니터를 켜고 연결한 상태에서 전원을 넣었는지 확인합니다. 시리얼에 `screen unavailable`이 있으면 화면 할당에 실패한 것입니다. |
| `USB controller : error: ...` | 전원 켜기나 리셋 실패입니다. 펌웨어 파일을 다시 받아 봅니다. |
| `USB devices : none` | 루트 포트에서 내장 허브를 찾지 못한 것입니다. 전원을 완전히 뺐다가 다시 넣어 봅니다. |
| `USB hub 1 port N : error: ...` | 그 포트의 장치와 통신하지 못했습니다. `timeout`이나 `bus error`이면 분할 전송 문제일 수 있습니다. 다른 포트와 다른 키보드로도 시험해 봅니다. |
| `[keyboard]`가 아니라 `[HID]`로 나옴 | 부트 프로토콜을 지원하지 않는 키보드입니다. 단순한 유선 키보드로 바꿔 봅니다. |
| `ready`인데 입력이 안 됨 | 시리얼에서 `keytest`를 실행하고 키를 눌러 `keyboard error`가 나오는지 봅니다. |

`USB`로 시작하는 줄은 원인을 찾는 데 가장 중요한 단서이므로 그대로 기록해 두세요.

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

### 전체 흐름

```
_start → _start_rust → kernel_main
  │
  ├─ Pl011::init()               시리얼 준비
  ├─ console::init_screen()      메일박스 → 프레임버퍼 → 화면 콘솔
  ├─ 배너, print_board_info()    메일박스로 보드 정보 조회
  ├─ init_usb()
  │    ├─ Dwc2::new()            USB 전원, 컨트롤러 리셋, 호스트 모드
  │    ├─ Bus::scan()            루트 포트 → 허브 → 하위 장치 열거
  │    └─ Bus::into_keyboard()   키보드 준비
  └─ shell::run(keyboard)        입력 대기 → 명령 실행 (반복)
```

화면이나 USB가 실패해도 오류만 출력하고 계속 진행합니다. 마지막까지 시리얼로는 쓸 수 있게 하기 위해서입니다.

### 3.1 메일박스 ([mailbox.rs](kernel/src/drivers/mailbox.rs))

Pi 3에서는 화면과 전원을 GPU 펌웨어가 관리합니다. ARM은 메일박스라는 통로로 요청을 보냅니다.

1. 메모리에 요청 버퍼를 만듭니다. "화면 크기는 1024×768", "USB 전원을 켜라" 같은 항목(태그)을 여러 개 담을 수 있습니다.
2. 버퍼의 주소를 메일박스 레지스터에 씁니다.
3. 펌웨어가 **같은 버퍼에** 응답을 덮어쓰고 주소를 돌려줍니다.

주의할 점이 두 가지 있습니다.

- **정렬:** 주소의 하위 4비트를 채널 번호로 쓰므로, 버퍼는 16바이트로 정렬해야 합니다.
- **버스 주소:** GPU는 메모리를 다른 주소로 봅니다. 그래서 ARM 주소에 `0xC000_0000`을 더해 넘깁니다. 뒤에 나오는 USB 컨트롤러도 마찬가지입니다.

### 3.2 화면에 글자 그리기 ([framebuffer.rs](kernel/src/drivers/framebuffer.rs), [screen.rs](kernel/src/console/screen.rs))

**프레임버퍼**는 화면의 점 하나하나가 4바이트에 대응하는 메모리입니다. `0x00RRGGBB` 값을 쓰면 그 점의 색이 바뀝니다. (x, y) 위치의 주소는 `시작 주소 + y × 한 줄의 바이트 수 + x × 4`입니다.

**글자**는 8×8 비트맵 폰트([font.rs](kernel/src/console/font.rs))로 그립니다. 비트가 1인 자리에만 점을 찍습니다. 세로로 2배 늘려 8×16으로 그리므로 화면에 128칸 × 48줄이 들어갑니다.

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

### 3.3 USB 컨트롤러 켜기 ([dwc2/mod.rs](kernel/src/drivers/usb/dwc2/mod.rs))

Pi 3의 USB 연결은 다음과 같습니다. 키보드까지 가려면 컨트롤러와 허브를 모두 다룰 줄 알아야 합니다.

```
ARM ── DWC2 컨트롤러 ── 루트 포트 ── 보드 내장 허브 ─┬─ 유선 랜
                                                     └─ USB 포트 ── 키보드
```

`Dwc2::new()`가 메일박스로 전원을 켜고, 컨트롤러를 리셋하고, 호스트(장치를 제어하는 쪽) 모드로 바꿉니다. `connect_root_port()`는 루트 포트에 장치가 있으면 리셋 신호를 60ms 동안 보내고 속도를 확인합니다.

USB에는 세 가지 속도가 있습니다. 이 구분이 3.7에서 중요해집니다.

| 이름 | 속도 | 예 |
|---|---|---|
| low-speed | 1.5 Mbit/s | 키보드, 마우스 |
| full-speed | 12 Mbit/s | 키보드, 오디오 |
| high-speed | 480 Mbit/s | 저장장치, Pi의 내장 허브 |

### 3.4 장치와 대화하기 ([channel.rs](kernel/src/drivers/usb/dwc2/channel.rs))

모든 USB 장치는 **컨트롤 전송**에 답합니다. 세 단계로 이루어집니다.

1. **SETUP:** 8바이트 요청을 보냅니다. 예: "장치 정보를 18바이트 보내라"
2. **DATA:** 데이터를 받습니다. 없을 수도 있습니다.
3. **STATUS:** 반대 방향으로 빈 패킷을 보내 끝났다고 확인합니다.

컨트롤러의 **채널** 레지스터에 상대 주소, 크기, 메모리 주소를 적고 활성화하면, 하드웨어가 패킷을 주고받으며 메모리를 직접 읽고 씁니다(DMA). 커널은 채널이 멈출 때까지 기다렸다가 이유를 확인합니다. 통신 오류이면 3번까지 시도하고, 거부(STALL)이면 바로 오류로 처리합니다.

DMA 버퍼는 스택이 아닌 고정된 자리에 둡니다. 채널이 늦게 멈춰 하드웨어가 뒤늦게 값을 쓰더라도 다른 데이터가 망가지지 않게 하기 위해서입니다.

### 3.5 장치 열거 ([device.rs](kernel/src/drivers/usb/device.rs), [protocol.rs](kernel/src/drivers/usb/protocol.rs))

새로 연결된 장치는 모두 **주소 0**으로 답합니다. 그래서 한 번에 하나씩만 리셋하고 바로 고유한 주소를 줍니다.

1. 장치 디스크립터의 앞 8바이트를 읽어 최대 패킷 크기를 알아냅니다.
2. 새 주소를 줍니다 (`SET_ADDRESS`).
3. 장치 디스크립터 전체를 읽습니다. 제조사/제품 번호가 들어 있습니다.
4. 구성 디스크립터를 읽습니다. 장치의 기능(허브, 키보드 등)과 통신 창구(엔드포인트) 목록이 들어 있습니다.
5. 설정을 선택합니다 (`SET_CONFIGURATION`). 이제 장치를 쓸 수 있습니다.

디스크립터는 외부에서 온 데이터이므로 길이와 종류를 확인한 뒤에만 사용합니다.

### 3.6 허브 따라가기 ([hub.rs](kernel/src/drivers/usb/hub.rs), [bus.rs](kernel/src/drivers/usb/bus.rs))

허브도 USB 장치입니다. 컨트롤 전송으로 각 포트의 전원을 켜고, 연결 여부를 묻고, 리셋합니다. 리셋된 장치는 주소 0으로 답하므로 3.5의 과정으로 열거합니다.

`Bus::scan()`은 찾은 장치를 목록에 추가하면서 목록을 앞에서부터 훑습니다. 허브를 만나면 그 포트의 장치가 목록 뒤에 붙으므로, 재귀 호출 없이도 모든 허브를 거칩니다.

한 포트가 실패하면 두 번째 시도를 하고, 그래도 안 되면 **그 포트를 끕니다**. 주소 0에 남은 장치가 다음 장치의 열거를 방해하지 않게 하기 위해서입니다.

### 3.7 분할 전송 ([split.rs](kernel/src/drivers/usb/dwc2/split.rs), [poll.rs](kernel/src/drivers/usb/dwc2/poll.rs))

고속 허브 뒤에 있는 느린 장치와는 직접 대화할 수 없습니다. 허브에 심부름을 시킵니다.

```
시작 분할(SSPLIT):  "이 패킷을 3번 포트 장치에 전해 줘"   → 허브: 접수(ACK)
                      (허브가 느린 속도로 키보드와 통신)
완료 분할(CSPLIT):  "결과 나왔어?"                          → 허브: 아직(NYET)
완료 분할(CSPLIT):  "결과 나왔어?"                          → 허브: 데이터
```

상태에 따라 다음에 할 일은 `split.rs`의 `next_step()`이 정합니다. 하드웨어를 건드리지 않는 순수 함수로 만들어, 실기기 없이도 논리를 시험할 수 있게 했습니다.

키 입력 확인(`poll.rs`)은 더 까다롭습니다. 1ms 프레임을 125µs짜리 마이크로프레임 8개로 나눠, 0번에서 시작 분할을, 2~5번에서 완료 분할을 보내야 합니다.

QEMU의 허브는 full-speed라서 이 코드가 실행되지 않습니다.

### 3.8 키 입력을 문자로 ([keyboard/](kernel/src/drivers/usb/keyboard/mod.rs))

USB 키보드는 먼저 신호를 보내지 못합니다. 커널이 10ms 이하의 간격으로 새 입력이 있는지 묻습니다. 있으면 8바이트가 옵니다.

```
[보조키 비트] [예약] [눌린 키 1] ... [눌린 키 6]
   0x02        0x00    0x04    0    0    0    0    0      → Shift + A
```

이것은 "A가 눌렸다"는 사건이 아니라 **지금 눌려 있는 키의 목록**입니다. 그래서 [keymap.rs](kernel/src/drivers/usb/keyboard/keymap.rs)는 직전 목록과 비교해 새로 나타난 키만 문자로 바꿉니다. 키를 누르고 있을 때의 반복 입력(0.5초 뒤부터 40ms 간격)도 커널이 만듭니다.

### 3.9 셸 ([shell/](kernel/src/shell/mod.rs))

- **[input.rs](kernel/src/shell/input.rs):** 시리얼과 키보드가 같은 `InputDevice` trait을 구현합니다. 셸은 두 장치를 번갈아 확인하므로 어디서 온 글자인지 신경 쓰지 않습니다.
- **[line_editor.rs](kernel/src/shell/line_editor.rs):** 글자를 버퍼에 모으고 화면에 되돌려 보여 줍니다(echo). Enter를 누르면 한 줄이 완성됩니다.
- **[mod.rs](kernel/src/shell/mod.rs):** 명령 표 `COMMANDS`에서 이름이 같은 항목을 찾아 함수를 호출합니다.

`shutdown`의 종료 방법은 [v0.1 가이드 3.6](GUIDE_0.1.md#36-종료-powerrs)과 같습니다. `reboot`은 "멈춰라" 표시 없이 리셋만 하는 것입니다.

### 3.10 코드 읽는 순서

1. [main.rs](kernel/src/main.rs): 전체 순서
2. [shell/mod.rs](kernel/src/shell/mod.rs) → [line_editor.rs](kernel/src/shell/line_editor.rs): 하드웨어와 무관해서 읽기 쉬움
3. [mailbox.rs](kernel/src/drivers/mailbox.rs) → [framebuffer.rs](kernel/src/drivers/framebuffer.rs) → [screen.rs](kernel/src/console/screen.rs): 화면
4. [usb/mod.rs](kernel/src/drivers/usb/mod.rs) → [protocol.rs](kernel/src/drivers/usb/protocol.rs) → [device.rs](kernel/src/drivers/usb/device.rs): USB의 개념
5. [bus.rs](kernel/src/drivers/usb/bus.rs) → [hub.rs](kernel/src/drivers/usb/hub.rs) → [keyboard/](kernel/src/drivers/usb/keyboard/mod.rs): 장치 찾기와 입력
6. [dwc2/mod.rs](kernel/src/drivers/usb/dwc2/mod.rs) → [channel.rs](kernel/src/drivers/usb/dwc2/channel.rs) → [split.rs](kernel/src/drivers/usb/dwc2/split.rs) → [poll.rs](kernel/src/drivers/usb/dwc2/poll.rs): 가장 어려운 하드웨어 제어

---

## 직접 바꿔 보기

**1. 글자색 바꾸기.** [screen.rs](kernel/src/console/screen.rs)의 `FOREGROUND`를 `Color(0x0000_FF00)`으로 바꾸면 초록색이 됩니다.

**2. 명령 추가하기.** [shell/mod.rs](kernel/src/shell/mod.rs)에 함수를 추가합니다.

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

**3. 반복 입력 속도 바꾸기.** [keymap.rs](kernel/src/drivers/usb/keyboard/keymap.rs)의 `REPEAT_DELAY`와 `REPEAT_INTERVAL`을 바꾸고, 키를 누른 채로 차이를 확인합니다.

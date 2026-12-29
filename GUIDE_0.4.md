# v0.4 가이드: MMU와 힙

v0.4는 v0.3에 두 가지를 더한 커널입니다.

- **MMU와 캐시:** 메모리 영역마다 "읽기만", "실행 금지" 같은 권한을 정합니다. 잘못된 접근은 바로 예외가 됩니다. 캐시도 켤 수 있게 됩니다.
- **힙:** 실행 중에 필요한 만큼 메모리를 빌려 씁니다. `Vec`과 `String`을 쓸 수 있습니다.

1. [실행하기](#1-실행하기)
2. [MMU](#2-mmu)
3. [장치와 함께 쓰는 메모리](#3-장치와-함께-쓰는-메모리)
4. [예외 전용 스택](#4-예외-전용-스택)
5. [힙](#5-힙)
6. [코드 읽는 순서](#6-코드-읽는-순서)
7. [직접 바꿔 보기](#7-직접-바꿔-보기)

예외와 인터럽트는 [GUIDE_0.3.md](GUIDE_0.3.md), 화면과 USB는 [GUIDE_0.2.md](GUIDE_0.2.md)에서 설명했습니다.

> **검증 상태:** QEMU 11.2.0(`raspi4b`)에서는 동작을 확인했습니다. 실제 보드에서는 아직 확인하지 않았습니다. **QEMU는 캐시를 흉내 내지 않으므로** [3장](#3-장치와-함께-쓰는-메모리)의 내용은 실제 보드에서만 확인할 수 있습니다.

---

## 1. 실행하기

v0.4의 코드는 [v0.4](v0.4/) 폴더에 있습니다. **이 문서의 명령은 `v0.4` 폴더에서 실행합니다.**

```powershell
cd v0.4
cargo xtask qemu        # 터미널로 입출력
cargo xtask qemu -device qemu-xhci,id=x,bus=pcie.1 -device usb-kbd,bus=x.0 -display gtk   # 화면과 USB 키보드
```

실제 보드에서 실행하는 방법은 [v0.2 가이드 2장](GUIDE_0.2.md#2-실제-raspberry-pi-4에서-실행하기)과 같습니다. `cargo xtask deploy`만 `v0.4` 폴더에서 실행하세요.

### 새 명령

**`memory`** 는 메모리 지도와 힙 사용량을 보여 줍니다.

```
> memory
  0x000020000 - 0x000023fff  exception stack read, write
  0x000040000 - 0x00007ffff  stack           read, write
  0x000080000 - 0x00008ffff  code            read, execute
  0x000090000 - 0x000094fff  constants       read
  0x000095000 - 0x0000edfff  DMA buffers     read, write, uncached
  0x0000ee000 - 0x0000f2fff  bss             read, write
  0x000200000 - 0x0041fffff  heap            read, write
  0x004200000 - 0x03fffffff  GPU memory      read, write, uncached
  0x0c0000000 - 0x0ffffffff  peripherals     device registers
  0x600000000 - 0x63fffffff  PCIe devices    device registers
heap: 128 of 67108864 bytes used
```

**`history`** 는 최근에 입력한 명령을 16개까지 보여 줍니다. 힙을 쓰는 첫 기능입니다.

**`crash`** 는 이제 주소 0에 값을 씁니다. C의 "널 포인터 접근"과 같은 오류입니다. 원인은 `translation fault`(연결되지 않은 주소)로 나옵니다.

### 문제 해결

| 증상 | 확인할 것 |
|---|---|
| `enabling MMU...`가 마지막 출력 | MMU를 켜다가 멈춘 것입니다. |
| `note : the stack has overflowed` | 스택이 넘쳤습니다. 함수가 끝없이 자신을 부르거나, 지역 변수가 너무 큽니다. |
| `... is not DMA memory` | 캐시되는 메모리를 장치에 넘기려고 했습니다. ([3장](#3-장치와-함께-쓰는-메모리)) |
| `memory allocation of ... failed` | 힙에 그만큼 이어진 빈 자리가 없습니다. |

---

## 2. MMU

코드: [mmu.rs](v0.4/kernel/src/arch/aarch64/mmu.rs), [memory_map.rs](v0.4/kernel/src/bsp/raspberrypi/memory_map.rs)

### 하는 일

MMU는 CPU가 쓰는 주소(가상 주소)를 실제 메모리의 주소(물리 주소)로 바꿉니다. 이 커널은 두 주소를 **같게** 둡니다. 그래도 켜는 이유는 두 가지입니다.

- **권한:** 코드는 고칠 수 없고, 데이터는 실행할 수 없습니다. 지도에 없는 주소는 접근할 수 없습니다. 버그가 조용히 메모리를 망가뜨리는 대신 바로 예외로 드러납니다.
- **캐시:** 어떤 메모리를 캐시해도 되는지 CPU가 알아야 데이터 캐시를 쓸 수 있습니다. 그 정보도 MMU의 표에 적습니다.

### 페이지 테이블

주소를 바꾸는 규칙은 메모리에 있는 표에 적습니다. 모든 4KB마다 항목을 만들면 표가 너무 커지므로 단계로 나눕니다. 자세히 나눌 필요가 없는 곳은 큰 단위로 끝냅니다.

```
1단계 표 (항목 하나 = 1GB)
  [0]  → 2단계 표 (항목 하나 = 2MB)
           [0]    → 3단계 표 (항목 하나 = 4KB): 커널 이미지와 스택
           [1..]  → 힙, GPU 메모리
  [3]  → 주변장치
  [24] → PCIe 장치 (0x6_0000_0000 ÷ 1GB = 24)
```

항목 하나는 8바이트입니다. 물리 주소와 함께 권한, 캐시 방식이 들어 있습니다. `Kind`가 용도를 이 비트로 바꿉니다.

| `Kind` | 읽기 | 쓰기 | 실행 | 캐시 |
|---|---|---|---|---|
| `Code` | O | | O | O |
| `ReadOnly` | O | | | O |
| `Data` | O | O | | O |
| `Uncached` | O | O | | |
| `Device` | O | O | | |

`Device`는 캐시하지 않을 뿐 아니라, CPU가 접근을 합치거나 순서를 바꾸거나 미리 읽지도 못하게 합니다. 장치의 레지스터는 읽기만 해도 상태가 바뀔 수 있기 때문입니다.

권한은 4KB 단위로 정해지므로, [link.ld](v0.4/kernel/link.ld)가 코드, 상수, 데이터를 4KB 경계에서 나눕니다.

### 켜는 순서

`mmu::init()`이 다음 순서로 켭니다.

1. `memory_map::regions()`의 지도로 표를 채웁니다. 정렬이 맞지 않거나 겹치면 패닉이 납니다.
2. 지금까지 쓴 메모리의 캐시를 비웁니다. 캐시가 꺼진 동안에는 메모리에 바로 썼으므로, 혹시 캐시에 옛 값이 남아 있으면 안 됩니다.
3. 캐시 방식(`MAIR_EL1`), 주소 크기(`TCR_EL1`), 표의 위치(`TTBR0_EL1`)를 등록합니다.
4. `SCTLR_EL1`에서 MMU와 캐시를 켭니다.

4번 직후의 명령부터 MMU를 거칩니다. 가상 주소와 물리 주소가 같기 때문에 실행이 자연스럽게 이어집니다.

---

## 3. 장치와 함께 쓰는 메모리

캐시를 켜면 새로운 문제가 생깁니다. GPU와 USB 컨트롤러는 **메모리를 직접 읽고 쓰며(DMA), CPU의 캐시를 보지 못합니다.**

```
CPU ── "요청" 쓰기 ──→ 캐시        (아직 메모리에는 옛 값)
                       메모리 ←── GPU가 옛 값을 읽음
```

그래서 이런 버퍼는 캐시하지 않는 영역에 모읍니다. 정적 변수에 다음 표시를 붙이면 링커가 `.dma` 영역에 놓습니다.

```rust
#[unsafe(link_section = ".bss.dma")]
static BUFFER: Buffer = ...;
```

메일박스 버퍼, DWC2의 버퍼, xHCI의 링과 컨텍스트가 여기에 있습니다. v0.3까지 메일박스 버퍼는 스택에 있었지만, 스택은 이제 캐시되므로 옮겼습니다.

**실수는 바로 드러나게 했습니다.** 이런 버그는 실제 보드에서만, 그것도 가끔 나타나서 찾기 어렵습니다. 그래서 장치에 넘길 주소는 모두 `dma_address()`를 거치고, DMA 영역이 아니면 패닉이 납니다. 이 검사는 QEMU에서도 동작합니다.

**순서도 지켜야 합니다.** MMU가 꺼져 있을 때는 모든 접근이 코드의 순서대로 일어났습니다. 이제는 CPU가 일반 메모리 접근의 순서를 바꿀 수 있습니다. 그래서 "버퍼에 쓰기 → 장치에 알리기"처럼 순서가 중요한 곳에는 `data_sync_barrier()`를 둡니다. 대부분은 이미 있었고, xHCI 이벤트 링([ring.rs](v0.4/kernel/src/drivers/usb/xhci/ring.rs))에 하나를 추가했습니다.

---

## 4. 예외 전용 스택

코드: [boot.s](v0.4/kernel/src/arch/aarch64/boot.s), [exceptions.s](v0.4/kernel/src/arch/aarch64/exceptions.s)

스택 바로 아래는 지도에서 비워 두었습니다. 스택이 넘치면 다른 데이터를 덮어쓰는 대신 예외가 납니다.

그런데 예외 처리 코드도 레지스터를 스택에 저장합니다. 넘친 스택에 저장하면 또 예외가 나고, 이것이 끝없이 반복됩니다. 그래서 스택을 두 개 씁니다. EL1에는 스택 포인터가 두 개 있습니다.

- **`SP_EL0`:** 평소에 씁니다. (이름과 달리 EL1에서도 쓸 수 있습니다.)
- **`SP_EL1`:** 예외가 나면 CPU가 **자동으로** 이것으로 바꿉니다.

덕분에 v0.3에서는 메시지 없이 멈추던 "스택 포인터가 망가진 경우"도 이제 원인이 출력됩니다. 벡터 표에서 쓰는 항목도 바뀌어서, IRQ는 5번이 아니라 1번(`SP_EL0`을 쓰던 중)으로 옵니다.

---

## 5. 힙

코드: [heap/free_list.rs](v0.4/kernel/src/heap/free_list.rs), [heap/mod.rs](v0.4/kernel/src/heap/mod.rs), [sync.rs](v0.4/kernel/src/sync.rs)

지금까지는 크기가 미리 정해진 변수만 쓸 수 있었습니다. 힙은 실행 중에 "32바이트 주세요", "이제 돌려드립니다"를 처리합니다. 64MB를 관리합니다.

### 빈 영역 목록

빈 영역의 맨 앞에 "크기"와 "다음 빈 영역의 주소"를 적어 목록으로 잇습니다. 비어 있는 메모리에 적으므로 따로 공간이 들지 않습니다.

```
처음       [            빈 영역            ]

A, B 할당  [ A ][ B ][      빈 영역        ]

A 해제     [빈 영역][ B ][      빈 영역     ]

B 해제     [            빈 영역            ]   ← 맞닿은 빈 영역을 하나로 합침
```

- **할당:** 앞에서부터 찾아 처음으로 충분히 큰 영역을 잘라 줍니다.
- **해제:** 주소 순서에 맞게 끼워 넣고, 앞뒤와 맞닿으면 합칩니다. 합치지 않으면 빈 공간이 잘게 쪼개져, 전체는 충분해도 큰 요청을 처리하지 못합니다.

단순한 대신, 빈 영역이 많아지면 찾는 데 오래 걸립니다.

### Rust와 연결하기

`#[global_allocator]`로 등록하면 표준 `alloc` 크레이트의 `Vec`, `String`, `Box`, `VecDeque`가 이 할당자를 씁니다. 셸의 `history`는 `VecDeque<String>`입니다.

### 락

할당자는 어디서나 부를 수 있는 전역 변수라서 한 번에 한 곳만 쓰게 해야 합니다. `Lock`은 원자적 명령으로 "사용 중" 표시를 하고, 그동안 **인터럽트도 막습니다**. 막지 않으면 이런 일이 생깁니다.

1. 셸이 락을 잡는다.
2. 인터럽트가 끼어들고, 처리기가 같은 락을 기다린다.
3. 처리기가 끝나야 셸이 이어지는데, 셸이 이어져야 락이 풀린다. → 영원히 멈춤

이 원자적 명령은 MMU와 캐시를 켠 뒤에만 믿고 쓸 수 있습니다. 그래서 v0.3까지는 락이 없었습니다.

---

## 6. 코드 읽는 순서

1. [memory_map.rs](v0.4/kernel/src/bsp/raspberrypi/memory_map.rs)의 `regions()`: 메모리 지도
2. [mmu.rs](v0.4/kernel/src/arch/aarch64/mmu.rs): 지도를 표로 바꾸고 켜기
3. [link.ld](v0.4/kernel/link.ld), [boot.s](v0.4/kernel/src/arch/aarch64/boot.s): 영역 나누기, 스택 두 개
4. [free_list.rs](v0.4/kernel/src/heap/free_list.rs) → [heap/mod.rs](v0.4/kernel/src/heap/mod.rs) → [sync.rs](v0.4/kernel/src/sync.rs): 힙
5. [shell/mod.rs](v0.4/kernel/src/shell/mod.rs)의 `history`, `memory`: 사용하는 쪽

v0.3에서 바뀐 부분만 보려면 프로젝트의 최상위 폴더에서 실행합니다.

```powershell
git diff --no-index v0.3/kernel v0.4/kernel
```

---

## 7. 직접 바꿔 보기

`crash` 명령이 부르는 [exceptions.rs](v0.4/kernel/src/arch/aarch64/exceptions.rs)의 `trigger()`를 바꿔 봅니다.

**1. 코드 고치기.** `0usize`를 `0x80000usize`로 바꾸면 커널 코드에 쓰려고 합니다. 원인이 `permission fault`로 바뀝니다. v0.3이었다면 커널이 조용히 망가졌을 것입니다.

**2. 스택 넘치게 하기.** `trigger()`의 내용을 `recurse(0);`로 바꾸고 다음 함수를 추가하면 `the stack has overflowed`가 나옵니다.

```rust
#[inline(never)]
fn recurse(n: u64) -> u64 {
    let data = core::hint::black_box([n; 32]);
    if n == u64::MAX { 0 } else { recurse(n + 1) + data[0] }
}
```

**3. 힙 다 쓰기.** [shell/mod.rs](v0.4/kernel/src/shell/mod.rs)의 `history()` 안에 `let v: alloc::vec::Vec<u8> = alloc::vec::Vec::with_capacity(65 << 20); println!("{}", v.capacity());`를 넣으면 할당 실패 메시지가 나옵니다.

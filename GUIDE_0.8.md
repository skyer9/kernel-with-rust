# v0.8 가이드: 파일 쓰기와 프로그램 실행하기

v0.7의 프로그램은 카드의 파일을 직접 쓸 수 없었습니다. 카드는 커널만, 그것도 읽기만 했습니다. v0.8에서는 프로그램이 할 수 있는 일이 늘어납니다.

- **파일 쓰기:** 카드에 파일을 만들고, 바꾸고, 지웁니다.
- **파일 시스템 콜:** 프로그램이 파일을 열어 읽고 씁니다.
- **프로그램 실행:** 프로그램이 다른 프로그램을 실행하고 끝나기를 기다립니다.

1. [실행하기](#1-실행하기)
2. [카드를 다루는 태스크](#2-카드를-다루는-태스크)
3. [FAT32에 쓰기](#3-fat32에-쓰기)
4. [파일 시스템 콜](#4-파일-시스템-콜)
5. [프로그램이 프로그램을 실행하기](#5-프로그램이-프로그램을-실행하기)
6. [코드 읽는 순서](#6-코드-읽는-순서)
7. [직접 바꿔 보기](#7-직접-바꿔-보기)

SD 카드와 FAT32 읽기는 [GUIDE_0.7.md](GUIDE_0.7.md)에서 설명했습니다.

> **검증 상태:** QEMU 11.2.0(`raspi4b`)에서는 동작을 확인했습니다. 실제 보드에서는 아직 확인하지 않았습니다. **실제 카드로 시험할 때는 중요한 파일이 없는 카드를 쓰세요.** 드라이버에 QEMU에서 드러나지 않은 오류가 있으면 카드의 내용이 망가질 수 있습니다.

---

## 1. 실행하기

v0.8의 코드는 [v0.8](v0.8/) 폴더에 있습니다. **이 문서의 명령은 `v0.8` 폴더에서 실행합니다.**

```powershell
cd v0.8
cargo xtask qemu        # 터미널로 입출력
cargo xtask qemu -device qemu-xhci,id=x,bus=pcie.1 -device usb-kbd,bus=x.0 -display gtk   # 화면과 USB 키보드
```

`cargo xtask qemu`는 실행할 때마다 카드 이미지를 새로 만듭니다. 그래서 QEMU를 끄면 저장한 파일은 사라집니다. 남아 있는지 보려면 QEMU 안에서 `reboot`을 입력하세요.

실제 보드에서 실행하는 방법은 [v0.2 가이드 2장](GUIDE_0.2.md#2-실제-raspberry-pi-4에서-실행하기)과 같습니다. `cargo xtask deploy`만 `v0.8` 폴더에서 실행하세요.

### 새 명령

| 명령 | 하는 일 |
|---|---|
| `write data/a.txt hello` | 파일에 한 줄 쓰기. 이미 있으면 내용을 모두 바꿈 |
| `rm data/a.txt` | 파일 지우기 |
| `run note buy milk` | 메모 추가. `run note`는 모두 보기 |
| `run launch` | 프로그램을 실행하는 프로그램 |

**고칠 수 있는 파일은 `data` 폴더 안에 있는 것뿐입니다.** 카드에는 `kernel8.img`와 펌웨어도 있어서, 잘못 지우면 부팅할 수 없기 때문입니다.

### 해 볼 것

**1. 저장되는지 확인하기.**

```
> run note buy milk
> reboot
...
> run note
buy milk
```

**2. 프로그램 안에서 프로그램 실행하기.** `launch`도 EL0에서 실행되는 보통 프로그램입니다. `crash`가 잘못되어도 `launch`는 계속 동작합니다.

```
> run launch
type a program name (q to quit)
launch> hello Pi
hello, Pi! I am task 10
system uptime: 1385 ms
launch> crash read
[PROGRAM STOPPED] crash: data abort (permission fault)
  instruction    : 0x4000000230
  memory address : 0x80000
error: Stopped
```

**3. 함께 끝내기.** `launch` 안에서 `launch`를 몇 번 더 실행한 뒤 Ctrl+C를 누르고 `tasks`를 입력합니다. 프로그램이 모두 사라졌습니다.

### 문제 해결

| 메시지 | 확인할 것 |
|---|---|
| `only files in data/ can be changed` | `data/`로 시작하는 경로를 쓰세요. |
| `bad name` | 새 파일의 이름은 영문자, 숫자, `-`, `_`로 8글자, 확장자는 3글자까지입니다. |
| `not found` (쓸 때) | 폴더가 없습니다. 카드에 `data` 폴더가 있는지 확인하세요. |
| `out of memory` | 프로그램이 너무 많이 실행 중입니다. |

---

## 2. 카드를 다루는 태스크

v0.7에서는 셸만 카드를 썼습니다. 이제 여러 프로그램이 동시에 쓰려고 합니다. 여기에는 두 가지 문제가 있습니다.

- 카드는 **한 번에 한 가지 일만** 할 수 있습니다. 두 곳에서 섞어 쓰면 폴더와 FAT이 망가집니다.
- 카드는 **느립니다.** 시스템 콜 처리기는 인터럽트를 끈 채로 실행되므로 몇 ms씩 기다리면 안 됩니다.

그래서 카드를 다루는 태스크(`storage`)를 하나만 두고, 다른 곳에서는 할 일을 줄에 넣습니다. ([storage.rs](v0.8/kernel/src/storage.rs))

```
셸 ────────────┐
프로그램 A ────┼─→ [할 일, 할 일, 할 일] ─→ storage 태스크 ─→ SD 카드
프로그램 B ────┘
```

"할 일"은 클로저입니다. 셸은 `call()`로 맡기고 결과를 기다립니다. 시스템 콜은 `submit()`으로 맡기고 바로 돌아간 뒤, 프로그램을 재웁니다. 프로그램은 1ms마다 `svc`를 다시 실행해서 끝났는지 확인합니다. v0.7의 키보드 입력과 같은 방법입니다.

`reboot`과 `shutdown`도 이 태스크에서 실행합니다. 그래서 파일을 쓰는 도중에 꺼지지 않습니다.

---

## 3. FAT32에 쓰기

코드는 [fat32.rs](v0.8/kernel/src/fs/fat32.rs)의 `write()`와 `remove()`입니다.

### 순서가 중요한 이유

파일 하나를 바꾸려면 카드의 여러 곳을 고쳐야 합니다. 그 사이에 전원이 꺼질 수 있습니다. 옛 내용 위에 바로 쓰면 반은 옛것, 반은 새것인 파일이 남습니다. 그래서 다음 순서로 합니다.

| 순서 | 하는 일 | 여기서 꺼지면 |
|---|---|---|
| 1 | 빈 클러스터를 찾아 FAT에 연결 | 옛 파일 그대로 |
| 2 | 거기에 새 내용 쓰기 | 옛 파일 그대로 |
| 3 | 폴더의 항목이 새 클러스터를 가리키게 함 | 1번이나 2번과 같음 |
| 4 | 옛 클러스터 비우기 | 새 파일 |

3번은 섹터 하나를 쓰는 일입니다. 그 섹터가 쓰이기 전에는 옛 파일, 쓰인 뒤에는 새 파일이 보입니다. 1번이나 4번에서 꺼지면 아무 파일에도 속하지 않는 클러스터가 남습니다. 공간이 조금 낭비될 뿐이고, Windows의 `chkdsk`로 되찾을 수 있습니다.

진짜 카드는 섹터를 쓰는 바로 그 순간에 전원이 꺼지면 주변의 내용까지 망가질 수 있습니다. 이 방법으로도 그것은 막지 못합니다.

### 함께 고쳐야 하는 것

- **FAT 사본:** FAT은 보통 두 벌이 있습니다. 둘 다 고칩니다.
- **빈 공간의 수:** 카드에는 남은 클러스터의 수도 적혀 있습니다. 매번 고치는 대신 처음 쓸 때 "모름"으로 바꿉니다. 다른 운영체제가 필요할 때 다시 셉니다.
- **폴더 늘리기:** 폴더에 빈칸이 없으면 클러스터를 하나 더 연결합니다.

날짜는 모두 1980년 1월 1일로 적힙니다. Pi 4에는 시계가 없어서 커널이 오늘 날짜를 모릅니다.

### 카드에 쓰기

섹터를 쓰는 명령은 24번입니다. ([sd.rs](v0.8/kernel/src/drivers/sd.rs)) 카드는 데이터를 받은 뒤에도 저장하느라 바쁩니다. 13번 명령으로 상태를 물어서 저장이 끝났고 오류가 없었는지 확인합니다.

---

## 4. 파일 시스템 콜

| 번호 | 이름 | 하는 일 |
|---|---|---|
| 6 | `Read` | 읽기 (바뀜) |
| 1 | `Write` | 쓰기 (바뀜) |
| 7 | `Open` | 파일 열기 |
| 8 | `Close` | 닫기. 쓰던 파일이면 카드에 저장 |
| 9 | `Remove` | 지우기 |
| 10 | `Run` | 프로그램 실행 |
| 11 | `Wait` | 끝나기를 기다림 |

### 파일 번호

`Read`와 `Write`는 이제 첫 번째 값으로 **번호**를 받습니다. 0은 키보드, 1은 화면, 2부터는 `Open`으로 연 파일입니다. 키보드, 화면, 파일을 같은 시스템 콜로 다룹니다. Unix의 파일 디스크립터와 같은 생각입니다.

번호는 프로그램마다 따로 있는 표의 위치입니다. 커널의 주소를 주지 않으므로, 프로그램이 아무 번호나 넣어도 자기 표 안에서만 찾습니다. 없는 번호이면 오류입니다.

### 통째로 읽고 통째로 쓰기

`Open`은 파일을 모두 메모리에 읽어 두고, `Close`는 모은 내용을 한꺼번에 저장합니다. 그래서 간단하고, 저장하다 만 파일이 생기지 않습니다. 대신 제한이 있습니다.

- 파일은 256KB까지, 한 프로그램이 동시에 4개까지 열 수 있습니다.
- `Close` 전에 프로그램이 강제로 끝나면 저장되지 않습니다.
- 두 프로그램이 같은 파일을 쓰면 나중에 닫은 쪽의 내용만 남습니다.

프로그램에서는 라이브러리의 `File`을 씁니다. ([note.rs](v0.8/user/src/bin/note.rs))

```rust
let mut file = File::create("data/a.txt")?;
file.write_all(b"hello\n")?;
file.close()?;
```

### 메모리가 모자라지 않게

커널의 힙이 모자라면 커널 전체가 멈춥니다. 프로그램이 파일을 많이 열어서 일부러 그렇게 만들 수 있으면 안 됩니다. 그래서 새 프로그램은 **모든 프로그램이 파일을 한도까지 열어도 될 만큼** 힙이 남아 있을 때만 실행합니다. ([process/mod.rs](v0.8/kernel/src/process/mod.rs)의 `HEAP_RESERVE`)

---

## 5. 프로그램이 프로그램을 실행하기

`Run`은 카드의 `programs` 폴더에서 프로그램을 찾아 실행하고 번호를 돌려줍니다. `Wait`은 그 번호의 프로그램이 끝날 때까지 기다리고 종료 코드를 돌려줍니다.

```rust
let child = user::run("hello Pi")?;
let code = child.wait()?;
```

Unix의 `fork`처럼 자기를 복제하지는 않습니다. 처음부터 새 프로그램을 만듭니다.

| 정할 것 | 이 커널의 규칙 |
|---|---|
| 키보드 입력은 누가 받나? | 실행한 프로그램과 함께 씁니다. 실행한 쪽은 보통 `Wait`에서 기다리므로 섞이지 않습니다. |
| 실행한 쪽이 먼저 끝나면? | 함께 끝납니다. |
| 몇 개까지? | 프로그램마다 8개, 전체 태스크는 32개까지입니다. |

두 번째 규칙 덕분에 Ctrl+C 한 번으로 모두 끝낼 수 있습니다. 끝난 프로그램이 실행했던 프로그램들에 "끝내라"고 표시하고, 그것들이 끝날 때 같은 일이 되풀이됩니다. ([scheduler.rs](v0.8/kernel/src/task/scheduler.rs)의 `kill_children()`)

`Run`을 부탁하고 카드에서 읽는 동안 부탁한 프로그램이 끝날 수도 있습니다. 그러면 아무도 끝내지 않는 프로그램이 생깁니다. 그래서 태스크를 만들기 직전에 부모가 아직 있는지 확인합니다.

---

## 6. 코드 읽는 순서

1. [note.rs](v0.8/user/src/bin/note.rs), [launch.rs](v0.8/user/src/bin/launch.rs) → [lib.rs](v0.8/user/src/lib.rs) → [abi.rs](v0.8/abi.rs): 프로그램 쪽
2. [syscall.rs](v0.8/kernel/src/syscall.rs)의 `handle()` → `with_card()` → `open()`, `close()`: 시스템 콜
3. [process/shared.rs](v0.8/kernel/src/process/shared.rs): 프로그램마다 있는 파일 표와 기다리는 일
4. [storage.rs](v0.8/kernel/src/storage.rs): 카드를 다루는 태스크
5. [fat32.rs](v0.8/kernel/src/fs/fat32.rs)의 `write()` → `allocate()` → `add_entry()` → `free_chain()`: 쓰기

v0.7에서 바뀐 부분만 보려면 프로젝트의 최상위 폴더에서 실행합니다.

```powershell
git diff --no-index v0.7/kernel v0.8/kernel
```

---

## 7. 직접 바꿔 보기

**1. 파일을 읽는 프로그램.** `v0.8/user/src/bin/lines.rs`를 만듭니다.

```rust
#![no_std]
#![no_main]

use user::{File, println};

user::entry!(main);

fn main(path: &str) {
    let mut buffer = [0; 8192];
    let content = File::open(path).and_then(|mut file| file.read_all(&mut buffer));
    match content {
        Ok(content) => {
            let lines = content.iter().filter(|byte| **byte == b'\n').count();
            println!("{lines} lines, {} bytes", content.len());
        }
        Err(e) => println!("{path}: {e:?}"),
    }
}
```

[user/Cargo.toml](v0.8/user/Cargo.toml)의 끝에 추가합니다.

```toml
[[bin]]
name = "lines"
test = false
bench = false
```

`run lines readme.txt`를 실행하면 `6 lines, 211 bytes`처럼 나옵니다.

**2. 한도 바꾸기.** [shared.rs](v0.8/kernel/src/process/shared.rs)의 `MAX_FILE_SIZE`를 `16`으로 바꾸고 `run note`로 메모를 몇 줄 추가합니다. 파일이 16바이트를 넘으려고 하면 `error: TooLarge`가 나오고, 앞서 저장한 메모는 그대로 남습니다.

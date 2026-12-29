//! 빌드 도우미. 사용법: `cargo xtask <command>`
//!
//!   build            실기기용 target/<버전>/kernel8.img 생성 (v0.7부터 QEMU용 sdcard.img도)
//!   qemu [args...]   QEMU용으로 빌드 후 raspi4b 에뮬레이터에서 실행
//!   deploy <dir>     실기기용으로 빌드 후 SD 카드 boot 파티션(<dir>)에 복사
//!
//! 어느 버전의 커널을 쓸지는 명령을 실행한 폴더로 정한다. `v0.1` 폴더 안이면 v0.1,
//! 버전 폴더 밖이면 `LATEST_VERSION`이다.

use std::env;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Result<T> = std::result::Result<T, String>;

const TARGET: &str = "aarch64-unknown-none-softfloat";
/// 버전 폴더 밖에서 실행했을 때 쓸 커널.
const LATEST_VERSION: &str = "v0.8";
const FIRMWARE_FILES: [&str; 3] = ["start4.elf", "fixup4.dat", "bcm2711-rpi-4-b.dtb"];

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => build(false).and_then(|_| sd_image()).map(|_| ()),
        Some("qemu") => qemu(&args[1..]),
        Some("deploy") => deploy(args.get(1)),
        _ => {
            eprintln!("usage: cargo xtask <build | qemu [qemu-args...] | deploy <sd-boot-dir>>");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// 현재 폴더가 속한 버전 폴더의 이름(예: "v0.1").
fn version() -> Result<String> {
    let canonical = |p: PathBuf| {
        p.canonicalize()
            .map_err(|e| format!("cannot resolve {}: {e}", p.display()))
    };
    let root = canonical(project_root())?;
    let cwd = canonical(env::current_dir().map_err(|e| e.to_string())?)?;
    let folder = cwd
        .strip_prefix(&root)
        .ok()
        .and_then(|p| p.iter().next())
        .and_then(|name| name.to_str())
        .filter(|name| root.join(name).join("kernel").join("Cargo.toml").exists());
    Ok(folder.unwrap_or(LATEST_VERSION).to_string())
}

/// 커널 ELF를 빌드하고 raw 바이너리 이미지로 변환한다.
fn build(for_qemu: bool) -> Result<PathBuf> {
    let root = project_root();
    let version = version()?;
    // 패키지 이름에는 점을 쓸 수 없다: v0.1 → kernel-v0-1
    let package = format!("kernel-{}", version.replace('.', "-"));
    println!("kernel version: {version}");

    let mut cargo = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cargo
        .current_dir(&root)
        .args(["build", "-p", &package, "--release", "--target", TARGET]);
    if for_qemu {
        cargo.args(["--features", "qemu"]);
    }
    run(&mut cargo)?;

    let elf = root
        .join("target")
        .join(TARGET)
        .join("release")
        .join(&package);
    let out_dir = root.join("target").join(&version);
    fs::create_dir_all(&out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    let img = out_dir.join(if for_qemu {
        "kernel8-qemu.img"
    } else {
        "kernel8.img"
    });
    run(Command::new(llvm_objcopy()?)
        .args(["--strip-all", "-O", "binary"])
        .arg(&elf)
        .arg(&img))?;

    println!("built {}", img.display());
    Ok(img)
}

/// SD 카드에 넣을 파일 (카드 안의 경로, 원본). v0.7부터 있다.
fn sd_files() -> Result<Vec<(String, PathBuf)>> {
    let version_dir = project_root().join(version()?);
    let extra_files = version_dir.join("sdcard");
    if !extra_files.exists() {
        return Ok(Vec::new());
    }
    let mut files = files_in(&extra_files)?;
    let programs = build_programs(&version_dir)?;
    for (source, _) in files_in(&version_dir.join("user").join("src").join("bin"))? {
        if let Some(name) = source.strip_suffix(".rs") {
            files.push((format!("programs/{name}"), programs.join(name)));
        }
    }
    Ok(files)
}

/// 폴더에 있는 파일의 이름과 경로.
fn files_in(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let error = |e| format!("read {}: {e}", dir.display());
    let mut files = Vec::new();
    // 폴더 안의 폴더도 본다. 이름은 "폴더/파일"이 된다.
    for entry in fs::read_dir(dir).map_err(error)? {
        let entry = entry.map_err(error)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            for (file, path) in files_in(&entry.path())? {
                files.push((format!("{name}/{file}"), path));
            }
        } else {
            files.push((name, entry.path()));
        }
    }
    files.sort();
    Ok(files)
}

/// 사용자 프로그램을 빌드하고, 결과가 있는 폴더를 돌려준다.
fn build_programs(version_dir: &Path) -> Result<PathBuf> {
    // 다른 버전의 프로그램과 이름이 같으므로 폴더를 나눈다.
    let target_dir = project_root().join("target").join(version()?).join("user");
    let mut cargo = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    run(cargo
        .current_dir(version_dir.join("user"))
        .args(["build", "--release", "--bins", "--target", TARGET])
        .args(["--config", "profile.release.strip=true"])
        .arg("--target-dir")
        .arg(&target_dir))?;
    Ok(target_dir.join(TARGET).join("release"))
}

/// QEMU에 연결할 SD 카드 이미지를 만든다. 카드를 쓰지 않는 버전이면 `None`.
fn sd_image() -> Result<Option<PathBuf>> {
    const SECTOR: usize = 512;
    // QEMU의 SD 카드는 크기가 2의 거듭제곱이어야 하고, FAT32는 33MB 이상이어야 한다.
    const IMAGE_SIZE: usize = 64 << 20;
    const PARTITION_START: usize = 1 << 20;
    const PARTITION_FAT32: u8 = 0x0c;

    let files = sd_files()?;
    if files.is_empty() {
        return Ok(None);
    }
    let mut image = vec![0; IMAGE_SIZE];
    let (table, partition) = image.split_at_mut(PARTITION_START);
    // 파티션 표의 첫 항목: 종류, 시작 섹터, 섹터 수. 끝에는 정해진 표시가 있다.
    table[446 + 4] = PARTITION_FAT32;
    table[446 + 8..446 + 12].copy_from_slice(&((PARTITION_START / SECTOR) as u32).to_le_bytes());
    table[446 + 12..446 + 16].copy_from_slice(&((partition.len() / SECTOR) as u32).to_le_bytes());
    table[510..512].copy_from_slice(&[0x55, 0xaa]);

    let path = project_root()
        .join("target")
        .join(version()?)
        .join("sdcard.img");
    write_fat32(partition, &files).map_err(|e| format!("create SD card image: {e}"))?;
    fs::write(&path, &image).map_err(|e| format!("write {}: {e}", path.display()))?;
    println!("built {}", path.display());
    Ok(Some(path))
}

fn write_fat32(partition: &mut [u8], files: &[(String, PathBuf)]) -> std::io::Result<()> {
    let options = fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32);
    fatfs::format_volume(Cursor::new(&mut *partition), options)?;
    let volume = fatfs::FileSystem::new(Cursor::new(partition), fatfs::FsOptions::new())?;
    let root = volume.root_dir();
    for (name, source) in files {
        if let Some((directory, _)) = name.rsplit_once('/') {
            root.create_dir(directory)?;
        }
        let mut file = root.create_file(name)?;
        file.truncate()?;
        file.write_all(&fs::read(source)?)?;
    }
    Ok(())
}

fn qemu(extra_args: &[String]) -> Result<()> {
    let img = build(true)?;
    let mut qemu = Command::new(find_qemu());
    // 다른 카드 이미지를 직접 지정했으면 그것을 쓴다.
    if !extra_args.iter().any(|arg| arg.contains("if=sd"))
        && let Some(card) = sd_image()?
    {
        qemu.arg("-drive")
            .arg(format!("if=sd,format=raw,file={}", card.display()));
    }
    run(qemu
        .args([
            "-M",
            "raspi4b",
            "-serial",
            "stdio",
            "-display",
            "none",
            "-semihosting",
        ])
        .arg("-kernel")
        .arg(&img)
        .args(extra_args))
}

fn deploy(dest: Option<&String>) -> Result<()> {
    let dest = Path::new(
        dest.ok_or("deploy needs the SD card boot directory, e.g. `cargo xtask deploy E:\\`")?,
    );
    if !dest.is_dir() {
        return Err(format!("{} is not a directory", dest.display()));
    }
    let img = build(false)?;
    copy(&img, &dest.join("kernel8.img"))?;
    copy(
        &project_root()
            .join(version()?)
            .join("boot")
            .join("config.txt"),
        &dest.join("config.txt"),
    )?;

    for (name, source) in sd_files()? {
        let target = dest.join(&name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        copy(&source, &target)?;
    }

    let missing: Vec<_> = FIRMWARE_FILES
        .iter()
        .filter(|f| !dest.join(f).exists())
        .collect();
    if !missing.is_empty() {
        println!(
            "warning: firmware files missing in {}: {missing:?}\n  download them from https://github.com/raspberrypi/firmware/tree/master/boot",
            dest.display()
        );
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::copy(from, to).map_err(|e| format!("copy {} -> {}: {e}", from.display(), to.display()))?;
    println!("copied {}", to.display());
    Ok(())
}

/// rustup의 llvm-tools 컴포넌트에 포함된 llvm-objcopy 위치.
fn llvm_objcopy() -> Result<PathBuf> {
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let sysroot = output(Command::new(&rustc).args(["--print", "sysroot"]))?;
    let version = output(Command::new(&rustc).arg("-vV"))?;
    let host = version
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .ok_or("cannot determine host triple from `rustc -vV`")?;
    let exe = if cfg!(windows) {
        "llvm-objcopy.exe"
    } else {
        "llvm-objcopy"
    };
    let path = Path::new(sysroot.trim())
        .join("lib")
        .join("rustlib")
        .join(host)
        .join("bin")
        .join(exe);
    if path.exists() {
        Ok(path)
    } else {
        Err(format!(
            "{} not found; run `rustup component add llvm-tools`",
            path.display()
        ))
    }
}

/// QEMU 실행 파일. 환경변수 QEMU > PATH > Windows 기본 설치 경로 순으로 찾는다.
fn find_qemu() -> PathBuf {
    if let Ok(q) = env::var("QEMU") {
        return q.into();
    }
    let default_win = Path::new(r"C:\Program Files\qemu\qemu-system-aarch64.exe");
    if cfg!(windows)
        && default_win.exists()
        && Command::new("qemu-system-aarch64")
            .arg("--version")
            .output()
            .is_err()
    {
        return default_win.to_path_buf();
    }
    "qemu-system-aarch64".into()
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd
        .status()
        .map_err(|e| format!("failed to start {:?}: {e}", cmd.get_program()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{:?} exited with {status}", cmd.get_program()))
    }
}

fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .output()
        .map_err(|e| format!("failed to start {:?}: {e}", cmd.get_program()))?;
    if !out.status.success() {
        return Err(format!(
            "{:?} exited with {}",
            cmd.get_program(),
            out.status
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

use std::env;
use std::path::Path;
use std::process::Command;

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let kernel = Path::new(&manifest_dir);
    let script = kernel.join("link.ld");
    println!("cargo:rerun-if-changed={}", script.display());
    println!("cargo:rustc-link-arg-bins=-T{}", script.display());
    println!("cargo:rerun-if-changed=build.rs");
    build_programs(kernel.parent().unwrap());
}

/// 사용자 프로그램을 먼저 빌드한다. 결과(ELF 파일)는 커널이 `include_bytes!`로 포함한다.
fn build_programs(version_dir: &Path) {
    let user = version_dir.join("user");
    for path in [&user, &version_dir.join("abi.rs")] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let target = env::var("TARGET").unwrap();
    // 지금 실행 중인 cargo가 target 폴더를 잠그고 있으므로 다른 폴더를 쓴다.
    let target_dir = Path::new(&env::var("OUT_DIR").unwrap()).join("user");
    let status = Command::new(env::var("CARGO").unwrap())
        .current_dir(&user)
        .args(["build", "--release", "--bins", "--target", &target])
        .args(["--config", "profile.release.strip=true"])
        .arg("--target-dir")
        .arg(&target_dir)
        // clippy로 검사할 때도 프로그램은 보통의 rustc로 빌드한다.
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("cannot run cargo");
    assert!(status.success(), "cannot build the user programs");
    println!(
        "cargo:rustc-env=PROGRAMS={}",
        target_dir.join(&target).join("release").display()
    );
}

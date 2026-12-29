use std::path::Path;

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let script = Path::new(&manifest_dir).join("link.ld");
    println!("cargo:rerun-if-changed={}", script.display());
    println!("cargo:rustc-link-arg-bins=-T{}", script.display());
    // 기본값(64KB)이면 파일에 빈 곳이 많이 생긴다.
    println!("cargo:rustc-link-arg-bins=-zmax-page-size=4096");
}

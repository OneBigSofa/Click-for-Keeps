#[path = "src/brand.rs"]
#[allow(dead_code)]
mod brand;
#[path = "src/win_resources.rs"]
mod win_resources;

// Rust's standalone Windows GNU distribution doesn't always ship libshlwapi.
// Resolve that import from the same prebuilt Windows SDK archive as windows-sys.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/brand.rs");
    println!("cargo:rerun-if-changed=src/win_resources.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    if std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-gnu") {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        std::fs::write(out.join("libshlwapi.a"), "INPUT ( -lwindows.0.52.0 )\n").unwrap();
        println!("cargo:rustc-link-search=native={}", out.display());
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        win_resources::install();
    }
}

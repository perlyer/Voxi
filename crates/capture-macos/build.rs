use std::{env, path::PathBuf, process::Command};

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_os != "macos" || target_arch != "aarch64" {
        println!("cargo:rerun-if-changed=build.rs");
        return;
    }

    let package =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../native/macos-capture");
    let status = Command::new("swift")
        .args(["build", "--package-path"])
        .arg(&package)
        .args([
            "--configuration",
            "release",
            "--arch",
            "arm64",
            "--product",
            "VoxiCapture",
        ])
        .status()
        .expect("Swift must be installed to build VoxiCapture");
    assert!(
        status.success(),
        "pinned arm64 VoxiCapture Swift build failed"
    );

    let library_dir = package.join(".build/arm64-apple-macosx/release");
    println!("cargo:rustc-link-search=native={}", library_dir.display());
    println!("cargo:rustc-link-lib=static=VoxiCapture");
    println!("cargo:rustc-link-lib=framework=ScreenCaptureKit");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rustc-link-lib=framework=CoreMedia");
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
    println!("cargo:rerun-if-changed={}", package.display());
}

fn main() {
    // The target, not `cfg!`: a build script's own cfg describes the host.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_touch_id();
    }
    tauri_build::build()
}

fn build_touch_id() {
    use std::process::Command;

    const SOURCE: &str = "src/touch_id.swift";
    println!("cargo:rerun-if-changed={SOURCE}");

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x86_64",
    };
    let sdk = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .expect("run xcrun (install the Xcode command line tools)");
    let sdk = String::from_utf8(sdk.stdout).expect("SDK path");
    let sdk = sdk.trim();

    // CryptoKit's first version, and the bundle's minimumSystemVersion.
    let status = Command::new("xcrun")
        .args(["swiftc", "-emit-library", "-static", "-parse-as-library"])
        .args(["-O", "-module-name", "TwofauTouchId", "-sdk", sdk])
        .args(["-target", &format!("{arch}-apple-macosx10.15")])
        // The shims backport concurrency and generics this file doesn't use, and
        // live in the toolchain, where the linker wouldn't find them.
        .args(["-runtime-compatibility-version", "none"])
        .args(["-o", &format!("{out_dir}/libtwofau_touch_id.a"), SOURCE])
        .status()
        .expect("run swiftc (install the Xcode command line tools)");
    assert!(status.success(), "swiftc failed on {SOURCE}");

    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static=twofau_touch_id");
    // The Swift runtime ships with macOS; the SDK holds its link stubs.
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
}

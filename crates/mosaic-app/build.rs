use std::{env, path::PathBuf, process::Command};

fn stage_pdfium() {
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("aarch64") => "arm64",
        _ => panic!("Mosaic needs an x64 or ARM64 Windows PDFium bundle"),
    };
    // Cargo places OUT_DIR below <profile>/build/, with a variable number of subdirectories.
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let profile = out
        .ancestors()
        .find(|dir| dir.ends_with("build"))
        .and_then(|dir| dir.parent())
        .expect("Cargo profile directory");
    let script = "../../scripts/fetch_pdfium.py";
    println!("cargo::rerun-if-changed={script}");
    println!("cargo::rerun-if-changed=../../assets/pdfium");
    let status = Command::new("python")
        .args([script, "--arch", arch, "--dest-dir"])
        .arg(profile)
        .status()
        .expect("Python 3.11+ is required to unpack the bundled PDFium runtime");
    assert!(
        status.success(),
        "failed to stage the offline PDFium bundle"
    );
    for file in ["pdfium.dll", "PDFium-LICENSES.txt"] {
        println!("cargo::rerun-if-changed={}", profile.join(file).display());
    }
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        stage_pdfium();
        println!("cargo::rerun-if-changed=mosaic.rc");
        println!("cargo::rerun-if-changed=../../assets/icons/icon.ico");
        embed_resource::compile_for("mosaic.rc", ["mosaic-app"], embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed the Mosaic Windows icon");
    }
}

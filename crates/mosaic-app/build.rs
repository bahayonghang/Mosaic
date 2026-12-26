fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo::rerun-if-changed=mosaic.rc");
        println!("cargo::rerun-if-changed=../../assets/icons/icon.ico");
        embed_resource::compile_for("mosaic.rc", ["mosaic-app"], embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed the Mosaic Windows icon");
    }
}

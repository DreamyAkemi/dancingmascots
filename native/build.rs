// Embeds the app icon and manifest (modern controls, sharp on every display) into the Windows .exe.
// If no resource compiler is available (e.g. when only checking the code from Linux), the build still
// succeeds, just without them.
fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").map(|t| t == "windows").unwrap_or(false) {
        let _ = embed_resource::compile("app.rc", embed_resource::NONE).manifest_optional();
    }
}

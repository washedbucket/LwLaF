//! A Tauri app's build script has nothing to generate here: the configuration is read by `generate_context!` and
//! by the `lwlaf` tool.

#[derive(Default)]
pub struct Attributes;

impl Attributes {
    pub fn new() -> Attributes {
        Attributes
    }
}

pub fn build() {
    // The `cfg`s a Tauri app's sources test.
    println!("cargo:rustc-check-cfg=cfg(desktop)");
    println!("cargo:rustc-check-cfg=cfg(mobile)");
    println!("cargo:rustc-check-cfg=cfg(dev)");
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    println!("cargo:rustc-cfg={}", if target == "android" || target == "ios" { "mobile" } else { "desktop" });
    println!("cargo:rerun-if-changed=tauri.conf.json");
}

pub fn try_build(_: Attributes) -> Result<(), Box<dyn std::error::Error>> {
    build();
    Ok(())
}

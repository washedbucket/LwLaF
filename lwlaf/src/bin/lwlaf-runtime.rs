//! The generic LwLaF runtime: built once per platform, an app is appended to it with `lwlaf bundle`. Apps with
//! their own Rust commands build their own runtime with `lwlaf::Builder` instead.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    lwlaf::Builder::new().run()
}

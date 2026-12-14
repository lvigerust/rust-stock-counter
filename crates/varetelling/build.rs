//! On macOS, embeds `Info.plist`, which names the application in the menu
//! bar. On Windows, embeds `icon.ico` as the executable's icon.

use std::{env, path::Path};

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR");
    let manifest_dir = Path::new(&manifest_dir);
    embed_info_plist(manifest_dir);
    embed_windows_icon(manifest_dir);
}

/// Without an app bundle, macOS names the application in the menu bar after
/// the executable. A property list in the binary's `__info_plist` section
/// is read as the bundle's, so its `CFBundleName` is shown instead.
fn embed_info_plist(manifest_dir: &Path) {
    let plist = manifest_dir.join("Info.plist");
    println!("cargo:rerun-if-changed={}", plist.display());
    if target_os() == "macos" {
        println!(
            "cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            plist.display()
        );
    }
}

/// Explorer and the taskbar show an executable's first icon resource, and
/// GPUI loads the same one for the window. `icon.ico` is the red logo,
/// padded to a square, at the sizes Windows asks for (16 to 256 pixels).
fn embed_windows_icon(manifest_dir: &Path) {
    let icon = manifest_dir.join("icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if target_os() == "windows" {
        winresource::WindowsResource::new()
            .set_icon(&icon.to_string_lossy())
            .set("ProductName", "Scala Bad")
            .set("FileDescription", "Scala Bad")
            .compile()
            .expect("the Windows resource compiles");
    }
}

/// The OS being built for. A build script runs on the host, so `cfg!` would
/// describe the host instead.
fn target_os() -> String {
    env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets CARGO_CFG_TARGET_OS")
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/tray-on.ico");
    println!("cargo:rerun-if-changed=assets/tray-off.ico");
    println!("cargo:rerun-if-changed=assets/tray-error.ico");

    let mut res = winresource::WindowsResource::new();
    res.set("FileDescription", "JustMute — 麦克风快捷静音");
    res.set("ProductName", "JustMute");
    res.set("InternalName", "JustMute");
    res.set("OriginalFilename", "JustMute.exe");
    res.set("LegalCopyright", "Copyright (c) 2026 JustMute contributors");
    res.set_icon_with_id("assets/app.ico", "1");
    res.set_icon_with_id("assets/tray-on.ico", "101");
    res.set_icon_with_id("assets/tray-off.ico", "102");
    res.set_icon_with_id("assets/tray-error.ico", "103");
    res.set_manifest_file("app.manifest");
    res.set_language(0x0804); // zh-CN for version information
    if let Err(err) = res.compile() {
        panic!("failed to compile Windows resources: {err}");
    }
}

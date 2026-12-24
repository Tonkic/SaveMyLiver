fn main() {
    println!("cargo:rerun-if-env-changed=SML_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=SML_DEV_VERSION");
    let mut version = env!("CARGO_PKG_VERSION").to_owned();
    if std::env::var("SML_BUILD_CHANNEL").as_deref() == Ok("beta") {
        let dev = std::env::var("SML_DEV_VERSION").expect("missing beta display version");
        let (base, serial) = dev
            .split_once(".dev")
            .expect("invalid beta display version");
        assert!(base.split('.').count() == 3 && base.split('.').all(|n| n.parse::<u32>().is_ok()));
        assert!(serial.parse::<u64>().is_ok_and(|n| n > 0));
        version = dev;
    }
    println!("cargo:rustc-env=SML_DISPLAY_VERSION={version}");
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let ico = "docs/assets/savemyliver.ico";
        println!("cargo:rerun-if-changed={ico}");
        winresource::WindowsResource::new()
            .set_icon(ico)
            .set("ProductName", "SaveMyLiver")
            .set("ProductVersion", &version)
            .set("FileVersion", &version)
            .set("FileDescription", "护肝酱 · SaveMyLiver")
            .compile()
            .expect("compile SaveMyLiver icon with Windows SDK");
    }
}

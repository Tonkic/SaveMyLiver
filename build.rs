fn main() {
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let ico = "docs/assets/savemyliver.ico";
        println!("cargo:rerun-if-changed={ico}");
        winresource::WindowsResource::new()
            .set_icon(ico)
            .set("ProductName", "SaveMyLiver")
            .set("FileDescription", "护肝酱 · SaveMyLiver")
            .compile()
            .expect("compile SaveMyLiver icon with Windows SDK");
    }
}

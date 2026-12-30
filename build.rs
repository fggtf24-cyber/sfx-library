fn main() {
    println!("cargo:rerun-if-changed=build/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("build/icon.ico")
            .set("FileDescription", "SFX Library")
            .set("ProductName", "SFX Library")
            .compile()
            .unwrap();
    }
}

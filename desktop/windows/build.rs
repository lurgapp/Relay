fn main() {
    slint_build::compile("ui/app.slint").expect("failed to compile Slint UI");

    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/relay.ico")
                .set("ProductName", "Relay")
                .set("FileDescription", "Relay — Offline-first P2P/Mesh Messenger")
                .set("CompanyName", "Relay")
                .set("LegalCopyright", "MIT License")
                .set("InternalName", "relay")
                .set("OriginalFilename", "relay.exe");
            if let Err(err) = res.compile() {
                panic!("failed to embed Windows resource metadata: {err}");
            }
        }
    }

    println!("cargo:rerun-if-changed=assets/relay.ico");
}

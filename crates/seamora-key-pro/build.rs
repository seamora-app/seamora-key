fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icons/AppIcon.ico");
        res.set_manifest_file("../../assets/windows/app.manifest");
        res.set("ProductName", "Seamora Key Pro");
        res.set(
            "FileDescription",
            "Seamora Key Pro Vietnamese keyboard & voice typing",
        );
        res.set("CompanyName", "Daniel Do (seamora.app)");
        res.set("LegalCopyright", "© 2026 Daniel Do");
        res.set("OriginalFilename", "seamora-key-pro.exe");
        res.set("InternalName", "seamora-key-pro");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {e}");
        }
    }
}

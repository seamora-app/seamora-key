fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icons/AppIcon.ico");
        res.set_manifest_file("../../assets/windows/app.manifest");
        res.set("ProductName", "CakCak");
        res.set("FileDescription", "CakCak Vietnamese keyboard");
        res.set("CompanyName", "Daniel Do (seamora.app)");
        res.set("LegalCopyright", "© 2026 Daniel Do");
        res.set("OriginalFilename", "CakCak.exe");
        // Stable identity that installers read from the signed file.
        res.set("InternalName", "vn.key.seamora.app");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {e}");
        }
    }
}

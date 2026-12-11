fn main() {
    println!("cargo:rerun-if-changed=../warpdl-app/assets/app_icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        let ver = env!("CARGO_PKG_VERSION");
        res.set_icon("../warpdl-app/assets/app_icon.ico");
        res.set("ProductName", "WarpDL");
        res.set("FileDescription", "WarpDL Setup");
        res.set("OriginalFilename", "WarpDL-Setup.exe");
        res.set("CompanyName", "WarpDL");
        res.set("LegalCopyright", "Copyright (c) 2026 WarpDL");
        res.set("ProductVersion", ver);
        res.set("FileVersion", ver);
        res.compile().expect("Failed to compile Windows icon resource");
    }
}

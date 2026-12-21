fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Wulfify");
        res.set("FileDescription", "Wulfify");
        res.set("InternalName", "Wulfify");
        res.set("OriginalFilename", "Wulfify.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed exe icon: {e}");
        }
    }
}

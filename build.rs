// Embeds the app icon + version info into the Windows executable, so Explorer, the taskbar,
// Alt-Tab and the file properties all show Grim instead of a generic executable.
// assets/grim.ico is generated from the brand mark with: grim --export-icon assets/grim.ico

fn main() {
    println!("cargo:rerun-if-changed=assets/grim.ico");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(target_os = "windows")]
    {
        if std::path::Path::new("assets/grim.ico").exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/grim.ico");
            res.set("ProductName", "Grim");
            res.set("FileDescription", "Grim - local dictation for Windows");
            res.set("CompanyName", "Grim");
            res.set("LegalCopyright", "MIT licence");
            res.set("OriginalFilename", "grim.exe");
            if let Err(e) = res.compile() {
                panic!("compiling Windows resources: {e}");
            }
        }
    }
}

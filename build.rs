// Embeds the app icon + version info into the Windows executable, so Explorer, the taskbar,
// Alt-Tab and the file properties all show Grim instead of a generic executable.
// assets/grim.ico is generated from the brand mark with: grim --export-icon assets/grim.ico

fn main() {
    println!("cargo:rerun-if-changed=assets/grim.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        if let Some(vk) = std::env::var_os("VULKAN_SDK") {
            let lib_dir = std::path::Path::new(&vk).join("Lib");
            if lib_dir.is_dir() {
                println!("cargo:rustc-link-search=native={}", lib_dir.display());
            }
        }
        let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
        if target_env == "gnu" {
            // Link libstdc++ and winpthread statically at the end of the linker line so
            // grim.exe stays a single standalone binary with no external MinGW runtime DLLs.
            println!(
                "cargo:rustc-link-arg=-Wl,-Bstatic,-lstdc++,-l:libpthread.a,-Bdynamic,-lmingwex,-lmsvcrt,-lkernel32"
            );
        }
        #[cfg(target_os = "windows")]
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

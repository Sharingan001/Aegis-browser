//! Gives `aegis.exe` its icon, and the names that Windows shows under Properties, Details.
//! Also says which libraries of Windows it can do without.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=branding/icons/aegis.ico");
    // Loaded on first use: the "N" editions of Windows do not have them (D-052).
    println!("cargo:rustc-link-arg=/DELAYLOAD:mfplat.dll");
    println!("cargo:rustc-link-arg=/DELAYLOAD:mfreadwrite.dll");
    println!("cargo:rustc-link-arg=/DELAYLOAD:mf.dll");
    println!("cargo:rustc-link-arg=delayimp.lib");
    // A test program that does not use them is no problem.
    println!("cargo:rustc-link-arg=/IGNORE:4199");
    // The tests get it as well, or they would test another memory manager than people use.
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("branding/aegis.manifest");
    println!("cargo:rerun-if-changed=branding/aegis.manifest");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    winresource::WindowsResource::new()
        .set_icon("branding/icons/aegis.ico")
        .set("ProductName", "Aegis")
        .set("FileDescription", "Aegis")
        .set("CompanyName", "Kavryn")
        .set("LegalCopyright", "Copyright (c) 2026 Ishan Munday")
        .compile()
        .expect("the Windows SDK has rc.exe");
}

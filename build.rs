//! Gives `aegis.exe` its icon, and the names that Windows shows under Properties, Details.
//! Also says which libraries of Windows it can do without.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=branding/icons/aegis.ico");
    // Loaded on first use: the "N" editions of Windows do not have them (D-052).
    println!("cargo:rustc-link-arg=/DELAYLOAD:mfplat.dll");
    println!("cargo:rustc-link-arg=/DELAYLOAD:mfreadwrite.dll");
    println!("cargo:rustc-link-arg=delayimp.lib");
    // A test program that does not use them is no problem.
    println!("cargo:rustc-link-arg=/IGNORE:4199");
    winresource::WindowsResource::new()
        .set_icon("branding/icons/aegis.ico")
        .set("ProductName", "Aegis")
        .set("FileDescription", "Aegis")
        .set("CompanyName", "Kavryn")
        .set("LegalCopyright", "Copyright (c) 2026 Ishan Munday")
        .compile()
        .expect("the Windows SDK has rc.exe");
}

//! Gives `aegis.exe` its icon, and the names that Windows shows under Properties, Details.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=branding/icons/aegis.ico");
    winresource::WindowsResource::new()
        .set_icon("branding/icons/aegis.ico")
        .set("ProductName", "Aegis")
        .set("FileDescription", "Aegis")
        .set("CompanyName", "Kavryn")
        .set("LegalCopyright", "Copyright (c) 2026 Ishan Munday")
        .compile()
        .expect("the Windows SDK has rc.exe");
}

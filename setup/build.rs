//! Packs the files in the folder `AEGIS_FILES` into the installer. Without that
//! variable, the result has nothing to install and is the uninstaller.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

include!("src/files.rs");

fn main() {
    println!("cargo:rerun-if-env-changed=AEGIS_FILES");
    println!("cargo:rerun-if-changed=src/files.rs");
    println!("cargo:rerun-if-changed=../Cargo.toml");
    let manifest = fs::read_to_string("../Cargo.toml").unwrap();
    let version = manifest
        .lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .expect("the browser has a version");
    println!("cargo:rustc-env=AEGIS_VERSION={version}");
    // Buttons as Windows draws them today, and no question for administrator rights.
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='amd64' publicKeyToken='6595b64144ccf1df' language='*'"
    );
    println!("cargo:rerun-if-changed=../branding/icons/aegis.ico");
    winresource::WindowsResource::new()
        .set_icon("../branding/icons/aegis.ico")
        .set("ProductName", "Aegis")
        .set("ProductVersion", version)
        .set("FileVersion", version)
        .set("FileDescription", "Aegis Setup")
        .set("CompanyName", "Kavryn")
        .set("LegalCopyright", "Copyright (c) 2026 Ishan Munday")
        .compile()
        .expect("the Windows SDK has rc.exe");

    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("files.zst");
    let packed = File::create(out).unwrap();
    if let Some(folder) = std::env::var_os("AEGIS_FILES").map(PathBuf::from) {
        let mut encoder = zstd::Encoder::new(packed, 19).unwrap();
        let files = FILES.map(|name| {
            let path = folder.join(name);
            println!("cargo:rerun-if-changed={}", path.display());
            fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        });
        // The size of everything, then the size and the content of each.
        let all: usize = files.iter().map(Vec::len).sum();
        encoder.write_all(&(all as u64).to_le_bytes()).unwrap();
        for data in files {
            encoder
                .write_all(&(data.len() as u64).to_le_bytes())
                .unwrap();
            encoder.write_all(&data).unwrap();
        }
        encoder.finish().unwrap();
    }
}

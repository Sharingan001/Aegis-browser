/// Everything the installer writes, in this order, and the uninstaller removes.
/// The browser comes last: without it, a half-finished installation cannot start.
pub const FILES: [&str; 7] = [
    "msvcp140.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "aegis.ico",
    "LICENSES.txt",
    "uninstall.exe",
    "aegis.exe",
];

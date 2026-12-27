/// Everything the installer writes, in this order, and the uninstaller removes.
/// The browser comes last: without it, a half-finished installation cannot start.
pub const FILES: [&str; 9] = [
    "msvcp140.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "libEGL.dll",
    "libGLESv2.dll",
    "aegis.ico",
    "LICENSES.txt",
    "uninstall.exe",
    "aegis.exe",
];

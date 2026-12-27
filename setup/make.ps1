# Makes and tests the installer from a built browser. Prints where the installer is.
#   setup\make.ps1 -Browser path\to\aegis.exe -Target folder\for\build\output
param([Parameter(Mandatory)][string]$Browser, [Parameter(Mandatory)][string]$Target)
$ErrorActionPreference = 'Stop'

function Invoke-Cargo {
    cargo @args
    if ($LASTEXITCODE) { throw "cargo $args failed" }
}

$root = Split-Path $PSScriptRoot
$files = Join-Path $Target 'files'
New-Item -ItemType Directory -Force $files | Out-Null
Copy-Item $Browser "$files\aegis.exe"
Copy-Item "$root\branding\icons\aegis.ico" $files

# ANGLE, which draws (D-059). The library `mozangle` leaves it in a folder that Cargo 1.100 has moved.
$angle = Get-ChildItem "$(Split-Path $Browser)\build" -Recurse -Filter libEGL.dll | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $angle) { throw "ANGLE was not built beside $Browser" }
foreach ($name in 'libEGL.dll', 'libGLESv2.dll') { Copy-Item "$($angle.DirectoryName)\$name" $files }

# Microsoft's runtime, from the Visual Studio that linked the browser.
$studio = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
$version = (Get-Content "$studio\VC\Auxiliary\Build\Microsoft.VCRedistVersion.default.txt").Trim()
foreach ($name in 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
    Copy-Item "$studio\VC\Redist\MSVC\$version\x64\Microsoft.VC*.CRT\$name" $files
}

$env:CARGO_TARGET_DIR = $Target
Push-Location $PSScriptRoot
try {
    # Built without files, the installer is the uninstaller.
    $env:AEGIS_FILES = $null
    Invoke-Cargo build --release --locked --bins --examples
    Copy-Item "$Target\release\aegis-setup.exe" "$files\uninstall.exe"
    cmd /c "`"$Target\release\examples\licenses.exe`" > `"$files\LICENSES.txt`""
    if ($LASTEXITCODE) { throw 'the licenses could not be collected' }
    $env:AEGIS_FILES = $files
    Invoke-Cargo test --release --locked
} finally {
    $env:AEGIS_FILES = $null
    Pop-Location
}
"$Target\release\aegis-setup.exe"

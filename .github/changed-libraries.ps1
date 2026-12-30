# Cargo compiles a library again when its files are newer than the last build, and on
# GitHub every file is new. This gives old dates to the libraries in vendor/ whose exact
# version is in the restored build. All others are compiled again (D-045).
# Run it after restoring the build, and with -Built after everything was compiled.
param([switch]$Built)
$ErrorActionPreference = 'Stop'

foreach ($library in Get-ChildItem vendor -Directory) {
    $mark = "$env:CARGO_TARGET_DIR\vendor-$($library.Name)"
    $version = git rev-parse "HEAD:vendor/$($library.Name)"
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    if ($Built) {
        Set-Content $mark $version
    } elseif ((Test-Path $mark) -and (Get-Content $mark) -eq $version) {
        Get-ChildItem $library.FullName -Recurse -File | ForEach-Object { $_.LastWriteTime = '2020-01-01' }
    } else {
        "$($library.Name) is compiled again"
        # A build that stops halfway must not pass for the version before.
        if (Test-Path $mark) {
            Remove-Item $mark
            # Nothing uses the old files again, and they would be kept for ever (D-077).
            cargo clean --release --locked --package $library.Name
            if ($LASTEXITCODE) { exit $LASTEXITCODE }
        }
    }
}

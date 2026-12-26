$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
cargo test
if ($LASTEXITCODE -ne 0) { throw 'Tests failed' }
cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
New-Item -ItemType Directory -Force dist | Out-Null
Compress-Archive -Path target/release/rustapk.exe -DestinationPath dist/RustAPK-0.1.0-Portable.zip -Force
$iscc = Get-Command ISCC.exe -ErrorAction SilentlyContinue
if ($iscc) {
    & $iscc.Source installer/RustAPK.iss
    if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed' }
} else { Write-Warning 'Inno Setup not on PATH; portable ZIP only.' }

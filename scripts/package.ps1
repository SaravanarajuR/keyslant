# Builds a release and packs it into dist\KeySlant-v<version>-windows-x64.zip
# Usage (from the project folder):  powershell -ExecutionPolicy Bypass -File scripts\package.ps1
# Add -NoBuild to package an existing target\release\keyslant.exe.
param([switch]$NoBuild)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
if (-not $NoBuild) {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

$name = "KeySlant-v$version-windows-x64"
$stage = Join-Path "dist" $name
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null

Copy-Item target\release\keyslant.exe $stage
# config.toml is deliberately NOT shipped: the default layout is built into the exe, and
# without a config file KeySlant opens Settings on first run with a welcome message.
# Clicking Save then creates config.toml next to the exe.
Copy-Item README.md, LICENSE $stage
Copy-Item assets\OFL.txt (Join-Path $stage "FONT-LICENSE-OFL.txt")

$zip = Join-Path "dist" "$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$stage\*" -DestinationPath $zip

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Out-File -Encoding ascii (Join-Path "dist" "$name.zip.sha256")
Write-Host "Packaged $zip"
Write-Host "SHA256 $hash"

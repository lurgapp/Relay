# Builds Relay for Windows (x64), packages Portable ZIP, and compiles Inno Setup installer.
# Run on Windows 10/11 from any directory:
#   powershell -ExecutionPolicy Bypass -File desktop\windows\installer\build-windows.ps1

param(
    [switch]$SkipCargoBuild
)

$ErrorActionPreference = "Stop"

$InstallerDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ProjectDir   = Split-Path -Parent $InstallerDir
$RepoRoot     = Split-Path -Parent (Split-Path -Parent $ProjectDir)
$DistDir      = Join-Path $ProjectDir "dist"

# Read version directly from Cargo.toml
$CargoToml = Get-Content (Join-Path $ProjectDir "Cargo.toml") -Raw
if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Could not parse package version from desktop/windows/Cargo.toml"
}

Write-Host "==> Relay Windows build v$Version" -ForegroundColor Cyan

if (-not $SkipCargoBuild) {
    Push-Location $ProjectDir
    try {
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) {
            Write-Host "Retrying cargo build --release without --locked..." -ForegroundColor Yellow
            cargo build --release
            if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
        }
    } finally {
        Pop-Location
    }
}

$ExePath = Join-Path $ProjectDir "target\release\relay.exe"
if (-not (Test-Path $ExePath)) {
    throw "Binary not found: $ExePath"
}

New-Item -ItemType Directory -Force -Path $DistDir | Out-Null

# 1. Portable ZIP package
$PortableStage = Join-Path $DistDir "Relay-Portable-$Version-x64"
$PortableZip   = Join-Path $DistDir "Relay-Portable-$Version-x64.zip"
if (Test-Path $PortableStage) { Remove-Item $PortableStage -Recurse -Force }
if (Test-Path $PortableZip)   { Remove-Item $PortableZip -Force }

New-Item -ItemType Directory -Force -Path $PortableStage | Out-Null
Copy-Item $ExePath (Join-Path $PortableStage "relay.exe")
Copy-Item (Join-Path $ProjectDir "assets\relay.ico") (Join-Path $PortableStage "relay.ico")
Copy-Item (Join-Path $RepoRoot "LICENSE") (Join-Path $PortableStage "LICENSE")

@"
Relay $Version — Portable Windows x64
=====================================

Run relay.exe to start Relay.

Data folders:
  Database & media: %LOCALAPPDATA%\Relay\
  Settings:         %APPDATA%\Relay\settings.json

LAN / P2P discovery requires Windows Defender Firewall access for:
  - TCP port 47471 (inbound & outbound)
  - UDP port 47472 (inbound & outbound)

Example (run in Administrator PowerShell/CMD):
  netsh advfirewall firewall add rule name="Relay Mesh (TCP-In)" dir=in action=allow protocol=TCP localport=47471 program="%CD%\relay.exe" enable=yes
  netsh advfirewall firewall add rule name="Relay Mesh (UDP-In)" dir=in action=allow protocol=UDP localport=47472 program="%CD%\relay.exe" enable=yes
"@ | Set-Content -Path (Join-Path $PortableStage "README.txt") -Encoding UTF8

Compress-Archive -Path "$PortableStage\*" -DestinationPath $PortableZip -CompressionLevel Optimal
Remove-Item $PortableStage -Recurse -Force
Write-Host "==> Created $PortableZip" -ForegroundColor Green

# 2. Inno Setup installer
$Iscc = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
if (-not $Iscc) {
    $Candidates = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe"
    )
    foreach ($c in $Candidates) {
        if (Test-Path $c) { $Iscc = @{ Source = $c }; break }
    }
}

if ($Iscc) {
    $IssFile = Join-Path $InstallerDir "relay.iss"
    & $Iscc.Source "/DMyAppVersion=$Version" $IssFile
    if ($LASTEXITCODE -ne 0) { throw "ISCC.exe failed" }
    Write-Host "==> Created $(Join-Path $DistDir "Relay-Setup-$Version-x64.exe")" -ForegroundColor Green
} else {
    Write-Warning "Inno Setup (ISCC.exe) not found; skipped installer EXE. Install with: choco install innosetup -y"
}

# 3. SHA256SUMS
$Sums = @()
Get-ChildItem $DistDir -File | Where-Object { $_.Name -like "Relay-*.exe" -or $_.Name -like "Relay-*.zip" } | ForEach-Object {
    $Hash = (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower()
    $Sums += "$Hash  $($_.Name)"
}
$Sums | Set-Content -Path (Join-Path $DistDir "SHA256SUMS.txt") -Encoding ASCII
Write-Host "==> Wrote SHA256SUMS.txt" -ForegroundColor Green

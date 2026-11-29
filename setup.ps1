[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

if (-not (Get-Command rustup.exe -ErrorAction SilentlyContinue)) {
    throw "Rustup is not installed. Install Rust from https://rustup.rs/, then rerun setup.ps1."
}

rustup toolchain install stable
if ($LASTEXITCODE -ne 0) {
    throw "Could not install the stable Rust toolchain."
}

Write-Host "Rust stable is installed. No global default toolchain was changed."
Write-Host "Install Visual Studio C++ Build Tools for MSVC, or MSYS2 MinGW-w64 for GNU."
Write-Host "Run: .\mouse-plus.cmd --help"

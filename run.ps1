[CmdletBinding()]
param(
    [Parameter(Position = 0, ValueFromRemainingArguments = $true)]
    [string[]]$Arguments
)

$ErrorActionPreference = "Stop"

$cargo = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargo) {
    throw "Cargo was not found. Install Rust from https://rustup.rs/ and restart the terminal."
}

$hostLine = & rustc -vV | Select-String '^host:'
$hostTriple = if ($hostLine) { $hostLine.ToString().Split(':', 2)[1].Trim() } else { "" }
$previousDirectory = Get-Location
$previousRustFlags = $env:RUSTFLAGS

try {
    Set-Location $PSScriptRoot

    if ($hostTriple.EndsWith("-windows-gnu")) {
        $mingwLib = "C:\msys64\mingw64\lib"
        if (-not (Test-Path $mingwLib)) {
            throw "The GNU Rust toolchain needs MinGW-w64. Install MSYS2 MinGW-w64 or use Rust MSVC with Visual Studio C++ Build Tools."
        }
        $linkerFlags = "-C linker=rust-lld.exe -L native=$mingwLib"
        if ($previousRustFlags) {
            $env:RUSTFLAGS = "$previousRustFlags $linkerFlags"
        } else {
            $env:RUSTFLAGS = $linkerFlags
        }
    }

    & cargo build --release
    $buildExitCode = $LASTEXITCODE
} finally {
    $env:RUSTFLAGS = $previousRustFlags
    Set-Location $previousDirectory
}

if ($buildExitCode -ne 0) {
    exit $buildExitCode
}

& "$PSScriptRoot\target\release\mouse-plus.exe" @Arguments
exit $LASTEXITCODE

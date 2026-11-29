# Mouse+

![Mouse+ mascot logo](assets/mouse-plus-logo.png)

**Find what's broken. Change nothing.**

Mouse+ is a read-only Rust command-line scanner for filesystem diagnostics and
possible stale Windows uninstall records.

## Install and run

```powershell
.\mouse-plus.cmd version
.\mouse-plus.cmd scan "C:\Users\YourName\Documents"
```

On Windows, `mouse-plus.cmd` builds the app if needed and runs it from any
working directory. It requires Rust and a Windows linker. The recommended
general-purpose setup is Rust MSVC plus Visual Studio Build Tools with the
**Desktop development with C++** workload. Rust GNU users need MSYS2 MinGW-w64.
The launcher uses Rust's bundled LLD with the MSYS2 import libraries when it
detects the standard `C:\msys64\mingw64` installation.

If Rust is not installed, install it from [rustup.rs](https://rustup.rs/) and
install the appropriate linker for your Rust toolchain.

To check the local setup:

```powershell
.\setup.ps1
```

The launcher does not change your global Rust default toolchain.

## Commands

```powershell
mouse-plus scan .
mouse-plus scan "C:\Users"
mouse-plus scan . --no-registry
mouse-plus scan . --max-depth 3
mouse-plus scan . --json report.json
mouse-plus scan . --csv report.csv
mouse-plus scan . --quiet
mouse-plus version
```

On Windows, registry checks inspect `HKCU` and `HKLM` uninstall keys. A missing
installation directory is a **possible orphaned record**, not proof that cleanup
is safe.

## Reports

JSON and CSV exports contain structured findings. The terminal summary reports
files, folders, symlinks, inaccessible items, broken symlinks, missing install
locations, and elapsed time.

## Safety

Mouse+ only opens files for a one-byte read probe and inspects registry keys.
It never deletes files or writes registry values. Symlinks are never followed.
The disk scan cannot validate format-specific file corruption.

## Project layout

- `src/cli.rs` handles command-line parsing and scan orchestration.
- `src/scanner/` streams filesystem entries without following symlinks.
- `src/registry/` contains the platform-specific Windows uninstall-key scan.
- `src/models.rs` defines stable finding and report structures.
- `src/report/` renders terminal, JSON, and CSV output.
- `assets/mouse-plus-logo.png` is the project mascot and documentation logo.

## Development

```powershell
cargo fmt --check
cargo check
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

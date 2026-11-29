# Mouse+ — Find what's broken. Change nothing.

![Mouse+ mascot logo](assets/mouse-plus-logo.png)

**Mouse+ is a read-only Rust command-line scanner for filesystem diagnostics and
possible stale Windows uninstall records.** It never deletes files or writes to the
registry.

## Quick start (under 30 seconds)

```powershell
# Check your setup
.\setup.ps1

# Scan a folder
.\mouse-plus.cmd scan "C:\Users\YourName\Documents"

# Open the classic Windows GUI (after building)
.\target\release\mouse-plus-gui.exe

# Or, if already built
.\target\release\mouse-plus.exe scan .
```

`mouse-plus.cmd` builds the app if needed and runs it from any working directory.
Requires Rust and a Windows linker (see [Development](#development)).

## What it does

- Walks a directory tree **without following symlinks**
- Probes every file with a one-byte read to surface I/O errors
- Flags broken symlinks
- (Windows) Inspects `HKCU`/`HKLM` uninstall keys for install locations that no
  longer exist — reported as **possible** orphaned records, never as proof
- Exports structured JSON / CSV reports

## Install / download

Pre-built binaries are provided in the [Releases](../../releases) section. Most
users should download the `.zip` rather than building from source.

From source:

```powershell
cargo build --release
.\target\release\mouse-plus.exe --help
cargo build --release --bin mouse-plus-gui
.\target\release\mouse-plus-gui.exe
```

The GUI is a separate, native Windows executable with a folder path field,
registry-scan checkbox, Scan button, and results pane. It does not open a
console window.

## Commands

```powershell
mouse-plus scan .                       # scan current directory
mouse-plus scan "C:\Users"              # scan a path
mouse-plus scan . --no-registry         # skip registry checks
mouse-plus scan . --max-depth 3        # limit depth
mouse-plus scan . --json report.json   # write JSON report
mouse-plus scan . --csv report.csv     # write CSV report
mouse-plus scan . --quiet              # suppress terminal output
mouse-plus scan . --debug              # write a debug log you can share
mouse-plus version                     # print version
mouse-plus config                      # show config / data paths
mouse-plus clean                       # remove log files
mouse-plus uninstall                   # remove user data (config, logs)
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

## Configuration

Settings can be persisted to a JSON config file:

```powershell
mouse-plus scan . --max-depth 3 --debug --save-config
mouse-plus config
```

Default config location: `%APPDATA%\mouse-plus\config.json` (Windows) or
`~/.local/share/mouse-plus/config.json`. Override with `--config <FILE>`.

## Debug logging & crash reports

- `--debug` (or `--log <FILE>`) writes a debug log you can attach to a bug report.
- If the program panics, a crash log is written to the data directory
  (`mouse-plus-crash.log`).
- `mouse-plus clean` removes generated log files.

## Project layout

- `src/cli.rs` handles command-line parsing and scan orchestration.
- `src/scanner/` streams filesystem entries without following symlinks.
- `src/registry/` contains the platform-specific Windows uninstall-key scan.
- `src/models.rs` defines stable finding and report structures.
- `src/report/` renders terminal, JSON, and CSV output.
- `src/config.rs` handles persisted configuration and data paths.
- `assets/mouse-plus-logo.png` is the project mascot and documentation logo.

## Development

```powershell
cargo fmt --check
cargo check
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

The launcher does not change your global Rust default toolchain. On Windows,
Rust MSVC plus Visual Studio Build Tools with the **Desktop development with C++**
workload is recommended; GNU users need MSYS2 MinGW-w64.

## License

MIT — see [LICENSE](LICENSE).

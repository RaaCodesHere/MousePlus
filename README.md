# Mouse+

![Mouse+ mascot](assets/mouse-plus-logo.png)

Mouse+ is a Windows disk scanner for finding large files, duplicates,
temporary files, and broken paths, with an optional uninstall registry scan.
Scans are read-only; cleanup is a separate, previewed step requiring
confirmation (`--yes` in the CLI).

## Screenshots

Application screenshots will be added in a future update.

## Install and run

Download the latest [Windows release](https://github.com/RaaCodesHere/MousePlus/releases/latest),
extract the ZIP, and open `mouse-plus-gui.exe`.

To build and install from source with one command:

```sh
cargo install --git https://github.com/RaaCodesHere/MousePlus.git --bin mouse-plus --bin mouse-plus-gui
```

## Windows SmartScreen

The release binaries are unsigned, so Windows SmartScreen may show a warning.
SHA256 checksums for release archives are published alongside each release.
You can also build the binaries from source using the instructions below.

## Features

- **Scan:** inspect a selected folder tree without following symbolic links.
- **Large files:** find files above the configured size threshold.
- **Duplicates:** group files with matching content hashes.
- **Junk and temp:** identify common temporary-file extensions and temp folders.
- **Registry:** read uninstall entries and report missing install locations.
- **Reports:** export scan findings as JSON, CSV, or HTML.
- **Safe by default:** findings are only selected for review; a separate
  confirmation is required before any cleanup action.
- **CLI:** run scans and export reports from scripts or a terminal.

## Quick examples

```sh
mouse-plus --help
mouse-plus scan "C:\Users\You\Downloads" --json report.json
mouse-plus report --input report.json --format html --output report.html
mouse-plus registry
mouse-plus clean
mouse-plus clean --path "C:\Users\You\Downloads" "old-file.tmp"
```

Cleanup commands show a preview by default; `--dry-run` is not an option. Pass
`--yes` to confirm removal. For selected files, `clean` takes `--path <PATH>`
and explicit file arguments.

The GUI has categorized views for Large Files, Duplicates, Junk and Temp, and
Registry findings, with JSON, CSV, and HTML report export. Scans run in the
background and can be cancelled. Use **Clean selected** only after reviewing
the file list and confirming the preview.

## Build from source

Install the stable Rust toolchain, then:

```sh
cargo build --release
cargo test
```

The CLI and GUI executables are written to `target/release/`. On Windows, the
MSVC toolchain with Visual Studio C++ Build Tools is recommended.

## Configuration

Mouse+ reads `config.toml` from the operating system's user config directory
(`%APPDATA%\MousePlus\config.toml` on Windows). The file is optional; defaults
are used when it is absent.

```toml
large_file_threshold_mb = 500
include_registry = true
```

Supported settings:

| Key | Default | Description |
| --- | --- | --- |
| `max_depth` | `none` | Optional maximum directory depth. |
| `no_registry` | `false` | Disable uninstall registry checks. |
| `quiet` | `false` | Suppress CLI scan summaries. |
| `debug` | `false` | Write a diagnostic log after a scan. |
| `large_file_threshold_mb` | `500` | Minimum size shown in Large Files. |
| `include_registry` | `true` | Include read-only uninstall registry checks. |

Registry checks run only when both `no_registry = false` and
`include_registry = true`. Setting `no_registry = true` or
`include_registry = false` disables the checks.

## Safety and cleanup

Scans are read-only; cleanup is a separate, previewed step requiring confirmation
(`--yes` in the CLI). Cleanup is limited to selected files inside the scan root.
Mouse+ refuses cleanup of Windows/system directories, the scan root itself, and
paths outside the scan root. Cleanup attempts are recorded in the application
log. Registry entries are never changed.

The scanner reports I/O errors instead of silently treating inaccessible paths
as clean. A scan cannot validate application-specific file integrity.

## FAQ

**Does Mouse+ repair or modify the registry?** 
No. Registry scanning only reads uninstall entries.

**Why are some files inaccessible?** 
Another process, permissions, or the filesystem may prevent reading them. Review the error details.

**Can I cancel a scan?** 
Yes. Use the GUI's Cancel button or Ctrl+C in the CLI.

**Does the GUI require Rust?** 
No, use the prebuilt Windows release. Rust is only needed to build from source.

## Credits and license

Mouse+ is distributed under the MIT license. See [LICENSE](LICENSE).
Contributions and bug reports are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).

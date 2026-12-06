# Changelog

All notable changes to Mouse+ are documented here.

## [0.1.1] - 2026-12-06

### Added

- Shared scan orchestration in `src/scan.rs` so the CLI and GUI use the same
  configured options.
- Focused scanner and cleanup regression tests.
- Separate GUI modules for controls, worker coordination, results, dialogs, and cleanup.

### Changed

- Cleanup skips selected files that disappeared before processing and continues
  with the remaining batch; regression tests cover root-boundary and link safety.
- Existing guards against Windows system paths and ProgramData remain in place.
- The ineffective `--dry-run` flags were removed; cleanup previews by default
  and `--yes` confirms removal.

### Fixed

- Scanner errors are surfaced by the compatibility API rather than discarded.
- GUI and CLI scan settings now share config-derived large-file thresholds.
- Reused the shared config loader in the GUI and resolved Rust formatting and
  Clippy issues.

## [0.1.0] - 2026-11-30

### Added

- Read-only filesystem and Windows uninstall-registry scanning.
- Classic Windows GUI and command-line interface.
- JSON, CSV, and HTML reports; the GUI includes a Registry tab.
- Initial Windows release packaging workflow.
- Long-path scanning and junction-loop handling.

### Changed

- Cleanup preview is the default; `--yes` confirms removal. No `--dry-run`
  option is provided.

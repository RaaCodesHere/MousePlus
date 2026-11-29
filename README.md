# Mouse+

Mouse+ is a read-only Rust command line scanner for reporting filesystem access
problems and possible stale Windows uninstall records. It does not repair or
delete anything.

## Run

```powershell
cargo run -- "C:\Users\YourName\Documents"
```

If no path is provided, Mouse+ scans the current directory. On Windows, it also
checks the current-user and machine uninstall registry keys for entries whose
non-empty `InstallLocation` no longer exists. These are possible orphaned
records, not definitive proof that an application is uninstalled. Paths using
environment-variable placeholders are skipped to avoid misleading results.

Use `--no-registry` to skip that check:

```powershell
cargo run -- "C:\Users\YourName\Documents" --no-registry
```

The disk scan reports broken symbolic links and files/directories it cannot
inspect. It does not determine whether arbitrary file contents are corrupt;
that requires format-specific validation.

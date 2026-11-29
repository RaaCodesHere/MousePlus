# Contributing

Thanks for your interest in Mouse+.

## Ground rules

- Mouse+ is **read-only by design**. It must never delete files or write registry
  values. Changes that add writes require strong justification.
- Symlinks are never followed. Keep it that way.
- Keep commits small and meaningful.

## Development setup

```powershell
rustup toolchain install stable
.\setup.ps1
cargo build
cargo test
```

## Before submitting

```powershell
cargo fmt --check
cargo check
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

## Reporting bugs

Please include the debug log (`--debug`) or crash log (`mouse-plus-crash.log`)
when filing an issue.

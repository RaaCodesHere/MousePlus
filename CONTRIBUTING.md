# Contributing

Thanks for helping improve Mouse+.

## Ground rules

- Keep disk scanning read-only.
- Never follow symlinks when traversing scan roots.
- Destructive actions must be previewed, scoped to the selected root, and
  explicitly confirmed.
- Keep changes focused and add tests for behavior changes.

## Development

Install stable Rust, then use:

```sh
cargo build
cargo test
cargo fmt --all
cargo clippy --all-targets -- -D warnings
```

## Pull requests

Describe the user-visible change, safety impact, and validation performed.
Include a focused test when changing scanner, model, or report behavior.

## Bug reports

Include Mouse+ and Windows versions, reproduction steps, and relevant error text.
Remove private paths or other sensitive details from logs before sharing them.

# Development and release

Run these checks from the root of [r1cebank/elf-mn1-sdk](https://github.com/r1cebank/elf-mn1-sdk). The SDK builds and tests independently of the Mac toolkit and display.

## Local checks

```sh
cargo fmt --all --check
cargo test --locked --no-default-features
cargo test --locked --all-features
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo doc --locked --all-features --no-deps
cargo run --locked --example decode
cargo package --locked --list
cargo package --locked --all-features
cargo publish --locked --dry-run --all-features
```

For physical testing use the commands in README.md. Keep unit tests hardware-free. Use synthetic fixtures. When reporting a device issue include the OS, firmware version, operation, timeout or error, and whether tracking was active. Omit serial numbers, paths identifying the user, calibration pages and eye data.

Document which firmware responded to a new command. Separate evidence from host software and physical tests. Add tests for wrong payload lengths, failure responses and session cleanup where applicable.

## Release checklist

1. Confirm the package name and version on crates.io.
2. Update CHANGELOG.md, review the MIT copyright and review the file list from Cargo. Keep the lockfile in the repository for reproducible tests.
3. Run the checks above from a clean checkout. Confirm CI passes on macOS, Linux and Windows.
4. For an authorized release, authenticate with crates.io, run `cargo publish --locked` from this directory, then tag the published version. Never put tokens in this project. The CI workflow only builds and tests.

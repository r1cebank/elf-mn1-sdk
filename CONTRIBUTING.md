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

## Continuous integration

Branch pushes and pull requests run `.github/workflows/ci.yml`. The same workflow runs before publication. It checks Rust 1.88 and runs formatting, both feature configurations, the offline examples, Clippy, rustdoc and packaging on Linux, macOS and Windows. Hardware is optional. The release job has no dependency on attached hardware.

## Publishing to crates.io

Use [Publish to crates.io](https://github.com/r1cebank/elf-mn1-sdk/actions/workflows/publish.yml) → **Run workflow** on main for a rehearsal. Manual dispatch never uploads. Only creating a matching version tag in this repository enables the publish job. The repository's `crates-io` environment permits tags matching `v*`. Keep credentials scoped to this environment.

### First publication

1. Sign into crates.io and verify your email. Create a short-lived [API token](https://crates.io/settings/tokens) with permission to publish a new crate. Add it as the **environment secret** `CARGO_REGISTRY_TOKEN` in [Settings → Environments → crates-io](https://github.com/r1cebank/elf-mn1-sdk/settings/environments). Never put a token in Git, workflow inputs or issue comments.
2. Follow the tag procedure below. After a successful upload, remove the GitHub secret and revoke the temporary token on crates.io.
3. Configure [Trusted Publishing](https://crates.io/docs/trusted-publishing) in the crate settings for GitHub owner `r1cebank`, repository `elf-mn1-sdk`, workflow filename `publish.yml`, environment `crates-io`. Subsequent releases use a short-lived OpenID Connect token from the [official action](https://github.com/rust-lang/crates-io-auth-action) when the bootstrap secret is absent.

### Release a version

1. Update the manifest version, lockfile and changelog on main. Review `cargo package --locked --list` and confirm that the version has not been published.
2. Run the rehearsal on main and inspect its results.
3. From a clean checkout at the intended main commit, create and push an annotated tag. Replace the example version as appropriate. **Pushing this tag requests a real publication.**

```sh
git tag -a v0.1.0 -m "Release 0.1.0"
git push origin v0.1.0
```

The workflow checks the package name, exact version and main ancestry, rehearses the upload without secrets and runs the full test matrix. Only the final deployment job may request an identity token. If authentication fails, correct the environment or trusted publisher and rerun the failed job on the original tag. Do not move a published tag. Confirm the version on crates.io before retrying any interrupted upload.

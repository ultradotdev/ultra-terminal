# Contributing to Ultra Terminal

This is a private prerelease. Coordinate changes with the maintainers.
Report vulnerabilities privately using [SECURITY.md](SECURITY.md).

## Local setup

Use an Apple Silicon Mac with macOS 13 or later, Xcode Command Line Tools,
current stable Rust, Git, Python 3 and ripgrep. The source build needs no private
assets. See [Branding](BRANDING.md) for fork and distribution guidance. From the repository root, run

```bash
ULTRA_TERMINAL_CONFIG_HOME="$(mktemp -d)" cargo run --locked
```

The temporary directory isolates app preferences and workspaces. Your shell,
Git and agent tools still run with your normal account permissions.

## Before submitting

Keep each change focused and include a regression test where practical.
Use synthetic paths, projects and transcripts in examples. Exclude local
configuration, logs, credentials and signing material. For visual changes,
describe the interaction and include a redacted before and after comparison.

```bash
cargo test --locked --workspace -- --test-threads=1
scripts/check_iced_ui_contracts.sh
python3 scripts/check_cargo_warnings.py
scripts/check_release_package.sh --source-only
```

See the [development guide](docs/development.md) for UI conventions and
performance checks. Describe the checks you ran and any you skipped. Only
contribute material you have the right to provide under the [workspace
license](LICENSE). Preserve upstream notices when modifying vendored code.

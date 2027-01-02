# Releasing Ultra Terminal

## Release protections

Merge changes into `main` through a pull request after resolving review
threads and passing **Release source checks**. This job checks the locked
dependency graph and product metadata without credentials for the private
theme submodule. **Terminal core (macOS)** runs the native core and third-party theme tests and
Clippy. **RustSec advisories (Apple Silicon)** checks the locked target graph
on PRs, main, version tags, manual dispatch and weekly. Investigate any red
check before release. Verify the dependency version, enabled features and
affected code paths. Prefer patched versions and document any exceptions.

Run the full workspace tests on a trusted Mac with access to the pinned
themes. Keep theme access, Developer ID keys and notarization credentials
out of pull request jobs. Record the commit, submodule pin, test results
and final DMG checksum together. Repeat validation after dependency changes.

Only a repository administrator may create version tags. Verify the exact
merged commit and version before creating a tag such as `v0.6.0`. Version
tags are protected against edits and deletion. Prepare the GitHub release as
a draft and check all signed, notarized assets and checksums before publishing.
Published releases are immutable. Ship corrections under a new version.

## Local 0.6.0 review

Review builds stay local. Build prerequisites include

- Apple Silicon Mac running macOS 13 or newer
- Current Rust toolchain with `aarch64-apple-darwin`
- Xcode command-line tools
- Clean reviewed checkout with the pinned theme submodule initialized

Use the private checkout for official packages. A regular checkout can build
the unbranded app with `scripts/build_macos_app.sh --review`.

Run the source gates

```bash
git submodule status vendor/ultra-design-tokens
cargo test --locked --features ultra-themes --workspace -- --test-threads=1
cargo test --locked --features ultra-themes --bin ultra-terminal-iced -- --ignored --test-threads=1
cargo run --locked --features ultra-themes --quiet --bin ui-contracts
cargo deny --target aarch64-apple-darwin --locked check advisories
scripts/check_terminal_performance.sh
scripts/check_cargo_warnings.py
scripts/check_release_package.sh --source-only
```

With the signed package available, run the idle resource check against its executable.

```bash
python3 scripts/check_idle_resources.py --binary "dist/Ultra Terminal.app/Contents/MacOS/Ultra Terminal"
```

Set up the disk image tools once on the build Mac. Use a Python 3.12 virtual
environment so the installer dependencies stay out of the system Python.

```bash
python3.12 -m venv dist/dmg-tools
dist/dmg-tools/bin/python -m pip install dmgbuild==1.6.7 ds-store==1.3.4 mac-alias==2.2.4
```

Set `DMG_PYTHON` to use an existing environment with these packages.
App-only and review builds skip this dependency. The full build renders the
installer artwork at standard and Retina resolutions and writes the icon
positions directly into the disk image without automating Finder.

Build and verify the application and disk image

```bash
scripts/build_macos_app.sh --official
scripts/check_release_package.sh
scripts/run_signed_app_liveness_smoke.sh
```

The outputs are:

```text
dist/Ultra Terminal.app
dist/Ultra Terminal-0.6.0-arm64.dmg
dist/release-package-report.json
```

The default signer is `Developer ID Application: Zorz LLC (WN53UUCY94)`.
The signing Mac needs the corresponding private key in its keychain and
access to Apple's timestamp service. The packager checks the signed app's
identifier, certificate, team and timestamp before replacing the previous
build. Signing failures stop the build without an ad hoc fallback.

For a review app in `dist/review`, run:

```bash
scripts/build_macos_app.sh --official --review
```

For local testing without the team key, explicitly use
`CODESIGN_IDENTITY=- scripts/build_macos_app.sh --official --review`. Automated fixtures
can also opt into this ad hoc mode. The DMG remains a local container until
the public distribution procedure.

The report must state the exact app identity, arm64 architecture, signing type,
entitlements, `notarized: false`, and `stapled: false`. Mount inspection must
find `Ultra Terminal.app` and an `Applications` symlink. The package check
compares the mounted executable with the signed build, verifies the image
checksum and checks Finder layout metadata. Open the DMG in Finder before
shipping to check both labels and the arrow, then eject it.

The liveness smoke defaults to 60 seconds, uses a unique copied bundle and
isolated migrated fixture state, and writes a sanitized report under
`artifacts/ui-delivery/reports`. It validates sustained process health without
requiring macOS Accessibility access.

The local packager rejects `NOTARIZE=1`.

## Before opening the source

Keep the existing repository private. Tracked review logs, screenshots and
historical commits can contain local data. Ignore rules do not remove them.

1. Confirm rights to license the active workspace under Apache 2.0, including
   earlier contributions. Review the original MIT notice, icons, fonts,
   vendored modifications and [third-party notices](THIRD_PARTY_NOTICES.md).
2. Keep the private theme exports out of public source archives. The
   [Ultra Theme License](docs/Ultra-Theme-License.md) permits embedding the
   listed exports in official binaries. Keep official artwork and identifiers
   out of fork branding as described in [Branding](BRANDING.md).
3. Run `python3 scripts/prepare_source_review.py` locally. Review every exported
   file, including edits to tracked files, and the dependency inventory.
   Scan for secrets, personal data and internal references. Check licenses and
   required notices against the exact release build. Metadata alone is insufficient.
4. Prepare a new private repository from approved files only. Start a new
   history from the reviewed `source/` directory alone. Never import old refs,
   the theme gitlink, private assets or workflow logs. Test a fresh clone with the commands in [CONTRIBUTING.md](CONTRIBUTING.md).
5. Confirm repository and Help links, enable private vulnerability reports,
   update the contact instructions and confirm publication approval separately.

## Public binary distribution

Use a fresh checkout of the reviewed merge commit with its pinned submodule.
Complete the [local rehearsal](docs/release-rehearsal.md) first. Set
`DMG_PYTHON` to the absolute path of the prepared DMG environment's Python.
The following command submits the signed app and disk image to Apple.
It leaves the installer, JSON receipts, package report and SHA256SUMS in
`dist/`. It does not tag, upload to GitHub or publish.

```sh
RELEASE_COMMIT="<reviewed full SHA>" NOTARY_PROFILE="ultra-terminal-release" scripts/release_macos.sh
scripts/check_release_package.sh --production
```

Check the theme revision against the [Ultra Theme License](docs/Ultra-Theme-License.md)
and include the license and theme notices before signing. Keep the installer
local until release approval.

### Isolated macOS smoke

Use a stopped, trusted Tart macOS base with Guest Agent and a logged-in
desktop. Run the following against the final notarized image.

```sh
scripts/smoke_tart_macos.sh tahoe-base "dist/Ultra Terminal-0.6.0-arm64.dmg"
```

The test clones the base, uses Tart's default NAT, disables clipboard and
audio, and shares only the installer and a transfer checksum read-only.
It checks Gatekeeper, launches a disposable project and checks restoration
after relaunch. It removes its own clone on exit. It needs no host or guest
Accessibility access.

Interactive Accessibility coverage remains separate. The old
`test_macos_ui.swift` driver expects egui labels such as “Files tool panel”.
Check the current Iced accessibility tree with Accessibility Inspector inside
a disposable guest before updating the assertions. Grant permission only to
the guest test process if needed. Verify named controls, focus, tab creation
and closing, and Inspector navigation before claiming an Accessibility pass.

### Homebrew cask

The production script writes `dist/Casks/ultra-terminal.rb` locally after
validating the final DMG. To regenerate it from an archived release, keep the
DMG beside its release-package-report.json and run

```sh
python3 scripts/homebrew_cask.py "dist/Ultra Terminal-0.6.0-arm64.dmg"
```

Keep the cask local until the approved release is publicly downloadable.
Upload the unchanged DMG as `Ultra-Terminal-0.6.0-arm64.dmg` under `v0.6.0`,
substituting the actual version in both names. The cask expects
`ultradotdev/ultra-terminal`. If the public repository changes, update the generator
and the tap's trusted URL together. Verify the public asset without credentials
and compare its SHA-256 with the generated cask before opening a tap PR.

The first addition to `ultradotdev/homebrew-tap` requires owner review.
Subsequent PRs should change only the version and checksum in
`Casks/ultra-terminal.rb`. The tap verifies the release download.
On a clean Apple Silicon Mac, test the published package with

```sh
brew install --cask ultradotdev/tap/ultra-terminal
```

### Distribution checklist

Use this checklist before distributing binaries. The release operator

1. Audits and minimizes the current hardened-runtime entitlements.
2. Selects an explicit Developer ID Application identity.
3. Builds from the reviewed commit with a clean locked dependency graph.
4. Verifies the arm64 app before submission.
5. Submits the application through `notarytool` using credentials supplied
   outside the repository.
6. Staples and validates the application.
7. Builds the final DMG from that exact application.
8. Notarizes, staples, mounts, and validates the DMG.
9. Tests clean installation, first launch, state migration, and removal on a
   clean macOS account.
10. Runs the bounded real-app smoke for shells, local Git, panes, editors, and
    each available Agent provider.
11. Produces final checksums, dependency licenses, release notes, tag, and
    GitHub Release only after approval.

The release process must never infer credentials or choose the first certificate in a
keychain. Signing identity, team, and notarization profile are explicit inputs.

## Sparkle updates

Only the official release pipeline enables Sparkle by default. Install the latest DMG manually once when upgrading from 0.5.1 or earlier. Preserve the bundle identifier, Developer ID team, and Sparkle signing key across releases. Keep the feed URL stable. Each update needs a strictly increasing numeric CFBundleVersion. Never rebuild or re-sign an installer after generating its feed.

### Private rehearsal

On the signing Mac, run `scripts/smoke_sparkle_tart.sh tahoe-base`. The script compiles an official review app, creates a disposable key and launches a temporary clone of the logged-in macOS base VM. The guest needs Ruby with WEBrick and the Tart guest agent. No host Accessibility permission or public endpoint is needed. The guest checks the menu, rejects a changed feed and a changed DMG, verifies shell continuity, quits, validates the installed build and restores the project.

The default ad hoc rehearsal works on the macOS 26.5 guest. For stricter library validation, set `SPARKLE_TEST_IDENTITY="Developer ID Application: Zorz LLC (WN53UUCY94)"` for the rehearsal. All nested code must use the same team. Never distribute rehearsal builds or test keys.

### Distribution

The production Ed25519 signing key lives in the signing Mac's Keychain under the Sparkle account `dev.ultra.terminal`. Keep an encrypted backup outside the repository. The release script compares the public key against `scripts/sparkle/production.pub` before building. If the key is missing, restore the original. A replacement key needs a planned rotation.

The official app checks [the stable GitHub Releases feed](https://github.com/ultradotdev/ultra-terminal/releases/latest/download/appcast.xml). Each signed feed points at an immutable, version-specific DMG. The release script stages `appcast.xml`, the installer and `SHA256SUMS` in `dist/github/`. It never uploads them.

1. Run the private Tart update rehearsal and the notarized DMG smoke test.
2. Attach all three files to the draft for the matching version tag. Download the draft assets and verify them against the local checksums. Never edit the XML after signing.
3. Only after approval, publish as the latest stable release. Keep the filename `appcast.xml` on every stable release. Prereleases and drafts do not advance the latest link.
4. Once public, follow the latest link without credentials, compare the bytes with the signed XML, and verify the versioned installer checksum. A private repository requires authentication and cannot serve anonymous Sparkle clients. Never embed credentials in the app or feed.

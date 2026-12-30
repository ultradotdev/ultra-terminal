# P2 proposal for Ultra Terminal

Keep the merge checks small. Rehearse a distribution build once per candidate on
a trusted Apple Silicon Mac. Only the final approved build goes to Apple. This
plan adds no scheduled job, hosted runner, release upload or signing secret.

## 1. Put a ceiling on repeat work

A release rehearsal measured the following job durations.

| Check | Runner | Elapsed | Proposed timeout |
| --- | --- | ---: | ---: |
| Release source checks | Linux | 31 s | 5 min |
| RustSec advisories | Linux | 48 s | 5 min |
| Terminal core | macOS | 25 s | 5 min |

These are observed job times. Use GitHub's billing report for actual usage.
Ten similar PR updates would consume about 4 min 10 s of Mac execution and
13 min 10 s of Linux execution before billing adjustments and retries.

- Keep all three required checks on PRs to main. Preserve their names and
  avoid path filters that can leave a required check pending.
- Cancel superseded runs only for the same PR. Never cancel a release in progress.
- Keep Monday's advisory scan Linux-only. Run the full hosted set on version
  tags and manual dispatch. For merges already tested against current main,
  propose dropping the duplicate main push run after confirming there are no
  direct pushes or other workflows relying on it.
- Add format verification to the existing Linux job and strict core Clippy to
  the current Mac job once the toolchain is pinned. No extra runner is needed.
- Review the first ten PR runs. Investigate repeated retries or a median Mac
  time over two minutes before adding a cache or expanding CI.

## 2. Rehearse locally

Implement one local command around the [existing release checks](../RELEASING.md).
Budget 15 minutes on a warm build. Stop on the first failure and keep the
failing log locally. Never upload shell output, account state or fixture images.

1. Record the exact commit, clean checkout, pinned theme revision and toolchain.
   Run formatting, core Clippy, all workspace tests, the two large Git tests,
   UI contracts, warning baseline, dependency audit and a redacted secret scan.
2. Build and sign once. Verify the DMG checksum, mounted executable, entitlements
   and Applications link. Copy into a temporary Applications directory.
3. Use isolated homes for first launch, upgrade from the previous known-good
   DMG, and rollback with a backup of the old state. Verify a sample project
   and file survive. Stop the rehearsal if the baseline is missing.
4. Run the 60-second startup test. Spend five minutes checking the tour, shell
   splits, external file edits, Git diff, WebKit preview and quit. Use synthetic
   projects. Run the large-tree idle checks only after watcher, renderer or
   performance changes, or before a first public release.
5. Save one local report with commit, versions, pass/fail results and checksums.
   Rebuild and repeat affected checks if the candidate changes. Keep the last
   working DMG and a state backup until the upgrade is accepted.

## 3. Ship only with explicit approval

Verify theme distribution rights, the final merged commit and a clean-account
install. Notarize and staple the approved signed app and DMG, validate the
tickets, then compute final checksums and prepare a draft release. Test that
exact download on a separate Mac or clean account before publishing. If a
published release fails, withdraw the recommendation, offer the previous
verified installer and ship a new patch version. Never move a protected tag.

Defer architecture matrices, hosted GUI tests, nightly soaks, Homebrew
automation and automatic publishing until usage justifies their cost.

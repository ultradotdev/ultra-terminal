#!/usr/bin/env python3
"""Export active working files for private review without copying Git history."""
import csv
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]

FILES = set("""
.github/workflows/release-checks.yml
.gitignore BRANDING.md assets/UltraTerminal.entitlements deny.toml Cargo.toml Cargo.lock LICENSE NOTICE README.md
CHANGELOG.md SECURITY.md CONTRIBUTING.md RELEASING.md THIRD_PARTY_NOTICES.md
scripts/homebrew_cask.py src/git_shared.rs artifacts/ui-delivery/reports/gate-c-cargo-warning-baseline.json
""".split())


def run(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True)


def selected():
    paths = set(FILES)
    for name in run("git", "ls-files", "-z", "crates", "vendor/vt100",
                    "scripts", "docs").split("\0"):
        if name and (ROOT / name).exists():
            paths.add(name)
    paths.discard("scripts/make_ultra_terminal_icon.swift")
    return sorted(paths)


def main():
    metadata = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1",
                              "--filter-platform", "aarch64-apple-darwin"))
    (ROOT / "dist").mkdir(exist_ok=True)
    review = Path(tempfile.mkdtemp(dir=ROOT / "dist", prefix="source-review-"))
    for name in selected():
        src = ROOT / name
        if (src.resolve() != src or not src.is_file() or ".git" in src.parts
                or src.suffix in {".log", ".p8", ".pem", ".key", ".p12"}):
            raise SystemExit(f"Unexpected review file {name}")
        dest = review / "source" / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, dest)
        dest.chmod(0o755 if src.stat().st_mode & 0o111 else 0o644)
    with (review / "dependencies.tsv").open("w", newline="") as output:
        writer = csv.writer(output, delimiter="\t", lineterminator="\n")
        writer.writerow(["package", "version", "license", "source"])
        for pkg in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
            # Cargo also treats the vendored editor as a workspace member.
            if pkg["name"] not in {"ultra-terminal-core", "ultra-terminal-iced", "ultra-terminal-theme"}:
                writer.writerow([pkg["name"], pkg["version"], pkg["license"] or "REVIEW",
                                 pkg["source"] or "local"])
    (review / "REVIEW.md").write_text(
        "# Private source review only\n\nSee source/RELEASING.md before publication.\n"
        "The dependency inventory includes development dependencies.\n"
        "Start with source/ alone. Keep all history, private tokens and branding assets out.\n"
    )
    print(review)


if __name__ == "__main__":
    main()

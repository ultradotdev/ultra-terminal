#!/usr/bin/env python3
"""Reject unclassified or changed Ultra Terminal compiler warnings."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "crates/ultra-terminal-iced/Cargo.toml"
DEFAULT_BASELINE = (
    ROOT / "artifacts/ui-delivery/reports/gate-c-cargo-warning-baseline.json"
)

CATEGORIES = (
    (
        "agent-provider-reserve",
        "Provider lifecycle and future provider-native action interfaces retained for post-release work.",
        ("crates/ultra-terminal-iced/src/agents/",),
    ),
    (
        "controller-route-reserve",
        "Typed controller routes retained to keep command and effect ownership centralized.",
        (
            "crates/ultra-terminal-iced/src/app/effects.rs",
            "crates/ultra-terminal-iced/src/app/messages.rs",
        ),
    ),
    (
        "git-domain-reserve",
        "Local Git domain variants retained for complete repository and recovery modeling.",
        ("crates/ultra-terminal-iced/src/git.rs",),
    ),
    (
        "legacy-shared-git-reserve",
        "Shared parser retained by the legacy status surface while the Iced target imports the module.",
        ("src/git_shared.rs",),
    ),
    (
        "theme-api-reserve",
        "Theme projection entry points retained for the shared command and preferences surfaces.",
        ("crates/ultra-terminal-iced/src/palette.rs",),
    ),
    (
        "shared-ui-reserve",
        "Shared primitives and layout states retained for the Layer 11 leaf-control audit.",
        ("crates/ultra-terminal-iced/src/ui/",),
    ),
    (
        "workspace-domain-reserve",
        "Typed workspace operations retained for persistence migration and exact-scope controllers.",
        ("crates/ultra-terminal-iced/src/workspace.rs",),
    ),
)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("--write-baseline", action="store_true")
    parser.add_argument("--baseline", type=Path, default=DEFAULT_BASELINE)
    return parser.parse_args()


def normalize_path(raw_path: str) -> str:
    path = Path(raw_path)
    if raw_path.startswith(("src/", "vendor/")):
        path = MANIFEST.parent / path
    elif not path.is_absolute():
        path = ROOT / path
    path = path.resolve()
    try:
        return path.relative_to(ROOT).as_posix()
    except ValueError:
        return path.as_posix()


def category_for(path: str) -> str | None:
    for category, _rationale, prefixes in CATEGORIES:
        if any(path.startswith(prefix) for prefix in prefixes):
            return category
    return None


def collect_warnings() -> list[dict[str, str]]:
    command = [
        "cargo",
        "check",
        "--quiet",
        "--manifest-path",
        str(MANIFEST),
        "-p",
        "ultra-terminal-iced",
        "--message-format=json",
    ]
    completed = subprocess.run(
        command,
        cwd=ROOT,
        text=True,
        stdout=subprocess.PIPE,
        stderr=sys.stderr,
        check=False,
    )
    if completed.returncode != 0:
        raise SystemExit(completed.returncode)

    warnings: list[dict[str, str]] = []
    for line in completed.stdout.splitlines():
        try:
            record = json.loads(line)
        except json.JSONDecodeError:
            continue
        if record.get("reason") != "compiler-message":
            continue
        diagnostic = record.get("message", {})
        if diagnostic.get("level") != "warning":
            continue
        spans = diagnostic.get("spans", [])
        primary = next((span for span in spans if span.get("is_primary")), None)
        if primary is None:
            continue
        path = normalize_path(primary["file_name"])
        category = category_for(path)
        warnings.append(
            {
                "category": category or "UNCLASSIFIED",
                "code": (diagnostic.get("code") or {}).get("code", "unknown"),
                "file": path,
                "message": diagnostic.get("message", ""),
                "target": record.get("target", {}).get("name", "unknown"),
            }
        )
    return sorted(
        warnings,
        key=lambda item: (
            item["category"],
            item["file"],
            item["code"],
            item["message"],
            item["target"],
        ),
    )


def baseline_document(warnings: list[dict[str, str]]) -> dict[str, object]:
    return {
        "schema": 1,
        "command": "cargo check --manifest-path crates/ultra-terminal-iced/Cargo.toml -p ultra-terminal-iced",
        "policy": "Every intentional warning is exact, categorized, and reviewed. New, removed, changed, or unclassified warnings fail this gate.",
        "categories": [
            {"id": category, "rationale": rationale}
            for category, rationale, _prefixes in CATEGORIES
        ],
        "warnings": warnings,
    }


def main() -> int:
    args = parse_args()
    warnings = collect_warnings()
    unclassified = [warning for warning in warnings if warning["category"] == "UNCLASSIFIED"]
    if unclassified:
        print(json.dumps({"unclassified": unclassified}, indent=2), file=sys.stderr)
        return 1

    baseline_path = args.baseline.resolve()
    current = baseline_document(warnings)
    if args.write_baseline:
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        baseline_path.write_text(json.dumps(current, indent=2) + "\n", encoding="utf-8")
        print(f"Wrote {len(warnings)} classified warnings to {baseline_path}")
        return 0

    if not baseline_path.exists():
        print(f"Missing warning baseline: {baseline_path}", file=sys.stderr)
        return 1
    expected = json.loads(baseline_path.read_text(encoding="utf-8"))
    if current != expected:
        expected_warnings = expected.get("warnings", [])
        print(
            "Cargo warning baseline changed. Review the compiler output and update the exact classified baseline intentionally.",
            file=sys.stderr,
        )
        print(
            json.dumps(
                {
                    "expected_count": len(expected_warnings),
                    "current_count": len(warnings),
                    "added_or_changed": [warning for warning in warnings if warning not in expected_warnings],
                    "removed_or_changed": [warning for warning in expected_warnings if warning not in warnings],
                },
                indent=2,
            ),
            file=sys.stderr,
        )
        return 1

    print(f"Cargo warning baseline verified: {len(warnings)} classified warnings")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

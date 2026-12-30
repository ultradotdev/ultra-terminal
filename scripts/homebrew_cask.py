#!/usr/bin/env python3
"""Render the official cask locally from a completed release. Never publish it."""

import hashlib
import json
from pathlib import Path
import re
import sys


def render(dmg):
    report = json.loads((dmg.parent / "release-package-report.json").read_text())
    version = report["version"]
    asset = f"Ultra-Terminal-{version}-arm64.dmg"
    if (not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version)
            or dmg.name.replace(" ", "-") != asset
            or report["product"] != "Ultra Terminal"
            or report["bundle_identifier"] != "dev.ultra.terminal"
            or report["architectures"] != ["arm64"]
            or report["minimum_macos"] != "13.0"
            or report["signing"]["type"] != "developer-id"
            or not all(item[key] is True for item in (report, report["dmg"])
                       for key in ("notarized", "stapled"))):
        raise SystemExit("Expected the official signed, notarized and stapled arm64 release")
    digest = hashlib.sha256(dmg.read_bytes()).hexdigest()
    if digest != report["dmg"]["sha256"]:
        raise SystemExit("DMG checksum differs from the final release report")
    return f'''cask "ultra-terminal" do
  version "{version}"
  sha256 "{digest}"

  url "https://github.com/ultradotdev/ultra-terminal/releases/download/v#{{version}}/Ultra-Terminal-#{{version}}-arm64.dmg"
  name "Ultra Terminal"
  desc "Terminal with project workspaces, file editing, Git and agent sessions"
  homepage "https://github.com/ultradotdev/ultra-terminal"

  depends_on arch: :arm64
  depends_on macos: :ventura

  app "Ultra Terminal.app"
end'''


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: homebrew_cask.py PATH_TO_FINAL_DMG")
    print(render(Path(sys.argv[1])))

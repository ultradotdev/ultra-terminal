#!/usr/bin/env python3
"""Read canonical Ultra Terminal product metadata from cargo metadata JSON."""

import json
import sys


if sys.argv[1:] not in ([], ["--source"]):
    raise SystemExit("Usage: read_product_metadata.py [--source]")
metadata = json.load(sys.stdin)
package = next(
    package
    for package in metadata["packages"]
    if package["name"] == "ultra-terminal-iced"
)
product = package["metadata"]["ultra-terminal"]
source_build = sys.argv[1:] == ["--source"]
values = [
    product["source-name" if source_build else "display-name"],
    product["source-identifier" if source_build else "bundle-identifier"],
    package["version"],
    product["minimum-macos-version"],
    product["release-target"],
    product["release-architecture"],
]
if any("\t" in value or "\n" in value for value in values):
    raise SystemExit("product metadata values must not contain tabs or newlines")
print("\t".join(values))

#!/usr/bin/env python3
"""Sign one final installer and its Sparkle feed. Never upload either file."""
import argparse
from pathlib import Path
import re
import subprocess
import urllib.parse
import xml.etree.ElementTree as ET

NS = "http://www.andymatuschak.org/xml-namespaces/sparkle"
ET.register_namespace("sparkle", NS)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("installer", type=Path)
    parser.add_argument("url")
    parser.add_argument("build")
    parser.add_argument("version")
    parser.add_argument("--sdk", required=True, type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--test-key", type=Path)
    args = parser.parse_args()
    if args.installer.suffix != ".dmg" or args.output.suffix != ".xml":
        parser.error("expected a DMG input and an XML output")
    url = urllib.parse.urlsplit(args.url)
    if args.test_key:
        if url.hostname != "127.0.0.1":
            parser.error("test updates may only target loopback")
        key = ["--ed-key-file", str(args.test_key)]
    else:
        if url.scheme != "https" or not url.hostname or url.username is not None or url.query or url.fragment:
            parser.error("use a permanent HTTPS installer URL without credentials")
        key = ["--account", "dev.ultra.terminal"]
    if not re.fullmatch(r"[1-9][0-9]*", args.build):
        parser.error("CFBundleVersion must be a positive integer")
    sign = [args.sdk / "bin/sign_update", *key]
    signature = subprocess.check_output([*sign, "-p", args.installer], text=True).strip()
    subprocess.run([*sign, "--verify", args.installer, signature], check=True)
    rss = ET.Element("rss", version="2.0")
    channel = ET.SubElement(rss, "channel")
    ET.SubElement(channel, "title").text = "Ultra Terminal"
    ET.SubElement(channel, f"{{{NS}}}bundleIdentifier").text = "dev.ultra.terminal"
    item = ET.SubElement(channel, "item")
    ET.SubElement(item, "title").text = f"Ultra Terminal {args.version}"
    for field, value in [("version", args.build), ("shortVersionString", args.version),
                         ("minimumSystemVersion", "13.0")]:
        ET.SubElement(item, f"{{{NS}}}{field}").text = value
    ET.SubElement(item, "enclosure", {
        "url": args.url, "length": str(args.installer.stat().st_size),
        "type": "application/octet-stream", f"{{{NS}}}edSignature": signature,
    })
    ET.indent(rss)
    ET.ElementTree(rss).write(args.output, encoding="utf-8", xml_declaration=True)
    subprocess.run([*sign, args.output], check=True)
    subprocess.run([*sign, "--verify", args.output], check=True)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Patch Pixiewood-generated AndroidManifest.xml for Tsukimi (cleartext LAN servers)."""

from __future__ import annotations

import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ANDROID_NS = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ANDROID_NS)
ET.register_namespace("tools", "http://schemas.android.com/tools")


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print("usage: patch-manifest.py <AndroidManifest.xml>", file=sys.stderr)
        return 2

    manifest_path = Path(argv[1])
    tree = ET.parse(manifest_path)
    root = tree.getroot()

    app = root.find("application")
    if app is None:
        print(f"patch-manifest: <application> element missing in {manifest_path}", file=sys.stderr)
        return 1

    # Allow connecting to local HTTP Jellyfin/Emby LAN servers.
    app.set(f"{{{ANDROID_NS}}}usesCleartextTraffic", "true")

    tree.write(manifest_path, encoding="utf-8", xml_declaration=True)
    print(f"patch-manifest: updated {manifest_path}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

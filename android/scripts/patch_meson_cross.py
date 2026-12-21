#!/usr/bin/env python3
"""Wrap NDK C/C++ compilers in Pixiewood's android.cross with ccache when available."""

from __future__ import annotations

import shutil
import sys
from pathlib import Path


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print("usage: patch_meson_cross.py <path/to/android.cross>", file=sys.stderr)
        return 2

    if not shutil.which("ccache"):
        print("patch_meson_cross: ccache not found, leaving android.cross unchanged")
        return 0

    cross_path = Path(argv[0])
    content = cross_path.read_text(encoding="utf-8")
    if "'ccache'" in content:
        print(f"patch_meson_cross: {cross_path} already uses ccache")
        return 0

    updated = content.replace(
        "c          = toolchain / 'bin' / arch+'-linux-'+platform+'31-clang'",
        "c          = ['ccache', toolchain / 'bin' / arch+'-linux-'+platform+'31-clang']",
    ).replace(
        "cpp        = toolchain / 'bin' / arch+'-linux-'+platform+'31-clang++'",
        "cpp        = ['ccache', toolchain / 'bin' / arch+'-linux-'+platform+'31-clang++']",
    )

    if updated == content:
        print(f"patch_meson_cross: warning: compiler lines not matched in {cross_path}", file=sys.stderr)
        return 0

    cross_path.write_text(updated, encoding="utf-8")
    print(f"patch_meson_cross: enabled ccache in {cross_path}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

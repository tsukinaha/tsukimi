#!/usr/bin/env python3
"""Patch Pixiewood's android.cross for 16KB page alignment and optional ccache."""

from __future__ import annotations

import shutil
import sys
from pathlib import Path


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print("usage: patch_meson_cross.py <path/to/android.cross>", file=sys.stderr)
        return 2

    cross_path = Path(argv[0])
    content = cross_path.read_text(encoding="utf-8")
    updated = content

    # Ensure all Pixiewood-built shared libraries (GTK, GLib, Adwaita, etc.) use
    # 16KB ELF LOAD alignment so the APK launches on Android 15/16 16KB-page devices.
    if "-Wl,-z,max-page-size=16384" not in updated:
        link_patched = updated.replace(
            "c_link_args = common_flags + ['-Wl,--build-id=sha1']",
            "c_link_args = common_flags + ['-Wl,--build-id=sha1', '-Wl,-z,max-page-size=16384']",
        )
        if link_patched != updated:
            updated = link_patched
            print(f"patch_meson_cross: enabled 16KB page alignment in {cross_path}")
        else:
            print(
                f"patch_meson_cross: warning: c_link_args line not matched in {cross_path}",
                file=sys.stderr,
            )

    if shutil.which("ccache"):
        if "'ccache'" not in updated:
            ccache_patched = updated.replace(
                "c          = toolchain / 'bin' / arch+'-linux-'+platform+'31-clang'",
                "c          = ['ccache', toolchain / 'bin' / arch+'-linux-'+platform+'31-clang']",
            ).replace(
                "cpp        = toolchain / 'bin' / arch+'-linux-'+platform+'31-clang++'",
                "cpp        = ['ccache', toolchain / 'bin' / arch+'-linux-'+platform+'31-clang++']",
            )
            if ccache_patched != updated:
                updated = ccache_patched
                print(f"patch_meson_cross: enabled ccache in {cross_path}")
            else:
                print(
                    f"patch_meson_cross: warning: compiler lines not matched in {cross_path}",
                    file=sys.stderr,
                )
    else:
        print("patch_meson_cross: ccache not found, leaving compilers unchanged")

    if updated != content:
        cross_path.write_text(updated, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

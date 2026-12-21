#!/usr/bin/env python3
"""Install prebuilt libmpv shared libraries and NDK libc++_shared.so for Android."""

from __future__ import annotations

import os
import shutil
import stat
import sys
from pathlib import Path


def copy_lib(src: Path, dst_dir: Path) -> None:
    dst = dst_dir / src.name
    shutil.copyfile(src, dst)
    dst.chmod(dst.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    print(f"copy_android_libs: {src} -> {dst}", flush=True)


def main(argv: list[str]) -> int:
    if len(argv) != 4:
        print(
            "usage: copy_android_libs.py <android-libdir> <libcpp-path> <meson-libdir>",
            file=sys.stderr,
        )
        return 2

    android_libdir = Path(argv[1])
    libcpp_path = Path(argv[2])
    meson_libdir = Path(argv[3])

    prefix = os.environ.get("MESON_INSTALL_DESTDIR_PREFIX")
    if not prefix:
        print("copy_android_libs: MESON_INSTALL_DESTDIR_PREFIX is unset", file=sys.stderr)
        return 1

    destination = Path(prefix) / meson_libdir
    destination.mkdir(parents=True, exist_ok=True)

    so_files = sorted(
        p for p in android_libdir.glob("*.so*") if p.is_file() and not p.is_symlink()
    )
    if not any(p.name == "libmpv.so" for p in so_files):
        print(f"copy_android_libs: libmpv.so missing in {android_libdir}", file=sys.stderr)
        return 1

    for so in so_files:
        copy_lib(so, destination)

    if not libcpp_path.is_file():
        print(f"copy_android_libs: missing {libcpp_path}", file=sys.stderr)
        return 1
    copy_lib(libcpp_path, destination)

    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

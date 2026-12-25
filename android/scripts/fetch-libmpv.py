#!/usr/bin/env python3
"""Fetch and extract prebuilt libmpv for Android from edde746/mpv-build."""

from __future__ import annotations

import argparse
import hashlib
import shutil
import sys
import tarfile
import urllib.request
from pathlib import Path


def parse_lock(lock_path: Path) -> dict[str, str]:
    values: dict[str, str] = {}
    for line in lock_path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or line.startswith("["):
            continue
        key, _, val = line.partition("=")
        values[key.strip()] = val.strip().strip('"')
    return values


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--lock", type=Path, required=True)
    parser.add_argument("--abi", choices=["arm64-v8a", "x86_64"], required=True)
    parser.add_argument("--sysroot", type=Path, required=True)
    args = parser.parse_args(argv)

    lock = parse_lock(args.lock)
    release = lock["libmpv-release"]
    key = lock["libmpv-key"]
    expected_sha = lock[f"libmpv-sha256-{args.abi}"]

    asset = f"libmpv-android-{key}-{args.abi}.tar.gz"
    url = f"https://github.com/edde746/mpv-build/releases/download/{release}/{asset}"

    cache_dir = args.sysroot / "downloads"
    cache_dir.mkdir(parents=True, exist_ok=True)
    archive = cache_dir / asset

    if not archive.is_file() or sha256_file(archive) != expected_sha:
        print(f"fetch-libmpv: downloading {url}", flush=True)
        urllib.request.urlretrieve(url, archive)
        actual_sha = sha256_file(archive)
        if actual_sha != expected_sha:
            archive.unlink(missing_ok=True)
            print(
                f"fetch-libmpv: checksum mismatch for {asset}: "
                f"got {actual_sha}, expected {expected_sha}",
                file=sys.stderr,
            )
            return 1

    extract_dir = args.sysroot / f"libmpv-extract-{args.abi}"
    if extract_dir.exists():
        shutil.rmtree(extract_dir)
    extract_dir.mkdir(parents=True)

    with tarfile.open(archive, "r:gz") as tf:
        tf.extractall(extract_dir, filter="data")

    lib_dst = args.sysroot / "lib" / args.abi
    lib_dst.mkdir(parents=True, exist_ok=True)

    found_mpv = False
    for so_file in sorted(extract_dir.rglob("*.so*")):
        if not so_file.is_file() or so_file.is_symlink():
            continue
        dst = lib_dst / so_file.name
        shutil.copy2(so_file, dst)
        print(f"fetch-libmpv: staged {dst}")
        if so_file.name == "libmpv.so":
            found_mpv = True

    include_dst = args.sysroot / "include"
    for mpv_hdr_dir in extract_dir.rglob("mpv"):
        if mpv_hdr_dir.is_dir() and (mpv_hdr_dir / "client.h").is_file():
            target_hdr = include_dst / "mpv"
            if target_hdr.exists():
                shutil.rmtree(target_hdr)
            shutil.copytree(mpv_hdr_dir, target_hdr)
            print(f"fetch-libmpv: staged headers into {target_hdr}")
            break

    if not found_mpv:
        print(f"fetch-libmpv: libmpv.so not found inside {asset}", file=sys.stderr)
        return 1

    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

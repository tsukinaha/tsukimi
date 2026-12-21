#!/usr/bin/env python3
"""Build Tsukimi's Rust core as an Android staticlib for Meson/Pixiewood."""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cargo", required=True)
    parser.add_argument("--manifest", required=True)
    parser.add_argument("--target-dir", required=True)
    parser.add_argument("--triple", required=True)
    parser.add_argument("--abi", required=True)
    parser.add_argument("--profile", choices=["debug", "release"], default="release")
    parser.add_argument("--output", required=True)
    args = parser.parse_args(argv)

    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = args.target_dir

    sysroot = env.get("TSUKIMI_ANDROID_SYSROOT")
    if not sysroot:
        print("cargo_build.py: TSUKIMI_ANDROID_SYSROOT is unset", file=sys.stderr)
        return 1

    libdir = os.path.join(sysroot, "lib", args.abi)
    env["PKG_CONFIG_LIBDIR"] = os.path.join(libdir, "pkgconfig")
    env["PKG_CONFIG_ALLOW_CROSS"] = "1"
    env.pop("PKG_CONFIG_SYSROOT_DIR", None)

    # Tell gettext-sys to use pre-provided intl (dylib mode so rustc staticlib
    # does not attempt to bundle libintl.a; Meson links proxy-libintl into the
    # final libtsukimi.so).
    env["GETTEXT_DIR"] = os.path.join(sysroot, "gettext")
    env.pop("GETTEXT_STATIC", None)

    cmd = [
        args.cargo,
        "rustc",
        "--manifest-path",
        args.manifest,
        "--lib",
        "--target",
        args.triple,
        "--locked",
    ]
    if args.profile == "release":
        cmd.append("--release")
    cmd += ["--", "--crate-type", "staticlib"]

    print(f"cargo_build.py: {' '.join(cmd)}", flush=True)
    subprocess.run(cmd, env=env, check=True)

    built = Path(args.target_dir) / args.triple / args.profile / "libtsukimi.a"
    if not built.is_file():
        print(f"cargo_build.py: expected artifact missing: {built}", file=sys.stderr)
        return 1

    shutil.copy2(built, args.output)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

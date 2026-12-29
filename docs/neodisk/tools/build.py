#!/usr/bin/env python3
"""NeoDisk R1 build entry point.

    python3 docs/neodisk/tools/build.py                 release build
    python3 docs/neodisk/tools/build.py test [args…]    unit tests
    python3 docs/neodisk/tools/build.py profile         release build with symbols

Uses the committed Cargo.lock and the crates already downloaded (--offline).
Installs nothing and changes nothing outside target/. On Rust < 1.95 it adds
the wrapper rustc-msrv.sh (see there) and skips cargo's version check.
"""
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
WRAPPER = os.path.join(HERE, "rustc-msrv.sh")


def rustc_version():
    out = subprocess.run(["rustc", "--version"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    major, minor = re.search(r"rustc (\d+)\.(\d+)", out).groups()
    return int(major), int(minor)


def main():
    args = sys.argv[1:]
    mode = args.pop(0) if args else "release"
    common = ["--locked", "--offline"]
    if rustc_version() < (1, 95):
        os.chmod(WRAPPER, 0o755)
        common += ["--ignore-rust-version", "--config", f'build.rustc-wrapper="{WRAPPER}"']
    if mode == "release":
        cmd = ["cargo", "build", "--release", *common, *args]
    elif mode == "profile":
        cmd = ["cargo", "build", "--release", *common, "--config", "profile.release.strip=false",
               "--config", "profile.release.debug=1", "--target-dir", "target/neodisk-r1/profile-build", *args]
    elif mode == "test":
        cmd = ["cargo", "test", *common, *args]
    else:
        cmd = ["cargo", mode, *common, *args]
    print("+", " ".join(cmd), flush=True)
    sys.exit(subprocess.run(cmd, cwd=ROOT).returncode)


if __name__ == "__main__":
    main()

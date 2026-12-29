#!/usr/bin/env python3
"""Runs a local build in isolation, for tests and for trying it out.

    run.py keep <name>                    copy the program in NeoDisk.app to target/neodisk-r1/bin/<name>
    run.py shot <bin> <prefix> [K=V …]    open the made-up demo disk, screenshot this window only, quit
    run.py drive <bin> <script.json> <out.json> [K=V …]
                                          play a script of input events, write what happened
    run.py open [folder]                  open target/bundle/NeoDisk.app for a person to use;
                                          deleting there is real
    run.py demo                           the same with made-up disks: nothing on
                                          this Mac is read or deleted
                                          (both: --bin r1.1 or --bin r1-final for those versions)

Settings live in target/neodisk-r1/config-*, never in the user's own. No
sponsor catalog is fetched (SQUIRRELDISK_ADS points to an empty list).
"""
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
WORK = os.path.join(ROOT, "target", "neodisk-r1")
BIN = os.path.join(WORK, "bin")


def binary(name):
    """`current`: the program in NeoDisk.app (see bundle.py), `debug`: the quick
    build, `profile`: release with symbols, else a kept copy."""
    if name == "current":
        return os.path.join(ROOT, "target", "bundle", "NeoDisk.app", "Contents", "MacOS", "NeoDisk")
    if name in ("debug", "profile"):
        folder = os.path.join(ROOT, "target", "debug") if name == "debug" else os.path.join(WORK, "profile-build", "release")
        new = os.path.join(folder, "NeoDisk")
        return new if os.path.exists(new) else os.path.join(folder, "squirreldisk")  # up to R1.1
    return os.path.join(BIN, name)


def environment(config, extra):
    cfg = os.path.join(WORK, config)
    os.makedirs(cfg, exist_ok=True)
    ads = os.path.join(WORK, "no-ads.json")
    with open(ads, "w") as f:
        f.write("[]")
    env = dict(os.environ, SQUIRRELDISK_CONFIG_DIR=cfg, SQUIRRELDISK_ADS=ads, SQUIRRELDISK_DETACHED="1", NEODISK_ISOLATED="1")
    env.update(kv.split("=", 1) for kv in extra)
    return env


def run(cmd, env, limit, evidence=None):
    """Waits for `cmd`. Past `limit` seconds it is stopped, after its call
    stacks were written to `evidence`."""
    p = subprocess.Popen(cmd, env=env, cwd=ROOT, stdin=subprocess.DEVNULL)
    try:
        code = p.wait(limit)
        print("exit", code)
        return code
    except subprocess.TimeoutExpired:
        if evidence:
            subprocess.run(["sample", str(p.pid), "3", "-file", evidence], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        p.kill()
        p.wait()
        print(f"stopped after {limit} s", evidence or "")
        return 124


def drive(name, script, out, extra):
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    cfg = "config-drive"
    # every run starts from default settings
    shutil.rmtree(os.path.join(WORK, cfg), ignore_errors=True)
    base = [f"NEODISK_DRIVE={os.path.abspath(script)}", f"NEODISK_DRIVE_OUT={os.path.abspath(out)}", "SQD_WINDOW=1180x760", "SQUIRRELDISK_LANG=en"]
    return run([binary(name)], environment(cfg, base + extra), 240, os.path.abspath(out) + ".stuck.txt")


def main():
    what, args = sys.argv[1], sys.argv[2:]
    if what == "keep":
        os.makedirs(BIN, exist_ok=True)
        shutil.copy2(binary("current"), os.path.join(BIN, args[0]))
        print("kept", os.path.join(BIN, args[0]))
        return 0
    if what == "shot":
        name, prefix, extra = args[0], args[1], args[2:]
        out = os.path.join(WORK, "shots", prefix)
        os.makedirs(os.path.dirname(out), exist_ok=True)
        base = ["MARKETING_DEMO=1", "SQD_SCAN=/", f"SQD_SHOT={out}", "SQD_SHOT_AT=9", "SQD_QUIT=1", "SQD_WINDOW=1180x760", "SQUIRRELDISK_LANG=en"]
        return run([binary(name)], environment("config-shot", base + extra), 60)
    if what == "drive":
        return drive(args[0], args[1], args[2], args[3:])
    # kept versions share their settings; NeoDisk.app has its own, so that both can run
    name, config = "current", "config-neodisk"
    if "--bin" in args:
        config = "config-owner"
        i = args.index("--bin")
        name = args[i + 1]
        del args[i:i + 2]
    if what == "open":
        return run([binary(name), *args], environment(config, []), None)
    if what == "demo":
        return run([binary(name)], environment(config, ["MARKETING_DEMO=1"]), None)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main())

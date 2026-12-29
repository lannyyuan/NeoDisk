#!/usr/bin/env python3
"""Where the main thread's time goes during an interaction.

    sample.py <bin> <nodes> <scene> [seconds]

Plays a scene of perf.py over and over in a build with symbols (`profile`, see
build.py) and runs the system's `sample` tool on it. Prints the share of each
function, callees included, of the time the main thread was not waiting. Raw
output: target/neodisk-r1/samples/<bin>-<scene>.txt.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
import perf  # noqa: E402
import run as runner  # noqa: E402

OUT = os.path.join(runner.WORK, "samples")
WAITING = re.compile(r"mach_msg|__psynch|semaphore_wait|kevent|__select|usleep|nanosleep|__ulock_wait|swtch_pri|NSWaitUntilHostTime|__workq_kernreturn")


def tree(text, main_thread):
    """(depth, count, function) of the main thread, or of all others, in the
    order printed"""
    lines = text.split("Call graph:")[1].split("Total number in stack")[0].splitlines()
    take, threads = False, 0
    for line in lines:
        m = re.match(r"^([\s+!:|]*)(\d+)\s+(.*)$", line)
        if not m:
            continue
        depth, count, what = len(m[1]), int(m[2]), m[3]
        if what.startswith("Thread_"):
            threads += 1  # the main one comes first
            take = (threads == 1) == main_thread
            continue
        if take:
            yield depth, count, re.sub(r"\s+\(in .*", "", what)


def summary(path):
    text = open(path, errors="replace").read()
    shares(text, True)
    shares(text, False)


def shares(text, main_thread):
    rows = list(tree(text, main_thread))
    stack, incl, own = [], {}, {}
    total = waiting = 0
    for i, (d, n, f) in enumerate(rows):
        while stack and stack[-1][0] >= d:
            stack.pop()
        if not stack:
            total += n
        kids = 0
        for d2, n2, _ in rows[i + 1:]:
            if d2 <= d:
                break
            # children are the entries one step in
            if kids == 0:
                first = d2
            if d2 == first:
                kids += n2
        self_time = n - kids
        idle = any(WAITING.search(x[1]) for x in stack) or WAITING.search(f)
        if idle:
            waiting += self_time
        else:
            own[f] = own.get(f, 0) + self_time
            for g in {f, *(x[1] for x in stack)}:
                incl[g] = incl.get(g, 0) + self_time
        stack.append((d, f))
    busy = max(1, total - waiting)
    print(f"\n=== {'the main thread' if main_thread else 'all other threads'}: {total} samples, {busy} at work")

    def short(f):
        if re.match(r"_R[A-Z]", f):
            # Rust's newer mangling: its identifiers are enough to read it
            f, words = re.sub(r"Cs[0-9A-Za-z]+_|(?<=[A-Z])s[0-9A-Za-z]*_|B[0-9A-Za-z]*_", "", f), []
            while m := re.search(r"(\d+)_?", f):
                words.append(f[m.end():m.end() + int(m[1])])
                f = f[m.end() + int(m[1]):]
            f = "::".join(words)
        return re.sub(r"::h[0-9a-f]{16}$", "", f)[:110]

    print("\nwith what they call:")
    for f, n in sorted(incl.items(), key=lambda x: -x[1])[:70 if main_thread else 25]:
        if n * 100 >= busy:
            print(f"{n / busy * 100:5.1f}%  {short(f)}")
    print("\nby themselves:")
    for f, n in sorted(own.items(), key=lambda x: -x[1])[:25 if main_thread else 10]:
        print(f"{n / busy * 100:5.1f}%  {short(f)}")


def main():
    name, nodes, scene = sys.argv[1:4]
    seconds = int(sys.argv[4]) if len(sys.argv) > 4 else 40
    os.makedirs(OUT, exist_ok=True)
    steps = [{k: v for k, v in s.items() if v is not None} for s in perf.scenes()[scene]]
    # the measured inputs again and again; what comes before them once
    begin = next(i for i, s in enumerate(steps) if "name" in s and s["do"] != "state")
    script, raw = os.path.join(OUT, scene + ".script.json"), os.path.join(OUT, f"{name}-{scene}.txt")
    with open(script, "w") as f:
        json.dump(steps[:begin] + steps[begin:-1] * 400, f)
    # default settings: the chart chosen by the last scene must not stay
    shutil.rmtree(os.path.join(runner.WORK, "config-sample"), ignore_errors=True)
    env = runner.environment("config-sample", [f"NEODISK_DRIVE={script}", f"NEODISK_DRIVE_OUT={OUT}/drive.json", f"NEODISK_SYNTH={nodes}", "SQD_WINDOW=1180x760", "SQUIRRELDISK_LANG=en"])
    app = subprocess.Popen([runner.binary(name)], env=env, cwd=runner.ROOT, stdin=subprocess.DEVNULL)
    try:
        time.sleep(4)
        r = subprocess.run(["sample", str(app.pid), str(seconds), "1", "-mayDie", "-file", raw], capture_output=True, text=True, timeout=seconds + 90)
        if r.returncode != 0:
            print(r.stdout[-500:], r.stderr[-500:])
            return 1
    finally:
        app.terminate()
        app.wait(20)
    print(f"--- {name}, {scene}, {nodes} nodes, {seconds} s")
    summary(raw)
    return 0


if __name__ == "__main__":
    if len(sys.argv) == 2 and os.path.exists(sys.argv[1]):
        sys.exit(summary(sys.argv[1]))
    if len(sys.argv) < 4:
        print(__doc__)
        sys.exit(2)
    sys.exit(main())

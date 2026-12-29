#!/usr/bin/env python3
"""Interaction latency in the real window (evidence P).

    perf.py run <nodes> <rounds> <bin> [bin …] [--only scene,scene] [--minutes N]
          plays every scene with every build, taking turns, on a made-up tree;
          goes on where it was stopped, for at most N minutes (default 9)
    perf.py report <nodes> <bin> [bin …]
          tables from the raw data; with two builds, also the difference

Raw data: target/neodisk-r1/perf/<nodes>/<bin>/<scene>-<round>.json.
Times are microseconds since the event entered the app (raw_input_hook):
  ui     the UI code of the first frame that shows the change is done (CPU)
  paint  the drawing commands of that frame were submitted (CPU)
  swap   its buffers were swapped; bounded by vsync, not when the screen lit up
  done   as paint, with the background results in as well
  cpu_ui, cpu_paint   processor time of the main thread up to ui and paint
A frame's cost is from its input to its last drawing command, on the clock and
in processor time. The clock also counts what the system gives to others, and
a busy machine slows both. So a fixed piece of work is timed before and after
each run (conditions.jsonl). Took it more than QUIET in any run of a scene and
round, that round is set aside for all builds, in noisy/, and played again:
the rule looks at the machine only, never at the results. Changes come with a 95% interval (bootstrap over
the samples); one that contains 0 is not told apart from noise.
"""
import json
import math
import os
import random
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
import run as runner  # noqa: E402

OUT = os.path.join(runner.WORK, "perf")
BUDGET = 16_700
QUIET = 40  # ms; about 20 when nothing else runs


def do(what, **k):
    return {"do": what, **k}


SETTLE = do("settle")
STATE = do("state", name="end")
CMD = "cmd"


def scenes():
    """Short enough to fit between other work of the machine; PARTS says how
    many make up a round, of at least 50 samples per name."""
    treemap = [do("key", key="Digit2", mods=CMD), SETTLE]
    many = [SETTLE, do("enter", rank=5), SETTLE]
    spots = ["child:0", "child:0.0", "child:1", "child:0.0.0", "child:0.1", "child:1.0"]
    hover = [do("move", at=spots[i % len(spots)], name="hover chart") for i in range(54)]
    pick = [do("click", at=spots[i % len(spots)], name="select in chart") for i in range(54)]
    step = [do("click", at="go:0", name="enter folder"), do("key", key="ArrowLeft", name="back up")]
    words = []
    for _ in range(5):
        words += [do("click", at="find"), do("text", text="cache .mov", name="type a letter"), SETTLE, do("click", at="clear"), SETTLE]
    clear = [do("click", at="size:1"), SETTLE, do("click", at="clear", name="clear the conditions"), SETTLE] * 25
    filters = []
    for k in range(8):
        filters += [do("click", at=f"cat:{k % 4}", name="toggle a type"), do("click", at="size:1", name="pick a size"), do("click", at="size:2", name="pick a size"), do("click", at="size:0", name="pick a size"), do("click", at=f"cat:{k % 4}", name="toggle a type")]
    return {
        "hover": [SETTLE, *hover, STATE],
        "hover-treemap": [SETTLE, *treemap, *hover, STATE],
        "hover-rows": [*many, *[do("move", at=f"row:{(i * 5) % 16}", name="hover a row") for i in range(54)], STATE],
        "select": [SETTLE, *pick, STATE],  # builds up to R1 only: since R1.1 a click on a folder enters it
        "select-treemap": [SETTLE, *treemap, *pick, STATE],
        "select-rows": [*many, *[do("click", at=f"row:{(i * 5) % 16}", name="select a row") for i in range(54)], STATE],
        "keys": [*many, *[do("key", key="ArrowDown", name="arrow key") for _ in range(54)], STATE],
        "scroll": [*many, do("move", at="row:5"), *[do("scroll", at=None, dy=-90 if i < 40 else 90, name="scroll") for i in range(54)], do("wait", ms=300), STATE],
        "enter": [SETTLE, *(step * 13), STATE],
        "enter-treemap": [SETTLE, *treemap, *(step * 13), STATE],
        "switch": [SETTLE, *([do("key", key="Digit2", mods=CMD, name="switch chart"), do("key", key="Digit1", mods=CMD, name="switch chart")] * 25), STATE],
        "type": [SETTLE, *words, STATE],
        "clear": [SETTLE, *clear, STATE],
        "filter": [SETTLE, *filters, STATE],
        "filter-only": [SETTLE, do("click", at="size:1"), SETTLE, do("click", at="mode:only"), SETTLE, do("click", at="size:0"), SETTLE, *filters, STATE],
        "idle": [SETTLE, do("move", at="frac:0.7,0.02"), do("wait", ms=1000), do("idle", ms=5000, name="idle, sunburst"), *treemap, do("wait", ms=1000), do("idle", ms=5000, name="idle, treemap"), STATE],
    }


PARTS = {"enter": 4, "enter-treemap": 4, "clear": 2, "filter": 4, "filter-only": 4}


def folder(nodes, name):
    return os.path.join(OUT, str(nodes), name)


def conditions():
    t = []
    for _ in range(9):
        a = time.perf_counter()
        x = 0
        for i in range(200_000):
            x += i * i
        t.append((time.perf_counter() - a) * 1000)
    return {"load": round(os.getloadavg()[0], 2), "work_ms": round(statistics.median(t), 1), "work_max_ms": round(max(t), 1)}


def play(nodes, name, title, steps, file):
    """One run; returns what is wrong with it, and the machine's condition."""
    steps = [{k: v for k, v in s.items() if v is not None} for s in steps]
    script = os.path.join(OUT, str(nodes), title + ".script.json")
    with open(script, "w") as f:
        json.dump(steps, f)
    before = conditions()
    code = runner.drive(name, script, file, [f"NEODISK_SYNTH={nodes}"])
    after = conditions()
    if code != 0 or not os.path.exists(file):
        return ["did not finish"], before, after
    d = json.load(open(file))
    return [c["name"] for c in d["checks"] if not c["ok"]], before, after


def measure(nodes, rounds, bins, only, minutes):
    host = subprocess.run([sys.executable, os.path.join(HERE, "host.py")], capture_output=True, text=True).stdout
    end = time.monotonic() + minutes * 60
    for name in bins:
        os.makedirs(os.path.join(folder(nodes, name), "noisy"), exist_ok=True)
        with open(os.path.join(folder(nodes, name), "host.txt"), "a") as f:
            f.write(host)
    plan = [(t, i) for r in range(rounds) for t in scenes() if not only or t in only for i in range(r * PARTS.get(t, 1), (r + 1) * PARTS.get(t, 1))]
    path = lambda name, t, i: os.path.join(folder(nodes, name), f"{t}-{i}.json")  # noqa: E731
    failed = kept = aside = 0
    for title, i in plan:
        if all(os.path.exists(path(n, title, i)) for n in bins):
            continue
        while True:
            while (c := conditions())["work_ms"] > QUIET and time.monotonic() < end:
                time.sleep(5)
            if time.monotonic() > end:
                left = sum(not all(os.path.exists(path(n, t, k)) for n in bins) for t, k in plan)
                print(f"time is up: {kept} rounds kept, {aside} set aside, {failed} failed, {left} of {len(plan)} to go; machine now {c}")
                return 2
            states, wrong = [], []
            # take turns, and turns at going first
            for name in bins if i % 2 == 0 else bins[::-1]:
                bad, before, after = play(nodes, name, title, scenes()[title], path(name, title, i) + ".new")
                wrong += [f"{name} {title} {i}: {b}" for b in bad]
                states.append((name, before, after))
            quiet = all(x["work_ms"] <= QUIET for _, *two in states for x in two)
            for name, before, after in states:
                with open(os.path.join(folder(nodes, name), "conditions.jsonl"), "a") as f:
                    f.write(json.dumps({"scene": title, "round": i, "at": time.strftime("%H:%M:%S"), "kept": quiet and not wrong, "load": before["load"], "work_ms": before["work_ms"], "work_after_ms": after["work_ms"]}) + "\n")
                new = path(name, title, i) + ".new"
                if os.path.exists(new):
                    os.rename(new, path(name, title, i) if quiet and not wrong else os.path.join(folder(nodes, name), "noisy", f"{title}-{i}-{time.strftime('%H%M%S')}.json"))
            if wrong:
                failed += 1
                print(*wrong, sep="\n")
                break
            if quiet:
                kept += 1
                break
            aside += 1
    print(f"done: {kept} rounds kept now, {aside} set aside, {failed} failed, of {len(plan)}")
    return failed


def pick(v, q):
    v = sorted(v)
    return v[max(0, math.ceil(q * len(v)) - 1)] if v else 0


def interval(x, y, q):
    """95% interval of the change of a quantile from x to y"""
    rnd = random.Random(1)
    d = sorted(pick(rnd.choices(y, k=len(y)), q) - pick(rnd.choices(x, k=len(x)), q) for _ in range(1000))
    return d[25], d[974]


def change(x, y, q):
    lo, hi = interval(x, y, q)
    mark = "" if lo > 0 or hi < 0 else " (noise)"
    return f"{(pick(y, q) - pick(x, q)) / 1000:+.1f} [{lo / 1000:+.1f}, {hi / 1000:+.1f}]{mark}"


def load(nodes, name):
    """scene name → samples and frames of all rounds"""
    out, idle, states = {}, {}, {}
    d = folder(nodes, name)
    for f in sorted(os.listdir(d)):
        if not f.endswith(".json"):
            continue
        data = json.load(open(os.path.join(d, f)))
        chart = " (treemap)" if "-treemap" in f else " (only)" if "-only" in f else ""
        for s in data["samples"]:
            e = out.setdefault(s["name"] + chart, {"samples": [], "frames": [], "cpu": [], "intervals": [], "spans": []})
            e["samples"].append(s)
            for fr in data["frames"][s["frames"][0]:s["frames"][1]]:
                e["frames"].append(fr[2] - fr[0])
                e["cpu"].append(fr[6])
                e["intervals"].append(fr[3] - fr[0])
                e["spans"].append(fr[4])
        for i in data["idle"]:
            idle.setdefault(i["name"], []).append(i)
        for c in data["checks"]:
            if "state" in c:
                states[f] = c["state"]
    return out, idle, states


def ms(v):
    return f"{v / 1000:.1f}"


def report(nodes, bins):
    data = {b: load(nodes, b) for b in bins}
    lines = []
    for what, title in [("ui", "UI code done"), ("paint", "drawing submitted"), ("swap", "buffers swapped"), ("done", "results complete"), ("cpu_paint", "processor time until the drawing was submitted")]:
        lines += [f"\n### {title} (ms after the input): p50 / p95 / slowest", "", "| interaction | " + " | ".join(f"{b} n | {b}" for b in bins) + (" | p50 change | p95 change |" if len(bins) == 2 else " |"), "|---" * (1 + 2 * len(bins) + 2 * (len(bins) == 2)) + "|"]
        for scene in data[bins[0]][0]:
            row, both = [scene], []
            for b in bins:
                v = [s[what] for s in data[b][0].get(scene, {"samples": []})["samples"] if s[what] is not None]
                row += [str(len(v)), f"{ms(pick(v, .5))} / {ms(pick(v, .95))} / {ms(max(v, default=0))}"]
                both.append(v)
            if len(bins) == 2:
                row += [change(*both, .5), change(*both, .95)] if all(both) else ["", ""]
            lines.append("| " + " | ".join(row) + " |")
    for key, title in [("frames", "on the clock"), ("cpu", "processor time")]:
        lines += [f"\n### Cost of each frame during these, {title} (ms): p50 / p95 / slowest, frames over 16.7 ms", "", "| interaction | " + " | ".join(f"{b} frames | {b} | over" for b in bins) + " |", "|---" * (1 + 3 * len(bins)) + "|"]
        for scene in data[bins[0]][0]:
            row = [scene]
            for b in bins:
                v = data[b][0].get(scene, {key: []})[key]
                row += [str(len(v)), f"{ms(pick(v, .5))} / {ms(pick(v, .95))} / {ms(max(v, default=0))}", f"{sum(x > BUDGET for x in v)}"]
            lines.append("| " + " | ".join(row) + " |")
    lines += ["\n### Where the UI code spends it (mean processor ms per frame)", ""]
    for b in bins:
        names = []
        for e in data[b][0].values():
            for s in e["spans"]:
                names += [n for n in s if n not in names]
        lines += [f"\n**{b}**\n", "| interaction | " + " | ".join(names) + " |", "|---" * (1 + len(names)) + "|"]
        for scene, e in data[b][0].items():
            n = max(1, len(e["spans"]))
            lines.append(f"| {scene} | " + " | ".join(f"{sum(s.get(k, 0) for s in e['spans']) / n / 1000:.2f}" for k in names) + " |")
    lines += ["\n### Left alone", "", "| scene | " + " | ".join(f"{b} frames/s | {b} busy ms/s" for b in bins) + " |", "|---" * (1 + 2 * len(bins)) + "|"]
    for scene in data[bins[0]][1]:
        row = [scene]
        for b in bins:
            v = data[b][1].get(scene, [])
            t = sum(i["ms"] for i in v) / 1000 or 1
            row += [f"{sum(i['frames'] for i in v) / t:.1f}", f"{sum(i['busy_us'] for i in v) / 1000 / t:.1f}"]
        lines.append("| " + " | ".join(row) + " |")
    lines += ["\n### The machine before each run: median / highest", "", "| build | runs | load | fixed work, ms |", "|---|---|---|---|"]
    for b in bins:
        path = os.path.join(folder(nodes, b), "conditions.jsonl")
        c = [json.loads(x) for x in open(path)] if os.path.exists(path) else []
        c = [x for x in c if x.get("kept", True)]
        if c:
            lines.append(f"| {b} | {len(c)} | " + " | ".join(f"{statistics.median(x[k] for x in c):.1f} / {max(x[k] for x in c):.1f}" for k in ("load", "work_ms")) + " |")
    lost = {b: sum(s["ui"] is None for e in data[b][0].values() for s in e["samples"]) for b in bins}
    lines += ["", f"Inputs without a visible effect: {lost}"]
    if len(bins) == 2:
        a, b = (data[x][2] for x in bins)
        same = [f for f in a if f in b]
        # colours and layout are compared through `geometry`; positions to a hair
        def differs(x, y):
            return [k for k in x if x[k] != y.get(k) and not (k == "geometry" and abs(x[k] - y[k]) < 1)]
        diff = {f: differs(a[f], b[f]) for f in same if differs(a[f], b[f])}
        lines.append(f"Final states compared: {len(same)}, different: {diff or 0}")
    text = "\n".join(lines) + "\n"
    path = os.path.join(OUT, str(nodes), "report-" + "-vs-".join(bins) + ".md")
    with open(path, "w") as f:
        f.write(text)
    print(text)
    print("written to", path)
    return 0


if __name__ == "__main__":
    args = sys.argv[1:]
    chosen = None
    if "--only" in args:
        at = args.index("--only")
        chosen = args[at + 1].split(",")
        del args[at:at + 2]
    limit = 9.0
    if "--minutes" in args:
        at = args.index("--minutes")
        limit = float(args[at + 1])
        del args[at:at + 2]
    if args and args[0] == "run":
        sys.exit(measure(int(args[1]), int(args[2]), args[3:], chosen, limit))
    if args and args[0] == "report":
        sys.exit(report(int(args[1]), args[2:]))
    print(__doc__)
    sys.exit(2)

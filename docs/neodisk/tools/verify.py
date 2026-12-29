#!/usr/bin/env python3
"""Functional acceptance of the interaction table (evidence C, D and G).

    verify.py cli  [bin]            compare `scan --json` with a plain walk, item by item
    verify.py ui   [bin] [name …]   play the scripts below in the real window and check them
    verify.py all  [bin]            both

The folder it works on is made up here (target/neodisk-r1/fixture, about
400 MB of random bytes) and is only read by the app. What the app should show is
computed in this file from the disk, never taken from the app. Results:
target/neodisk-r1/verify/<bin>/*.json and shots/<bin>/*.png.
"""
import json
import os
import random
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True
import run as runner  # noqa: E402

FIX = os.path.join(runner.WORK, "fixture")
KB, MB = 1024, 1_000_000
# the scanner's documented limits (src/scan/mod.rs, ScanLimits::default)
KEEP_MIN, KEEP_MAX = 32 * 1024, 48


# ---------------------------------------------------------------- the fixture

def plan():
    """(relative path, bytes)"""
    r = random.Random(7)
    f = [("Movies/trip.mov", 120 * MB), ("Movies/clip.MP4", 30 * MB), ("Movies/notes.txt", 64 * KB)]
    f += [(f"Movies/sub-{i:02}.srt", 2 * KB) for i in range(20)]
    for i in range(30):
        f.append((f"Photos/2023/img_{i:03}.jpg", r.randint(800, 2600) * KB))
    for i in range(12):
        f.append((f"Photos/2024/raw_{i:03}.DNG", r.randint(900, 1500) * KB))
    f += [("Projects/site/index.html", 40 * KB), ("Projects/site/video-bg.mov", 15 * MB)]
    f += [("Projects/site/node_modules/pkg-a/x.js", 3 * MB), ("Projects/site/node_modules/pkg-b/y.js", 2 * MB)]
    f += [(f"Projects/site/node_modules/pkg-b/lib/m{i:03}.js", 1 * KB) for i in range(100)]
    f += [(f"Projects/cache/blob-{i:02}.bin", (40 + i) * KB) for i in range(60)]  # more than are kept by name
    f += [("Music/song.flac", 25 * MB), ("Music/Live Set.wav", 13 * MB), ("Music/cover.png", 300 * KB)]
    f += [("Tool.app/Contents/MacOS/tool", 12 * MB), ("Tool.app/Contents/Resources/intro.mov", 11 * MB)]
    f += [("备份/归档.zip", 40 * MB), ("备份/old cache.tar.gz", 18 * MB)]
    f += [("README", 50 * KB)]
    return f


def build():
    if os.path.exists(FIX + ".complete"):
        return
    print("making the fixture…")
    rnd = random.Random(11)
    for path, size in plan():
        p = os.path.join(FIX, path)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f:
            while size > 0:
                n = min(size, 1 << 20)
                f.write(rnd.randbytes(n))
                size -= n
    os.makedirs(os.path.join(FIX, "Empty"), exist_ok=True)
    if not os.path.islink(os.path.join(FIX, "shortcut")):
        os.symlink("Movies", os.path.join(FIX, "shortcut"))
    os.sync()
    open(FIX + ".complete", "w").close()


# ------------------------------------------------------- what should be there

class Node:
    def __init__(self, name, path, kind):
        self.name, self.path, self.kind = name, path, kind
        self.size = self.files = 0
        self.kids = []

    def walk(self):
        yield self
        for k in self.kids:
            yield from k.walk()


def walk(path, name):
    d = Node(name, path, "dir")
    files = []
    with os.scandir(path) as it:
        for e in it:
            if e.is_symlink():
                continue
            if e.is_dir(follow_symlinks=False):
                d.kids.append(walk(e.path, e.name))
            else:
                n = Node(e.name, e.path, "file")
                n.size, n.files = e.stat(follow_symlinks=False).st_blocks * 512, 1
                files.append(n)
    files.sort(key=lambda n: -n.size)
    kept = [n for n in files[:KEEP_MAX] if n.size >= KEEP_MIN]
    rest = files[len(kept):]
    d.kids += kept
    if rest:
        s = Node("\u2026", path, "small_files")
        s.size, s.files = sum(n.size for n in rest), len(rest)
        d.kids.append(s)
    d.size = sum(k.size for k in d.kids)
    d.files = sum(k.files for k in d.kids)
    d.kids.sort(key=lambda n: -n.size)
    return d


# written from the interaction table, not from the app's own list
CATS = ["video", "image", "audio", "archive", "document", "code", "app", "other"]
EXT = {"mov": 0, "mp4": 0, "jpg": 1, "dng": 1, "png": 1, "flac": 2, "wav": 2, "zip": 3, "gz": 3, "txt": 4, "js": 5, "html": 5, "bin": 6}


def cat(n):
    if ".app/" in n.path:
        return 6
    return EXT.get(n.name.rsplit(".", 1)[1].lower(), 7) if "." in n.name[1:] else 7


def search(folder, text="", least=0, cats=()):
    """The definition of F-01, F-02, F-03, F-05 and F-06, spelled out."""
    words = text.lower().split()
    hits, facets, unseen = [], [0] * 9, 0

    def named(n):
        low = n.name.lower()
        return all(low.endswith(w) if w.startswith(".") and len(w) > 1 else w in low for w in words)

    def visit(n, inside, whole):
        nonlocal unseen
        for k in n.kids:
            if k.kind == "small_files":
                if whole or (not words and not least):
                    facets[8] += k.size
                if not whole:
                    unseen += k.size
                continue
            name_ok = inside or not words or named(k)
            if k.kind == "dir":
                take = bool(words) and not cats and not whole and name_ok and k.size >= least
                if take:
                    hits.append(k)
                visit(k, name_ok, whole or take)
                continue
            if name_ok and k.size >= least:
                facets[cat(k)] += k.size
                if not whole and (not cats or cat(k) in cats):
                    hits.append(k)

    visit(folder, False, False)
    hits.sort(key=lambda n: -n.size)
    return hits, facets, unseen


# ------------------------------------------------------------------- evidence C

def cli(name):
    build()
    root = walk(FIX, FIX)
    out = subprocess.run([runner.binary(name), "scan", FIX, "--json", "--fresh", "-d", "99", "-n", "0"], env=runner.environment("config-cli", []), stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120)
    got = json.loads(out.stdout)
    bad, seen = [], 0

    def compare(want, have, where):
        nonlocal seen
        seen += 1
        if (want.size, want.files, want.kind) != (have["size"], have["files"], have["kind"]):
            bad.append(f"{where}: disk {want.kind} {want.size} {want.files}, app {have['kind']} {have['size']} {have['files']}")
        kids = {k["name"]: k for k in have.get("children") or []}
        if set(kids) != {k.name for k in want.kids} and want.kids:
            bad.append(f"{where}: other names: {sorted(set(kids) ^ {k.name for k in want.kids})}")
        for k in want.kids:
            if k.name in kids:
                compare(k, kids[k.name], f"{where}/{k.name}")

    compare(root, got, "")
    print(f"[C] {seen} items compared, {len(bad)} differ, total {root.size} bytes in {root.files} files")
    for b in bad[:20]:
        print("   ", b)
    os.makedirs(os.path.join(runner.WORK, "verify", name), exist_ok=True)
    with open(os.path.join(runner.WORK, "verify", name, "cli.json"), "w") as f:
        json.dump({"items": seen, "differences": bad, "bytes": root.size, "files": root.files}, f, ensure_ascii=False, indent=1)
    return not bad


# ------------------------------------------------------------------- evidence D

def do(what, **k):
    return {"do": what, **k}


SETTLE = do("settle")
# the demo disk takes 6 s, or over a minute with background timers (host.py)
SCANNED = do("settle", ms=120_000)
CMD = "cmd"


def key(k, mods=""):
    return do("key", key=k, mods=mods)


def expect(label, **k):
    return {"do": "expect", "name": label, **k}


def nots(d):
    return {"!" + k: v for k, v in d.items()}


def shot(name, file):
    return do("shot", file=os.path.join(runner.WORK, "shots", name, file + ".png"))


def scripts(b):
    root = walk(FIX, os.path.basename(FIX))
    top = root.kids  # largest first
    by = {n.path[len(FIX) + 1:]: n for n in root.walk() if n.kind != "small_files" and n is not root}
    row = {n.path: i for i, n in enumerate(top)}
    files = [n for n in top if n.kind == "file"]
    dirs = [i for i, n in enumerate(top) if n.kind == "dir" and n.kids]
    movies, projects, photos, music = (by[k] for k in ("Movies", "Projects", "Photos", "Music"))
    here = {"SQD_SCAN": FIX}
    S = {}

    def found(label, folder, **q):
        hits, facets, unseen = search(folder, **q)
        e = {"matches": len(hits), "total": sum(h.size for h in hits), "unsearched": unseen, "facets": facets, "view_total": folder.size, "rows": len(hits), "active": True}
        if hits:
            e |= {"first": hits[0].path, "last": hits[-1].path}
        return expect(label, **e)

    a, c = top[dirs[0]], top[dirs[1]]
    assert dirs[:2] == [0, 1]
    S["select"] = here, [
        SETTLE, expect("start", view=FIX, sel=None, rows=len(top), first=top[0].path, view_total=root.size, chart_total=root.size, scroll=0),
        do("save", as_="start"),
        do("move", at="child:1"), do("wait", ms=700),
        expect("S-04 hover on the chart", hover_chart=c.path, view=FIX, sel=None, scroll=0, first=top[0].path, rows=len(top)),
        do("move", at="child:0.0"), do("wait", ms=100), expect("S-04 deeper", hover_chart=a.kids[0].path, view=FIX, sel=None, rows=len(top)),
        do("move", at="row:1"), do("wait", ms=100), expect("S-04 hover on a row", hover_row=c.path, view=FIX, sel=None),
        do("click", at="child:0", button="right"), do("wait", ms=100), expect("S-01 right click selects a folder", sel=a.path, sel_size=a.size, view=FIX, sel_row=0, menu=True),
        key("Escape"), do("wait", ms=100),
        do("click", at="child:0.0"), do("wait", ms=100), expect("S-01 deeper item", sel=a.kids[0].path, view=FIX, sel_row=None),
        shot(b, "select-deep"),
        do("click", at="row:1"), do("wait", ms=100), expect("S-03 click on a row", sel=c.path, view=FIX),
        do("click", at="row:1", n=2), SETTLE, expect("S-03 double click", view=c.path, sel=None, rows=len(c.kids)),
        do("click", at="center"), SETTLE, expect("S-05 the centre goes up, N-02", view=FIX, sel=c.path),
        do("click", at="center"), SETTLE, expect("S-05 nothing above the top", view=FIX, sel=c.path, screen="session"),
        do("click", at="go:0"), SETTLE, expect("S-03 chevron", view=a.path),
        key("OpenBracket", CMD), SETTLE, expect("N-01 back", view=FIX),
        do("click", at="child:1", n=2), SETTLE, expect("S-02 a double click enters once", view=c.path),
        key("OpenBracket", CMD), SETTLE, key("CloseBracket", CMD), SETTLE, expect("N-01 forward", view=c.path),
        key("OpenBracket", CMD), SETTLE,
        do("click", at="node:Movies/trip.mov", n=2), SETTLE, expect("S-02 a file is not entered", view=FIX, sel=by["Movies/trip.mov"].path, notes=[["open", by["Movies/trip.mov"].path]]),
    ]

    # R1.1: one click enters a folder of the sunburst; the list and the treemap
    # still select first. What lies under the pointer once inside Photos is
    # its biggest folder, 2023, so clicks that went through would end up there.
    inner = by["Photos/2023"]
    pause = do("wait", ms=700)
    S["enter"] = here, [
        SETTLE, do("click", at="node:Photos"), expect("S-02 one click enters, without waiting", view=photos.path, sel=None, rows=len(photos.kids), notes=[]),
        SETTLE, do("click", at="center"), SETTLE, expect("S-05 back in one click", view=FIX, sel=photos.path),
        key("OpenBracket", CMD), SETTLE, expect("N-01 back", view=photos.path),
        key("OpenBracket", CMD), SETTLE, expect("N-01 back to the start", view=FIX, sel=photos.path),
        key("CloseBracket", CMD), SETTLE, expect("N-01 forward", view=photos.path),
        key("OpenBracket", CMD), SETTLE, pause,
        do("click", at="node:Photos", n=6), expect("S-02 six fast clicks enter one folder", view=photos.path, sel=None),
        SETTLE, expect("S-02 and stay there", view=photos.path, sel=None), pause,
        do("click"), expect("S-02 the same spot, later, enters the next", view=inner.path),
        SETTLE, pause, do("click"), do("wait", ms=100), expect("S-01 a file is selected", view=inner.path, sel=inner.path + "/img_*", notes=[]),
        do("click", at="center"), SETTLE, do("click", at="center"), SETTLE, expect("S-05 up twice", view=FIX, sel=photos.path), pause,
        do("click", at="node:Photos"), do("click", at="center"), SETTLE, expect("S-02 a click elsewhere is not held back", view=FIX, sel=photos.path), pause,
        do("click", at="node:Movies", mods=CMD), do("wait", ms=100), expect("S-01 with a modifier key: selected", view=FIX, sel=movies.path),
        do("click", at="find"), do("text", text=".mov"), SETTLE,
        do("click", at="node:Projects"), SETTLE, expect("S-02 conditions stay", view=projects.path, text=".mov"),
        key("OpenBracket", CMD), SETTLE, expect("N-01 with conditions", view=FIX, text=".mov"), do("click", at="clear"), SETTLE, pause,
        do("click", at="row:%d" % row[photos.path]), do("wait", ms=100), expect("S-03 a row is selected", view=FIX, sel=photos.path), pause,
        do("click", at="row:%d" % row[photos.path], n=2), SETTLE, expect("S-03 two clicks enter it", view=photos.path),
        key("OpenBracket", CMD), SETTLE, key("Digit2", CMD), SETTLE, pause,
        do("click", at="node:Movies"), do("wait", ms=100), expect("S-01 treemap: selected", chart="treemap", view=FIX, sel=movies.path), pause,
        do("click", at="node:Photos", n=2), SETTLE, expect("S-02 treemap: two clicks enter", chart="treemap", view=photos.path),
    ]

    S["group"] = here, [
        SETTLE, do("click", at="go:%d" % row[photos.path]), SETTLE,
        do("click", at="go:0"), SETTLE, expect("inside Photos/2023", view=by["Photos/2023"].path, rows=30),
        do("state", name="Photos/2023"),
        key("Digit2", CMD), SETTLE, expect("treemap", chart="treemap", view=by["Photos/2023"].path, rows=30),
        key("Digit1", CMD), SETTLE,
        do("click", at="center"), SETTLE, do("click", at="center"), SETTLE,
        expect("N-02 twice up", view=FIX, sel=photos.path),
    ]

    seq = [n.path for n in top]
    S["keys"] = here, [
        SETTLE, key("ArrowDown"), expect("N-03 down: first", sel=seq[0]), key("ArrowDown"), expect("N-03 down", sel=seq[1]),
        key("ArrowUp"), key("ArrowUp"), expect("N-03 stops at the top", sel=seq[0]),
        key("End"), expect("N-03 end", sel=seq[-1]), key("ArrowDown"), expect("N-03 stops at the end", sel=seq[-1]),
        key("Home"), expect("N-03 home", sel=seq[0]), key("PageDown"), expect("N-03 page down", sel=seq[min(len(seq) - 1, 14)], **{"!sel": seq[0]}) if len(seq) > 14 else expect("N-03 page down", sel=seq[-1]),
        key("Home"), key("ArrowRight"), SETTLE, expect("N-04 right enters", view=seq[0], sel=None),
        key("ArrowLeft"), SETTLE, expect("N-04 left goes up", view=FIX, sel=seq[0]),
        key("ArrowDown"), key("Enter"), SETTLE, expect("N-04 enter", view=seq[1]),
        key("Backspace"), SETTLE, expect("N-04 backspace", view=FIX, sel=seq[1]),
        key("Enter"), SETTLE, key("ArrowUp", CMD), SETTLE, expect("N-04 cmd up", view=FIX, sel=seq[1]),
        do("click", at="row:%d" % row[files[0].path]), key("ArrowRight"), key("Enter"), SETTLE, expect("N-04 a file is not entered", view=FIX, sel=files[0].path, notes=[]),
        # Esc, one layer at a time
        do("click", at="go:%d" % row[projects.path]), SETTLE, do("click", at="row:0"), do("wait", ms=50),
        do("click", at="row:0", button="right"), do("wait", ms=100), expect("menu", menu=True),
        key("Escape"), do("wait", ms=100), expect("N-05 the menu first", menu=False, view=projects.path, sel=projects.kids[0].path),
        key("F", CMD), do("text", text="site"), SETTLE, expect("typing", typing=True, active=True),
        key("Escape"), SETTLE, expect("N-05 then the conditions", active=False, typing=False, view=projects.path),
        key("Escape"), SETTLE, expect("N-05 then up", view=FIX, sel=projects.path, screen="session"),
        key("Escape"), do("wait", ms=100), expect("N-05 then home", screen="home"),
    ]

    vid = by["Movies/trip.mov"]
    S["find"] = here, [
        SETTLE, do("save", as_="before"),
        key("F", CMD), do("wait", ms=50), expect("F-01 focus", typing=True),
        do("text", text=".mov"), SETTLE, found("F-01 .mov", root, text=".mov"),
        expect("F-01 the folder stays", view=FIX), shot(b, "find-dim"),
        expect("F-04 dim: same layout", only=False, geometry="$before.geometry", chart_items="$before.chart_items", chart_total=root.size),
        do("click", at="mode:only"), SETTLE, expect("F-04 only: the matches are the whole", only=True, chart_total=sum(h.size for h in search(root, text=".mov")[0]), **{"!geometry": "$before.geometry"}),
        shot(b, "find-only"),
        do("click", at="mode:dim"), SETTLE, expect("F-04 back", geometry="$before.geometry"),
        key("ArrowDown"), do("wait", ms=50), expect("N-04 down leaves the field", typing=False, sel=vid.path),
        key("Enter"), SETTLE, expect("F-08 a file is shown where it is", view=movies.path, sel=vid.path, active=False, sel_row=0),
        key("OpenBracket", CMD), SETTLE, expect("N-01 back brings the conditions", view=FIX, text=".mov", sel=vid.path),
        do("click", at="clear"), SETTLE, expect("F-07 clear", active=False, view=FIX, sel=vid.path, rows=len(top), geometry="$before.geometry"),
        do("click", at="find"), do("text", text="NODE_mod"), SETTLE, found("F-01 a folder counts whole", root, text="node_mod"),
        do("click", at="row:0", n=2), SETTLE, expect("F-08 a folder is entered", view=by["Projects/site/node_modules"].path, active=False),
        key("OpenBracket", CMD), SETTLE, do("click", at="clear"), SETTLE,
        do("click", at="find"), do("text", text="cache"), SETTLE, found("F-01 cache", root, text="cache"),
        do("click", at="clear"), SETTLE,
        do("click", at="find"), do("text", text="cache .gz"), SETTLE, found("F-01 two words", root, text="cache .gz"),
        do("click", at="clear"), SETTLE,
        do("click", at="find"), do("text", text="备份"), SETTLE, found("F-01 Chinese", root, text="备份"),
        do("click", at="clear"), SETTLE,
        do("click", at="find"), do("text", text="zzz"), SETTLE, expect("F-07 nothing", matches=0, rows=0, total=0), shot(b, "find-nothing"),
        do("click", at="clear-empty"), SETTLE, expect("F-07 the button", active=False, rows=len(top)),
    ]

    S["filter"] = here, [
        SETTLE, do("save", as_="before"),
        do("click", at="size:1"), SETTLE, found("F-02 10 MB", root, least=10 * MB), shot(b, "filter-size"),
        do("click", at="size:2"), SETTLE, found("F-02 100 MB", root, least=100 * MB),
        do("click", at="size:3"), SETTLE, expect("F-02 1 GB", matches=0, min=1000 * MB),
        do("click", at="size:0"), SETTLE, expect("F-02 any", active=False, rows=len(top)),
        do("click", at="cat:0"), SETTLE, found("F-03 video", root, cats=(0,)),
        do("click", at="cat:2"), SETTLE, found("F-03 and audio", root, cats=(0, 2)),
        do("click", at="size:1"), SETTLE, found("F-03 with a size", root, cats=(0, 2), least=10 * MB), shot(b, "filter-type"),
        do("click", at="find"), do("text", text="t"), SETTLE, found("all three", root, text="t", cats=(0, 2), least=10 * MB),
        do("click", at="clear"), SETTLE, expect("F-07", active=False, geometry="$before.geometry"),
        do("expect", name="I-04 make-up", facets=search(root)[1], view_total=sum(search(root)[1])),
        do("click", at="color:type"), SETTLE, expect("I-03 by type", by_type=True, geometry="$before.geometry"), shot(b, "color-type"),
        do("click", at="color:position"), SETTLE, expect("I-03 by position", by_type=False),
        do("click", at="go:%d" % row[projects.path]), SETTLE, do("expect", name="I-04 of one folder", facets=search(projects)[1], view_total=projects.size),
        do("click", at="cat:8"), do("wait", ms=100), expect("I-04 small files are no condition", active=False),
        do("click", at="find"), do("text", text=".js"), SETTLE, found("F-01 inside the folder on screen", projects, text=".js"),
    ]

    S["collect"] = here, [
        SETTLE, do("click", at="row:0"), key("Backspace", CMD), do("wait", ms=100), expect("C-01 key", collected=[seq[0]]),
        shot(b, "collected"),
        key("Backspace", CMD), do("wait", ms=100), expect("C-01 again", collected=[]),
        key("Delete"), do("wait", ms=100), expect("C-01 delete key", collected=[seq[0]]),
        do("click", at="collect"), do("wait", ms=100), expect("C-01 button", collected=[]),
        do("drag", **{"from": "row:1", "to": "bin"}), do("wait", ms=900), expect("C-02 from the list", collected=[seq[1]]),
        do("drag", **{"from": "child:2", "to": "bin"}), do("wait", ms=900), expect("C-02 from the chart", collected=[seq[1], seq[2]]),
        do("click", at="row:1"), key("Backspace", CMD), do("click", at="row:2"), key("Backspace", CMD), do("wait", ms=50), expect("both out", collected=[]),
        do("click", at="find"), do("text", text=".mov"), SETTLE,
        do("click", at="node:Projects", button="right"), key("Escape"), do("wait", ms=100), key("Backspace", CMD), do("wait", ms=200), expect("C-03 collected whole", collected=[projects.path], sel=projects.path, sel_size=projects.size), shot(b, "collect-partial"),
        key("Backspace", CMD), do("click", at="clear"), SETTLE,
        do("click", at="row:%d" % row[files[0].path]), key("O", CMD), key("R", CMD + " shift"), key("C", CMD), do("wait", ms=100),
        expect("I-02 keys", notes=[["open", files[0].path], ["reveal", files[0].path], ["copy", files[0].path]], view=FIX),
        do("click", at="open"), do("click", at="reveal"), do("click", at="copy"), do("wait", ms=100),
        expect("I-02 buttons", notes=[[w, files[0].path] for w in ("open", "reveal", "copy")] * 2),
    ]

    S["treemap"] = here | {"NEODISK_NOTE": "treemap"}, [
        SETTLE, do("click", at="row:1"), do("save", as_="sun"), do("click", at="style:treemap"), SETTLE,
        expect("V-01 keeps all", chart="treemap", view=FIX, sel="$sun.sel", text="", collected=[]), shot(b, "treemap"),
        do("save", as_="map"),
        do("move", at="child:0.0"), do("wait", ms=100), expect("S-04", hover_chart=a.kids[0].path, view=FIX, sel="$sun.sel"),
        do("click", at="child:0.0"), do("wait", ms=100), expect("S-01", sel=a.kids[0].path, view=FIX),
        do("click", at="find"), do("text", text=".mov"), SETTLE, expect("F-04 dim", geometry="$map.geometry", chart="treemap"), shot(b, "treemap-dim"),
        do("click", at="mode:only"), SETTLE, expect("F-04 only", chart_total=sum(h.size for h in search(root, text=".mov")[0]), **{"!geometry": "$map.geometry"}),
        key("Digit1", CMD), SETTLE, expect("V-01 with conditions", chart="sunburst", text=".mov", only=True, view=FIX, sel=a.kids[0].path),
        do("click", at="mode:dim"), SETTLE, key("Digit2", CMD), SETTLE, do("click", at="clear"), SETTLE, expect("F-07", geometry="$map.geometry"),
        do("click", at="color:type"), SETTLE, shot(b, "treemap-type"),
        key("Escape"), do("wait", ms=100), expect("N-05 at the top: home", screen="home"),
    ]

    photos23 = by["Photos/2023"]
    S["list"] = here, [
        SETTLE, do("click", at="row:2"), do("save", as_="s"),
        do("click", at="sort:name"), do("wait", ms=100), expect("L-03 by name", first=min(top, key=lambda n: n.name.lower() if n.kind != "small_files" else "~").path if top[-1].kind != "small_files" else None, sel="$s.sel", geometry="$s.geometry"),
        do("click", at="sort:name"), do("wait", ms=100), expect("L-03 reversed", last=min(top, key=lambda n: n.name.lower()).path, sel="$s.sel"),
        do("click", at="sort:size"), do("wait", ms=100), expect("L-03 by size", first=seq[0], sel="$s.sel"),
        do("click", at="sort:size"), do("wait", ms=100), expect("L-03 smallest first", last=seq[0]),
        do("click", at="sort:size"), do("wait", ms=100),
        do("click", at="go:%d" % row[photos.path]), SETTLE, do("click", at="go:0"), SETTLE,
        key("End"), do("wait", ms=50), expect("L-01 end", sel=photos23.kids[-1].path, **{"!scroll": 0}),
        do("scroll", at="row:20", dy=3000), do("wait", ms=600), expect("L-01 wheel to the top", scroll=0, sel=photos23.kids[-1].path),
        do("click", at="row:3"), do("click", at="center"), SETTLE, expect("L-01 up: the row is there", view=photos.path, sel=photos23.path),
        do("click", at="center"), SETTLE,
        do("click", at="row:%d" % row[by["Empty"].path]), key("Enter"), SETTLE, do("state", name="L-04 empty"), shot(b, "empty"),
    ]

    # 10,000 rows, and the "smaller items" of a wide folder
    S["many"] = {"NEODISK_SYNTH": "300000"}, [
        SETTLE, do("shot", file=os.path.join(runner.WORK, "shots", b, "large.png")),
        do("click", at="find"), do("text", text="item-0"), SETTLE, expect("F-01 500 at most", rows=500, matches=10000), shot(b, "large-find"),
        do("click", at="clear"), SETTLE, do("click", at="find"), do("text", text="Many"), SETTLE, do("click", at="row:0", n=2), SETTLE,
        expect("L-01 all rows", view="/Synthetic/Many", rows=10000), do("save", as_="m"), shot(b, "large-many"),
        key("End"), do("wait", ms=50), expect("L-01 the last one", sel="$m.last", sel_row=9999),
        key("Home"), do("wait", ms=50), expect("L-01 the first one", sel="$m.first", scroll=0),
        do("drag", **{"from": "scrollbar", "to": "frac:0.3,0.99"}), do("wait", ms=100), expect("L-01 the bar", sel_row=0, **{"!scroll": 0}),
        do("click", at="sort:name"), do("wait", ms=100), expect("L-03 many", first="/Synthetic/Many/item-00000*", last="/Synthetic/Many/item-09999*"),
        do("click", at="sort:size"), do("wait", ms=100),
        do("click", at="group"), do("wait", ms=100), do("save", as_="g"), expect("S-06 selects the first one", view="/Synthetic/Many", sel_row="$g.group_skip", **{"!sel_row": None}),
        do("click", at="group", n=2), SETTLE, expect("S-06 double click", view="/Synthetic/Many", skip="$g.group_skip"),
        key("OpenBracket", CMD), SETTLE, expect("back out of the group", skip=0),
    ]

    # conditions while a (made-up) disk is being scanned
    S["scanning"] = {"MARKETING_DEMO": "1", "SQD_SCAN": "/"}, [
        do("wait", ms=1500), do("click", at="find"), do("text", text=".mov"), do("wait", ms=1200),
        expect("F-09 while scanning", scanning=True, active=True, **{"!matches": None}), shot(b, "scanning"),
        SCANNED, do("wait", ms=700), SETTLE, expect("F-09 done", scanning=False), do("save", as_="live"), shot(b, "demo-find"),
        do("click", at="clear"), SETTLE, do("click", at="find"), do("text", text=".mov"), SETTLE,
        expect("F-09 the same when asked again", matches="$live.matches", total="$live.total", unsearched="$live.unsearched"),
        do("click", at="clear"), SETTLE, shot(b, "demo"),
    ]

    S["looks"] = {"MARKETING_DEMO": "1", "SQD_SCAN": "/", "SQUIRRELDISK_LANG": "zh"}, [
        do("wait", ms=3000), SCANNED, do("click", at="row:0"), do("wait", ms=200), shot(b, "zh"),
        do("click", at="size:3"), SETTLE, do("click", at="cat:0"), SETTLE, shot(b, "zh-filter"),
        do("click", at="style:treemap"), SETTLE, shot(b, "zh-treemap"),
    ]
    S["narrow"] = {"SQD_SCAN": FIX, "SQD_WINDOW": "900x600"}, [
        SETTLE, do("click", at="row:0"), do("click", at="size:1"), SETTLE, shot(b, "narrow"), do("click", at="style:treemap"), SETTLE, shot(b, "narrow-treemap"),
    ]
    return S


def ui(name, only):
    build()
    ok = True
    summary = {}
    out = os.path.join(runner.WORK, "verify", name)
    os.makedirs(out, exist_ok=True)
    os.makedirs(os.path.join(runner.WORK, "shots", name), exist_ok=True)
    for title, (env, steps) in scripts(name).items():
        if only and title not in only:
            continue
        steps = [{("as" if k == "as_" else k): v for k, v in s.items()} for s in steps]
        script, result = os.path.join(out, title + ".script.json"), os.path.join(out, title + ".json")
        with open(script, "w") as f:
            json.dump(steps, f, ensure_ascii=False)
        if os.path.exists(result):
            os.remove(result)
        code = runner.drive(name, script, result, [f"{k}={v}" for k, v in env.items()])
        if code != 0 or not os.path.exists(result):
            print(f"[D] {title}: did not finish ({code})")
            summary[title], ok = "did not finish", False
            continue
        checks = json.load(open(result))["checks"]
        bad = [c for c in checks if not c["ok"]]
        ok &= not bad
        summary[title] = {"checks": len(checks), "failed": bad}
        print(f"[D] {title}: {len(checks) - len(bad)} of {len(checks)} checks hold")
        for c in bad:
            print("     ", c["name"], json.dumps(c["detail"], ensure_ascii=False)[:300])
    if not only:
        with open(os.path.join(out, "summary.json"), "w") as f:
            json.dump(summary, f, ensure_ascii=False, indent=1)
    return ok


if __name__ == "__main__":
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    which = sys.argv[2] if len(sys.argv) > 2 else "current"
    good = True
    if what in ("cli", "all"):
        good &= cli(which)
    if what in ("ui", "all"):
        good &= ui(which, sys.argv[3:])
    sys.exit(0 if good else 1)

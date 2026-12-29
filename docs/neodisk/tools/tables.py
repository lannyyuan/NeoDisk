#!/usr/bin/env python3
"""The tables of REPORT.md, in Chinese, from the raw data of perf.py.

    tables.py <nodes> <before> <after>

Judges each interaction by its budget in DESIGN.md section 8. A change is
only called one when the 95% interval of the difference leaves out 0.
"""
import json
import os
import statistics
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import perf  # noqa: E402

# name in the raw data, name in the report, which moment, budget in ms
ROWS = [
    ("hover chart", "悬停旭日图", "paint", 16.7),
    ("hover chart (treemap)", "悬停矩形图", "paint", 16.7),
    ("hover a row", "悬停列表行（1 万子项）", "paint", 16.7),
    ("select in chart", "单击选中，旭日图", "paint", 16.7),
    ("select in chart (treemap)", "单击选中，矩形图", "paint", 16.7),
    ("select a row", "单击选中列表行（1 万子项）", "paint", 16.7),
    ("arrow key", "方向键（1 万子项）", "paint", 16.7),
    ("scroll", "滚动列表（1 万子项）", "paint", 16.7),
    ("enter folder", "进入文件夹，旭日图", "paint", 33),
    ("back up", "返回上级，旭日图", "paint", 33),
    ("enter folder (treemap)", "进入文件夹，矩形图", "paint", 33),
    ("back up (treemap)", "返回上级，矩形图", "paint", 33),
    ("switch chart", "切换图表", "paint", 33),
    ("type a letter", "输入一个字母，结果完整", "done", 100),
    ("toggle a type", "切换类型，结果完整", "done", 100),
    ("pick a size", "切换大小档位，结果完整", "done", 100),
    ("toggle a type (only)", "切换类型（只看匹配），结果完整", "done", 100),
    ("pick a size (only)", "切换大小档位（只看匹配），结果完整", "done", 100),
    ("clear the conditions", "清除条件，结果完整", "done", 100),
]


def three(v):
    return " / ".join(perf.ms(x) for x in (perf.pick(v, .5), perf.pick(v, .95), max(v, default=0)))


def verdict(x, y, q):
    lo, hi = perf.interval(x, y, q)
    d = f"{(perf.pick(y, q) - perf.pick(x, q)) / 1000:+.1f}"
    return f"{d}（{lo / 1000:+.1f} 至 {hi / 1000:+.1f}）" if lo > 0 or hi < 0 else f"{d}，不显著"


def main():
    nodes, names = sys.argv[1], sys.argv[2:4]
    (a, idle_a, state_a), (b, idle_b, state_b) = (perf.load(nodes, n) for n in names)

    def values(d, name, key):
        return [s[key] for s in d[name]["samples"] if s[key] is not None]

    for title, moment in (("墙钟时间：输入到反馈提交（毫秒）", None), ("主线程处理器时间：输入到首个含反馈的帧提交（毫秒）", "cpu_paint")):
        print(f"\n**{title}**\n")
        print("| 交互 | 样本 前/后 | 优化前 p50 / p95 / 最慢 | 优化后 p50 / p95 / 最慢 | p50 变化 | p95 变化 |" + (" 预算 p95 | 优化后达标 |" if not moment else ""))
        print("|---|---|---|---|---|---|" + ("---|---|" if not moment else ""))
        for name, label, key, budget in ROWS:
            if name not in a or name not in b:
                continue
            x, y = values(a, name, moment or key), values(b, name, moment or key)
            row = [label, f"{len(x)} / {len(y)}", three(x), three(y), verdict(x, y, .5), verdict(x, y, .95)]
            if not moment:
                row += [f"{budget}", "是" if perf.pick(y, .95) / 1000 <= budget else "**否**"]
            print("| " + " | ".join(row) + " |")

    print("\n**每一帧的耗时（毫秒，含过渡动画的全部帧）**\n")
    print("| 交互 | 帧数 前/后 | 处理器 p50 / p95 / 最慢，前 | 处理器 p50 / p95 / 最慢，后 | 超过 16.7 ms 的帧，墙钟 前/后 | 同上，处理器 前/后 |")
    print("|---|---|---|---|---|---|")
    total = [[0, 0, 0], [0, 0, 0]]
    for name, label, _, _ in ROWS:
        if name not in a or name not in b:
            continue
        over = []
        for i, d in enumerate((a, b)):
            clock, cpu = d[name]["frames"], d[name]["cpu"]
            n = (len(clock), sum(v > perf.BUDGET for v in clock), sum(v > perf.BUDGET for v in cpu))
            total[i] = [p + q for p, q in zip(total[i], n)]
            over.append(n)
        print(f"| {label.replace('，结果完整', '')} | {over[0][0]} / {over[1][0]} | {three(a[name]['cpu'])} | {three(b[name]['cpu'])} | {over[0][1]} / {over[1][1]} | {over[0][2]} / {over[1][2]} |")
    print(f"| 合计 | {total[0][0]} / {total[1][0]} | | | {total[0][1]} / {total[1][1]} | {total[0][2]} / {total[1][2]} |")

    if idle_a:
        print("\n**静止 5 秒**\n\n| 场景 | 帧/秒 前/后 | 主线程占用（毫秒/秒）前/后 |\n|---|---|---|")
        for name, label in (("idle, sunburst", "旭日图"), ("idle, treemap", "矩形图")):
            r = []
            for d in (idle_a, idle_b):
                t = sum(i["ms"] for i in d[name]) / 1000
                r.append((sum(i["frames"] for i in d[name]) / t, sum(i["busy_us"] for i in d[name]) / 1000 / t))
            print(f"| {label} | {r[0][0]:.1f} / {r[1][0]:.1f} | {r[0][1]:.1f} / {r[1][1]:.1f} |")

    print("\n**每次运行前的机器状态，中位数 / 最高**\n\n| 版本 | 采用的运行 | 因机器繁忙作废 | 系统负载 | 固定工作量（毫秒） |\n|---|---|---|---|---|")
    for n in names:
        path = os.path.join(perf.folder(nodes, n), "conditions.jsonl")
        c = [json.loads(x) for x in open(path)] if os.path.exists(path) else []
        aside = sum(not x.get("kept", True) for x in c)
        c = [x for x in c if x.get("kept", True)]
        if c:
            print(f"| {n} | {len(c)} | {aside} | " + " | ".join(f"{statistics.median(x[k] for x in c):.1f} / {max(x[k] for x in c):.1f}" for k in ("load", "work_ms")) + " |")
    lost = [sum(s["ui"] is None for e in d.values() for s in e["samples"]) for d in (a, b)]
    same = [f for f in state_a if f in state_b]
    differ = [f for f in same if any(state_a[f][k] != state_b[f].get(k) and not (k == "geometry" and abs(state_a[f][k] - state_b[f][k]) < 1) for k in state_a[f])]
    print(f"\n没有得到可见反馈的输入：前 {lost[0]}，后 {lost[1]}。终态比较 {len(same)} 个，不同 {len(differ)} 个{'：' + '、'.join(differ) if differ else ''}。")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        print(__doc__)
        sys.exit(2)
    main()

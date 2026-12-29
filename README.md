<p align="center"><img src="screenshots/neodisk-icon.png" width="112" alt="NeoDisk icon"></p>

<h1 align="center">NeoDisk</h1>

<p align="center">See what's using your disk space, and clean it up safely.<br>The disk space explorer of ANA OS.</p>

<p align="center"><img src="screenshots/neodisk-sunburst.png" width="430" alt="Sunburst view"> <img src="screenshots/neodisk-treemap.png" width="430" alt="Treemap view"></p>

NeoDisk is based on [SquirrelDisk](https://github.com/adileo/squirreldisk) by Adileo Barone, AGPL-3.0. It is a modified version, first published on 30 December 2026 and based on SquirrelDisk 2.7.0. It is a separate project: please report NeoDisk problems here, not to SquirrelDisk. If you want the original program with ready-made downloads, get [SquirrelDisk](https://github.com/adileo/squirreldisk/releases).

## What is different

- One window for exploring: a sortable list beside the chart, with name, size and type filters that act on both.
- Sunburst or treemap, coloured by position or by file type, with back and forward history.
- One click enters a folder in the sunburst; you can also browse with the keyboard alone.
- Keeps to itself: no update checks, no sponsor content, no other automatic network access. On Linux this cannot be switched on.
- On Linux it draws only when something changes, so an idle window uses next to no CPU.
- Its own name, icon and settings folder, so it can live beside SquirrelDisk.

Deleting moves files to the trash by default. Deleting permanently is a separate choice that you confirm.

Network access happens only when you ask for it: scanning a server over SSH, or installing rclone for cloud storage.

## Build

There are no ready-made downloads yet. You need Rust 1.95.

```
cargo build --release --locked
target/release/NeoDisk
```

Arch Linux and ANA OS package:

```
sh packaging/linux/ana/build.sh
cd packaging/linux/ana && makepkg -f
```

## Command line

```
NeoDisk <folder>                  open the app and scan a folder
NeoDisk scan <folder>             print the largest items
NeoDisk scan <folder> --json      the same, for scripts
```

## 中文说明

NeoDisk 是 ANA OS 的磁盘空间查看工具，基于 Adileo Barone 的 SquirrelDisk 2.7.0 修改而来。列表和图表同屏联动，可按名称、大小、类型筛选。不自动更新，不显示赞助内容，不自动联网。删除默认进回收站。目前需要自己编译。

## License

GNU AGPL 3.0 only, see [LICENSE](LICENSE). SquirrelDisk © 2023–2026 Adileo Barone. The original README is kept in [README.squirreldisk.md](README.squirreldisk.md).

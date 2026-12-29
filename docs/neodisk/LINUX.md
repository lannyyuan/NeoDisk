# NeoDisk 在 Linux（ANA OS）上

## 联网代码在哪里

| 文件 | 做什么 | 在 Linux 版里 |
|---|---|---|
| src/update.rs | 向 GitHub 查新版本、下载自更新 | 关 |
| src/sponsor/wire.rs、mod.rs | 下载赞助目录和图片、上报展示次数 | 关 |
| src/rclone.rs `install` | 从 downloads.rclone.org 下载 rclone | 只在用户点“云存储”里的安装按钮时 |
| src/scan/remote.rs | ssh 到用户填的服务器；在**那台服务器上**从 GitHub 下载上游的扫描程序 | 只在用户主动扫描远程服务器时 |
| src/delete.rs | scp（远程移动） | 只在用户操作远程内容时 |

“关”由 src/isolation.rs 决定：Linux 上总是隔离模式（不查更新、不加载赞助、不监视文件、
启动时不找 rclone 和 ssh 主机），环境变量打不开。

命令行扫描没有关：`neodisk scan <目录> [--json]`（`NeoDisk` 同样可用）直接在本机只读扫描，用的是和窗口同一套扫描
代码（src/scan/local.rs），不联网。隔离模式关掉的只是两样：打开着的窗口用本机套接字（src/ipc.rs）把已扫好的结果
答给命令行，所以命令行总是自己重扫一遍；以及首次启动时把命令装进 PATH（这里由包来装）。后三行是用户点了才发生的联网，和 Mac 版一样保留。

删除：默认进回收站（`trash`），永久删除要确认；这部分代码与上游一致。

## 打包

    sh packaging/linux/ana/build.sh
    cd packaging/linux/ana && makepkg -f

选文件夹的弹窗：没有桌面 portal 时用 zenity。

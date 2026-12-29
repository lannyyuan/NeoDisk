#!/bin/sh
# NeoDisk R1: rustc wrapper used by build.py. cargo calls it as
#   rustc-msrv.sh <rustc> <args…>
#
# Three locked crates use library features that are stable since Rust 1.95. On
# an older stable compiler (this machine has 1.94.1) those crates, and only
# those, are compiled with the feature switched on:
#   epaint 0.36.2    Vec::push_mut
#   eframe 0.36.2    cfg_select!
#   sysinfo 0.39.6   cfg_select!
# Every other crate gets its normal command line. With Rust 1.95 or newer,
# build.py does not use this file at all.
rustc="$1"
shift
prev=""
for a in "$@"; do
    if [ "$prev" = "--crate-name" ]; then
        case "$a" in
            epaint) RUSTC_BOOTSTRAP=1 exec "$rustc" "$@" "-Zcrate-attr=feature(push_mut)" ;;
            eframe | sysinfo) RUSTC_BOOTSTRAP=1 exec "$rustc" "$@" "-Zcrate-attr=feature(cfg_select)" ;;
        esac
        break
    fi
    prev="$a"
done
exec "$rustc" "$@"

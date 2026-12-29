#!/bin/sh
# Builds the program that PKGBUILD packages. Needs rustc 1.95.
set -eu
cd "$(dirname "$0")/../../.."
exec cargo build --release --locked

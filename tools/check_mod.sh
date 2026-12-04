#!/usr/bin/env bash
# Type-check a native mod against the Horizon SDK without touching its Cargo.lock.
# The mod is copied to a scratch folder first: plain `cargo check` in the mod would rewrite
# the registry lock that `horizon-launcher native-lock` generated.
#
# Usage: tools/check_mod.sh <mod folder> <path to the extracted SDK api folder>
# Example: tools/check_mod.sh mods/chat_tools /path/to/sdk/api
set -euo pipefail
mod="$(cd "$1" && pwd)"
sdk="$(cd "$2" && pwd)"
name="$(basename "$mod")"
work="${TMPDIR:-/tmp}/horizon-check/$name"
rm -rf "$work"
mkdir -p "$work/.horizon/sdk"
cp -r "$mod/." "$work/"
rm -rf "$work/.horizon/sdk/api"
ln -s "$sdk" "$work/.horizon/sdk/api"
cd "$work"
CARGO_TARGET_DIR="${TMPDIR:-/tmp}/horizon-check/target" cargo +1.99.1 check "${@:3}"

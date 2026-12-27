#!/usr/bin/env bash
# Cached staged data only. Leave the live viewer package intact.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked -p gaia-cli
target=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import sys,json; print(json.load(sys.stdin)["target_directory"])')
gaia="$target/release/gaia"
work=$(mktemp -d "$target/bench.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
timed() { python3 scripts/terra-time.py "$gaia" "$@"; }
for n in 64 32 128; do
    echo "Cells per edge $n"
    d="$work/$n"
    timed bake --directory "$d" --cells "$n"
    if [[ $n == 64 ]]; then
        (cd "$d" && find . -type f -print0 | sort -z | xargs -0 sha256sum) > "$work/before"
        timed bake --directory "$d" --cells "$n"
        (cd "$d" && sha256sum --quiet --check "$work/before")
        timed bake --directory "$work/rebuild"
        diff -qr "$d" "$work/rebuild"
        sha256sum "$work/before"
        sha256sum "$d/index.json"
        echo "Verified in-place and fresh rebuild"
    fi
    "$gaia" validate --directory "$d"
    timed benchmark --directory "$d"
done
timed bake --provider osm --lat 21.3069 --lon -157.8583 --radius-km 2 --directory "$work/osm"
"$gaia" validate --directory "$work/osm"

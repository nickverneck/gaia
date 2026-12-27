#!/usr/bin/env bash
# Run after staging the NOAA, OSM and TerraBake inputs in raw/ (see README).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked -p gaia-cli
target=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
gaia="$target/release/gaia"
timer="$PWD/scripts/terra-time.py"
build() {
    local work="$1" out="$2"
    shift 2
    (cd "$work" && python3 "$timer" "$gaia" bake --directory "$out" --profile visibility)
    "$gaia" validate --directory "$out"
    python3 "$timer" uv run scripts/imagery.py --world "$out" "$@"
    uv run scripts/imagery.py --world "$out" "$@" --check
    python3 "$timer" uv run scripts/bc1.py "$out"
    python3 "$timer" python3 scripts/parents.py "$out"
    sha256sum "$out/index.json"
}
case "${1:-}" in
    honolulu) build "$PWD" "$PWD/assets/world" ;;
    southeast)
        work=$(realpath -m "${2:?Supply a separate directory outside Gaia}")
        uv run scripts/southeast.py "$work"
        build "$work" "$work/assets/world" --southeast
        if [[ ! -e assets/southeast && ! -L assets/southeast ]]; then
            ln -s "$work/assets/world" assets/southeast
        fi
        [[ "$(realpath assets/southeast)" == "$work/assets/world" ]] || {
            echo 'assets/southeast points to a different package. Leaving it unchanged.' >&2
            exit 1
        }
        ;;
    verify)
        scratch=$(mktemp -d "$target/replay.XXXXXXXX")
        trap 'rm -rf "$scratch"' EXIT
        build "$PWD" "$scratch/world"
        diff -qr --exclude=corrections assets/world "$scratch/world"
        echo "Honolulu replay byte-identical"
        if [[ -n ${2:-} ]]; then
            build "$(realpath "$2")" "$scratch/extended" --southeast
            diff -qr --exclude=corrections assets/southeast "$scratch/extended"
            echo "Southeast replay byte-identical"
        fi
        python3 scripts/phase2-check.py
        cargo run --release --locked -p gaia-core --example coast
        if [[ -n ${2:-} ]]; then
            "$target/release/examples/coast" assets/southeast
        fi
        uv run scripts/correction_check.py --gaia "$gaia"
        uv run scripts/data_check.py --package assets/world
        cargo run --locked --release -p gaia-okeanous --example harbor -- --benchmark
        ;;
    *) echo "Usage: $0 honolulu | southeast WORK | verify [WORK]" >&2; exit 2 ;;
esac

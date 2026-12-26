#!/usr/bin/env bash
# Build the unmodified upstream CLI and generate the 12 x 8 km coastal fixture.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
upstream=${TERRABAKE_DIR:-"$root/../../gaia-research/TerraBake"}
revision=1be785c9e9574dfe16b81ecef32e993bd97d7f7a
if ! test -e "$upstream"; then
    git init "$upstream"
    git -C "$upstream" fetch --depth 1 https://github.com/OldSlash/TerraBake.git "$revision"
    git -C "$upstream" checkout --detach FETCH_HEAD
fi
cd "$upstream"
[[ $(git rev-parse HEAD) == "$revision" ]] || { echo "Expected TerraBake $revision" >&2; exit 1; }
git diff --exit-code HEAD -- .
export CARGO_PROFILE_DEV_DEBUG=0 RUSTUP_TOOLCHAIN=1.100.1
export CARGO_TARGET_DIR=${TERRA_TARGET:-"$PWD/target"}
db="$PWD/.tools/duckdb"
mkdir -p "$db"
(
    cd "$db"
    test -f shared.tar.gz || curl -fSL --remove-on-error --retry 2 -o shared.tar.gz https://github.com/duckdb/duckdb/releases/download/v2.0.1/duckdb-shared-libs-linux-amd64.tar.gz
    echo 'e25502612fed533a243b61f23a2a574daad030e7e88906222a5f0ab30d06769e  shared.tar.gz' | sha256sum -c
    tar xzf shared.tar.gz libduckdb.so
)
export LIBRARY_PATH="$db${LIBRARY_PATH:+:$LIBRARY_PATH}"
export LD_LIBRARY_PATH="$db${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
cargo build --locked -j4
tool="$CARGO_TARGET_DIR/debug/terrabake"
area="$root/scripts/terra-areas"
release=2026-12-16.0
run() {
    python3 "$root/scripts/terra-time.py" "$tool" "$1" honolulu --areas-dir "$area" "${@:2}"
}
case "${1:-bake}" in
    test)
        for manifest in Cargo.toml reader/Cargo.toml glb/Cargo.toml; do
            cargo fetch --locked --manifest-path "$manifest" --target x86_64-pc-windows-msvc
        done
        cargo fetch --locked --target wasm32-wasip1
        # Upstream matches two Windows-specific error messages. Only adjust
        # expectations in a temporary source tree. Never patch the compiler.
        scratch=$(mktemp -d)
        trap 'rm -rf "$scratch"' EXIT
        git archive "$revision" | tar -x -C "$scratch"
        mkdir -p "$scratch/target" target reader/target glb/target
        sed -i 's/The system cannot find the path specified. (os error 3)/No such file or directory (os error 2)/g' "$scratch/devkit/tests/stops.rs"
        (cd "$scratch" && cargo test --workspace --locked -j4 --no-fail-fast)
        cargo test --locked --lib -j4 -- --ignored
        cargo test --manifest-path reader/Cargo.toml --locked -j4
        cargo test --manifest-path glb/Cargo.toml --locked -j4
        cargo build --workspace --locked -j4
        cargo build --manifest-path glb/Cargo.toml --locked -j4
        exit ;;
    bake|city|estimate|offline) ;;
    *) echo 'Use bake, city, estimate, offline or test.' >&2; exit 1 ;;
esac
if [[ ${1:-bake} != offline ]]; then
    estimate=$(run fetch --release "$release" --size-only)
    echo "$estimate"
    [[ ${1:-bake} != estimate ]] || exit 0
    python3 -c 'import json,sys
if json.load(sys.stdin)["total"]["bytes"] > 100_000_000:
    sys.exit("Overture estimate over 100 MB, check the source plan.")' <<<"$estimate"
    run fetch --release "$release"
    if [[ ${1:-bake} != city ]]; then run fetch-terrain; fi
fi
run bake --release "$release" --ids
if [[ ${1:-bake} != city ]]; then run bake-terrain; fi
echo "Output: $PWD/data/baked/honolulu"

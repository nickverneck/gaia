#!/usr/bin/env bash
# Test the separate compiler in upstream's Node WASI host.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "${TERRABAKE_DIR:-"$root/../../gaia-research/TerraBake"}"
[[ $(git rev-parse HEAD) == 1be785c9e9574dfe16b81ecef32e993bd97d7f7a ]]
export RUSTUP_TOOLCHAIN=1.100.1 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR=${TERRA_TARGET:-"$PWD/target"}
export LIBRARY_PATH="$PWD/.tools/duckdb${LIBRARY_PATH:+:$LIBRARY_PATH}"
export LD_LIBRARY_PATH="$PWD/.tools/duckdb${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
cargo build --workspace --locked -j4
w=$CARGO_TARGET_DIR/wasi
mkdir -p "$w" target
(
    cd "$w"
    test -f std.tar.xz || curl -fsSL https://static.rust-lang.org/dist/rust-std-1.100.1-wasm32-wasip1.tar.xz -o std.tar.xz
    echo 'e5510b89296c6a546228f5b7355226774cb25591109682249b649215e844760f  std.tar.xz' | sha256sum -c
    tar xf std.tar.xz
    test -f wasi.deb || curl -fsSL https://deb.debian.org/debian/pool/main/w/wasi-libc/wasi-libc_0.0~git20260819.2e6fb9d-1_all.deb -o wasi.deb
    echo '026af10a2b4835c5ddf967c81586efe738987e7fadd20d573cec3e8f0784ddae  wasi.deb' | sha256sum -c
    ar x wasi.deb
    tar xf data.tar.xz
)
export CFLAGS_wasm32_wasip1="-isystem $w/usr/include/wasm32-wasip1"
export CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS="--sysroot=$w/rust-std-1.100.1-wasm32-wasip1/rust-std-wasm32-wasip1 -Clink-arg=-zstack-size=16777216"
export CC_wasm32_wasip1=clang AR_wasm32_wasip1=llvm-ar
cargo build --locked --target wasm32-wasip1 --bin terrabake -j2 --target-dir "$w/target"
export TERRABAKE_EXE=$CARGO_TARGET_DIR/debug/terrabake
export TERRABAKE_DEV=$CARGO_TARGET_DIR/debug/terrabake-dev
export TERRABAKE_WASM=$w/target/wasm32-wasip1/debug/terrabake.wasm
node --test native/tests/browser.test.mjs

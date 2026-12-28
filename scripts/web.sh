#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
action=${1:-serve}
case "$action" in
  test) exec node web/test.mjs ;;
  build|serve) ;;
  *) echo "Usage: $0 [build|serve|test]" >&2; exit 2 ;;
esac
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-5}
target=wasm32-unknown-unknown
flags=()
export PROFILE=debug
if [[ -n ${RELEASE:-} ]]; then flags=(--release); PROFILE=release; fi
if [[ ${GAIA_SHARED_LAYOUT:-1} == 0 ]]; then flags+=(--no-default-features); fi
cargo build --locked -p gaia-bevy --target "$target" "${flags[@]}"
mkdir -p web/pkg/xr
python3 - <<'PY'
import json, os, pathlib, shutil, subprocess
metadata=json.loads(subprocess.check_output(["cargo","metadata","--locked","--format-version","1","--filter-platform","wasm32-unknown-unknown"]))
pkg=next(p for p in metadata["packages"] if p["name"]=="bevy_wxr")
root=pathlib.Path(pkg["manifest_path"]).parent
for name in ["runtime.js","blit.js"]:
    shutil.copyfile(root/"web"/name,"web/pkg/xr/"+name)
shutil.copyfile(root.parents[1]/"LICENSE-MIT","web/pkg/xr/LICENSE-MIT")
subprocess.run(["wasm-bindgen","--target","web","--out-dir","web/pkg","--out-name","gaia_bevy",pathlib.Path(metadata["target_directory"])/"wasm32-unknown-unknown"/os.environ["PROFILE"]/"gaia-bevy.wasm"],check=True)
PY
if [[ ! -e web/assets ]]; then ln -s ../assets web/assets; fi
if [[ $action == serve ]]; then
  bind=${HOST:-127.0.0.1}
  tls=()
  if [[ -n ${CERT:-} ]]; then
    tls=(--tls-cert "$CERT" --tls-key "${KEY:?provide KEY}")
  elif [[ "$bind" != 127.0.0.1 && "$bind" != localhost ]]; then
    echo 'Configure trusted CERT and KEY files for non-loopback WebXR' >&2
    exit 1
  fi
  exec python3 -m http.server "${PORT:-8086}" --directory web --bind "$bind" "${tls[@]}"
fi

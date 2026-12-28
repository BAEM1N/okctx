#!/bin/sh
set -eu
caller=$PWD
cd "$(dirname "$0")"
bin=${OKCTX_BIN_DIR:-"$HOME/.local/bin"}
for arg in "$@"; do
  if [ "$arg" = "--plan" ]; then
    preview=${OKCTX_BINARY:-"${CARGO_TARGET_DIR:-target}/release/okctx"}
    if [ ! -x "$preview" ]; then
      echo "Preview needs a built binary. Read SETUP.md first or run cargo build --release --locked." >&2
      exit 2
    fi
    case "$preview" in /*) ;; *) preview="$PWD/$preview" ;; esac
    cd "$caller"
    exec "$preview" setup "$@"
  fi
done
mkdir -p "$bin"
case "$bin" in /*) ;; *) bin="$PWD/$bin" ;; esac
if [ -z "${OKCTX_BINARY:-}" ]; then
  cargo build --release --locked
  OKCTX_BINARY="${CARGO_TARGET_DIR:-target}/release/okctx"
fi
install -m 755 "$OKCTX_BINARY" "$bin/okctx"
install -m 755 install-models.sh "$bin/install-models.sh"
if ! command -v rg >/dev/null; then echo "rg unavailable: using Rust literal search." >&2; fi
if [ "${OKCTX_SKIP_RUNTIME:-0}" != 1 ]; then
  ext=so
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) platform=linux-x64; digest=bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503;;
    Linux-aarch64|Linux-arm64) platform=linux-aarch64; digest=81a46251dd90da4122f4b9ceb4433f836fbc79ee1eddffca7c09033af81a1939;;
    Darwin-arm64) platform=osx-arm64; ext=dylib; digest=8ddca23f532b9d4fbb279ba9b08dab6c0ac94fdc9aec2eb44a1db7049216c043;;
    *) platform='';echo "Install an ONNX Runtime CPU library manually for this architecture to enable embeddings." >&2;;
  esac
  if [ -n "$platform" ]; then
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    pkg=onnxruntime-$platform-1.32.0
    curl -fsSL --retry 2 "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/$pkg.tgz" -o "$tmp/ort.tgz"
    if command -v sha256sum >/dev/null; then actual=$(sha256sum "$tmp/ort.tgz" | cut -d' ' -f1)
    else actual=$(shasum -a 256 "$tmp/ort.tgz" | cut -d' ' -f1); fi
    [ "$digest" = "$actual" ] || { echo "Runtime checksum mismatch" >&2; exit 1; }
    tar -xzf "$tmp/ort.tgz" -C "$tmp"
    mkdir -p "$bin/okctx-runtime"
    install -m 755 "$tmp/$pkg/lib/libonnxruntime.$ext" "$bin/okctx-runtime/libonnxruntime.$ext"
    for file in LICENSE ThirdPartyNotices.txt; do
      if [ -f "$tmp/$pkg/$file" ]; then cp "$tmp/$pkg/$file" "$bin/okctx-runtime/"; fi
    done
  fi
fi
cd "$caller"
"$bin/okctx" setup "$@"
echo "Installed $bin/okctx. Add $bin to PATH if needed."

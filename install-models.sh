#!/bin/sh
set -eu
case "${1:-gemma}" in
  gemma|qwen|both) model=${1:-gemma} ;;
  *) echo "usage: install-models.sh [gemma|qwen|both]" >&2; exit 2;;
esac
base=${OKCTX_MODELS:-"$HOME/.okctx/models"}
verify() {
  if command -v sha256sum >/dev/null; then digest=$(sha256sum "$1" | cut -d' ' -f1)
  else digest=$(shasum -a 256 "$1" | cut -d' ' -f1); fi
  [ "$digest" = "$2" ] || { echo "Checksum mismatch: $1" >&2; exit 1; }
}
fetch() {
  dest="$base/$name/${1##*/}"
  if [ -f "$dest" ]; then verify "$dest" "$2"; return; fi
  tmp=$(mktemp "$dest.XXXXXX")
  trap 'rm -f "$tmp"' EXIT
  curl -fsSL --retry 2 "https://huggingface.co/onnx-community/$repo/$1" -o "$tmp"
  verify "$tmp" "$2"
  mv "$tmp" "$dest"
  trap - EXIT
}
for name in gemma qwen; do
  [ "$model" = both ] || [ "$model" = "$name" ] || continue
  mkdir -p "$base/$name"
  if [ "$name" = gemma ]; then
    repo=embeddinggemma-2-ONNX/resolve/daa72c51243991dfcaf9f9137d2c573d8f7790c0
    fetch tokenizer.json 4d777ef5bdc1aa36227abdfb77c3e49e7b9c892d16e1b6bda41c393504828be4
    fetch onnx/model_quantized.onnx d06edd601f851c633a2519304cbeb8dc6170d7ceb61b436625c17fb9b6e74953
    fetch onnx/model_quantized.onnx_data 278a7ff1248c3618e4bd11a607fc54f7bdc7778854230f3956d3f86bd9db4f3b
  else
    repo=Qwen3-Embedding-0.6B-ONNX/resolve/c25a394dd583836952667c12f008335071b3f43d
    fetch tokenizer.json def76fb086971c7867b829c23a26261e38d9d74e02139253b38aeb9df8b4b50a
    fetch onnx/model_quantized.onnx 87cd124e0ef1fd1f223ebc283efccbaeac386d0b08344701c46975d0657b591f
  fi
done

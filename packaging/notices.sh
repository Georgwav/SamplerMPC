#!/bin/sh
# Writes NOTICES.txt to $1: every library inside with its licence, as bundle.sh does for the Mac.
set -e
out=${1:?usage: notices.sh <file>}
cd "$(dirname "$0")/.."
# Windows runners may only have "python".
python=python3
"$python" -c '' 2>/dev/null || python=python
cargo metadata --format-version 1 --locked |
  "$python" -c 'import json,sys
for p in sorted(json.load(sys.stdin)["packages"], key=lambda p: p["name"]):
    print(p["name"], p["version"], "-", p.get("license") or "see source", "-", p.get("repository") or "")' \
  > "$out"
cat >> "$out" <<'NOTE'
ONNX Runtime - MIT - https://github.com/microsoft/onnxruntime
Hybrid Transformer Demucs, by Meta - MIT - https://github.com/facebookresearch/demucs
  The splitter's network is built from its design. Its trained weights are fetched from
  the authors' own address on the first split and are not part of this app.
NOTE
cat assets/fonts/*-OFL.txt >> "$out"

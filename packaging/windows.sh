#!/bin/sh
# Builds target/SamplerMPC-windows-x64.zip: SamplerMPC.exe, the libraries it loads, the licences.
# Runs in Git Bash. BIN=path/to/samplermpc.exe packs that file instead of building one.
set -e
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-target}
name=SamplerMPC-windows-x64
unix() { if command -v cygpath >/dev/null; then cygpath -u "$1"; else echo "$1"; fi; }

if [ -z "$BIN" ]; then
  cargo build --release --locked
  BIN=$target/release/samplermpc.exe
fi

stage=$target/$name
rm -rf "$stage" && mkdir -p "$stage"
cp "$BIN" "$stage/SamplerMPC.exe"
cp LICENSE "$stage/LICENSE.txt"
sh packaging/notices.sh "$stage/NOTICES.txt"

# ONNX Runtime: the prebuilt one ort downloads is linked in, but any DLL that comes with it
# (DirectML, or onnxruntime.dll when linked dynamically) has to sit beside the .exe.
if [ -n "$ORT_LIB_LOCATION" ]; then
  dlls=$(unix "$ORT_LIB_LOCATION")
elif [ -n "$ORT_CACHE_DIR" ]; then
  dlls=$(unix "$ORT_CACHE_DIR")/dfbin/x86_64-pc-windows-msvc
else
  dlls=$(unix "${LOCALAPPDATA:-}")/ort.pyke.io/dfbin/x86_64-pc-windows-msvc
fi
shipped=
if [ -d "$dlls" ]; then
  find "$dlls" -maxdepth 3 -iname '*.dll' -exec cp {} "$stage/" \;
  shipped=$(cd "$stage" && find . -maxdepth 1 -iname '*.dll' -exec basename {} \; | sort | tr '\n' ' ')
  shipped=${shipped:+ ${shipped% }}
fi
if [ -n "$shipped" ]; then
  echo "Beside SamplerMPC.exe:$shipped - from the ONNX Runtime build (https://github.com/microsoft/onnxruntime), each under its own licence" >> "$stage/NOTICES.txt"
fi
echo "Libraries shipped:${shipped:- none}"

rm -f "$target/$name.zip"
if command -v 7z >/dev/null; then
  (cd "$stage" && 7z a -tzip -bso0 "../$name.zip" ./*)
else
  powershell -NoProfile -Command "Compress-Archive -Path '$stage/*' -DestinationPath '$target/$name.zip'"
fi
rm -rf "$stage"
echo "$target/$name.zip"

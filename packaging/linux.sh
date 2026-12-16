#!/bin/sh
# Builds target/SamplerMPC-linux-x86_64.tar.gz: the program, its menu entry and icon, the licences.
# BIN=path/to/samplermpc packs that file instead of building one.
set -e
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-target}
name=SamplerMPC-linux-x86_64
id=com.georgwav.samplermpc

if [ -z "$BIN" ]; then
  # An ONNX Runtime linked as a library (ORT_PREFER_DYNAMIC_LINK) is looked for beside the program.
  if [ -n "$ORT_PREFER_DYNAMIC_LINK" ]; then
    # shellcheck disable=SC2016 # $ORIGIN is for the linker, not the shell.
    RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-Wl,-rpath,\$ORIGIN"
    export RUSTFLAGS
  fi
  cargo build --release --locked
  BIN=$target/release/samplermpc
fi

stage=$target/$name
rm -rf "$stage" && mkdir -p "$stage"
cp "$BIN" "$stage/samplermpc"
cp packaging/linux/$id.desktop packaging/linux/INSTALL.txt LICENSE "$stage/"
cp assets/icon/SamplerMPC-256.png "$stage/$id.png"
sh packaging/notices.sh "$stage/NOTICES.txt"

# A dynamically linked ONNX Runtime goes beside the program.
lib=$(ldd "$stage/samplermpc" 2>/dev/null | awk '/libonnxruntime/ { print $3 }')
if [ -n "$lib" ] && [ -f "$lib" ]; then
  cp -L "$lib" "$stage/"
  for more in "$(dirname "$lib")"/libonnxruntime_providers_shared.so*; do
    [ -f "$more" ] && cp -L "$more" "$stage/"
  done
fi

# Everything it needs is either in the folder or on any desktop.
missing=$(env -u LD_LIBRARY_PATH ldd "$stage/samplermpc" 2>/dev/null | grep 'not found' || true)
if [ -n "$missing" ]; then
  echo "$name/samplermpc is missing libraries:" >&2
  echo "$missing" >&2
  exit 1
fi

rm -f "$target/$name.tar.gz"
tar -C "$target" -czf "$target/$name.tar.gz" "$name"
rm -rf "$stage"
echo "$target/$name.tar.gz"

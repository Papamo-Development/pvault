#!/bin/sh
set -eu
cd "$(dirname "$0")"
out=${1:?Provide the absolute path to the website public/psms-inbox/wasm directory}
toolchain=${RUST_TOOLCHAIN:-nightly-2026-11-26}
export PATH="$(dirname "$(rustup which --toolchain "$toolchain" rustc)"):$HOME/.cargo/bin:$PATH"
rustup run "$toolchain" cargo build --locked --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir "$out" --no-typescript target/wasm32-unknown-unknown/release/pvault_web.wasm

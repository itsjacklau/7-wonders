#!/bin/zsh
# In the download this file is beside the program. In the source code Rust builds it first.
cd "${0:A:h}"
[[ -x seven-wonders ]] && exec ./seven-wonders --lan --open
cd ../..
export PATH="$HOME/.cargo/bin:/usr/local/bin:/opt/homebrew/bin:$PATH"
exec cargo run --release --manifest-path rust/Cargo.toml -- --lan --open

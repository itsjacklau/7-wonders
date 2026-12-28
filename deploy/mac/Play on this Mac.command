#!/bin/zsh
# In the download this file is beside the program. In the source code Rust builds it first.
cd "${0:A:h}"
if curl -fsS http://127.0.0.1:4173/ | grep -q '<title>7 Wonders'; then
    exec open http://127.0.0.1:4173/
fi
[[ -x seven-wonders ]] && exec ./seven-wonders --open
cd ../..
export PATH="$HOME/.cargo/bin:/usr/local/bin:/opt/homebrew/bin:$PATH"
exec cargo run --release --manifest-path rust/Cargo.toml -- --open

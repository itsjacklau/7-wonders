#!/bin/zsh
# In the download this file is beside the program. In the source code Python runs the game.
cd "${0:A:h}"
if curl -fsS http://127.0.0.1:4173/ | grep -q '<title>7 Wonders'; then
    exec open http://127.0.0.1:4173/
fi
[[ -x seven-wonders ]] && exec ./seven-wonders --open
cd ../..
export PATH="/usr/local/bin:/opt/homebrew/bin:$PATH"
exec python3 -m seven_wonders --open

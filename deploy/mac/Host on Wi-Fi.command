#!/bin/zsh
# In the download this file is beside the program. In the source code Python runs the game.
cd "${0:A:h}"
[[ -x seven-wonders ]] && exec ./seven-wonders --lan --open
cd ../..
export PATH="/usr/local/bin:/opt/homebrew/bin:$PATH"
exec python3 -m seven_wonders --lan --open

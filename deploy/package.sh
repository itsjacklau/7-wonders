#!/bin/sh
# Pack the program with the site, for people who only want to play: deploy/package.sh PROGRAM NAME
# makes NAME.tar.gz with one folder, 7-wonders. .github/workflows/image.yml adds the files to each release.
set -eu
top=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/7-wonders"
cp "$1" "$work/7-wonders/seven-wonders"
cp -R "$top/web" "$top/THIRD_PARTY_NOTICES.md" "$work/7-wonders/"
if [ -f "$top/LICENSE" ]; then cp "$top/LICENSE" "$work/7-wonders/"; fi
case "$2" in *mac*) cp "$top"/deploy/mac/*.command "$work/7-wonders/" ;; esac
COPYFILE_DISABLE=1 tar -C "$work" -czf "$2.tar.gz" 7-wonders

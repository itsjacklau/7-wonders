#!/bin/sh
# Pack the program with the site, for people who only want to play: deploy/package.sh PROGRAM NAME
# makes NAME.tar.gz, or NAME.zip for Windows, with one folder, 7-wonders. .github/workflows/image.yml adds the files to
# each release.
set -eu
top=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/7-wonders"
cp -R "$top/web" "$top/THIRD_PARTY_NOTICES.md" "$work/7-wonders/"
if [ -f "$top/LICENSE" ]; then cp "$top/LICENSE" "$work/7-wonders/"; fi
case "$2" in
*windows*)
    cp "$1" "$work/7-wonders/seven-wonders.exe"
    for file in "$top"/deploy/windows/*.cmd; do
        awk '{ printf "%s\r\n", $0 }' "$file" >"$work/7-wonders/$(basename "$file")"
    done
    rm -f "$2.zip"
    out=$(pwd)
    (cd "$work" && zip -qr "$out/$2.zip" 7-wonders)
    exit
    ;;
*mac*) cp "$top"/deploy/mac/*.command "$work/7-wonders/" ;;
esac
cp "$1" "$work/7-wonders/seven-wonders"
COPYFILE_DISABLE=1 tar -C "$work" -czf "$2.tar.gz" 7-wonders

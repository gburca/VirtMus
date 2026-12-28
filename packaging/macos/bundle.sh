#!/bin/sh
# Make VirtMus.app from a compiled program: bundle.sh PROGRAM APP
set -e
here=$(cd "$(dirname "$0")" && pwd)
program=$1 app=$2
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../../Cargo.toml" | head -1)

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp -f "$program" "$app/Contents/MacOS/virtmus"
# macOS wants plain numbers: 5.0.0-alpha.1 becomes 5.0.0.
sed -e "s/@SHORT@/${version%%-*}/" -e "s/@VERSION@/$version/" "$here/Info.plist" > "$app/Contents/Info.plist"

icons=$(mktemp -d)/VirtMus.iconset
mkdir "$icons"
for size in 16 32 128 256 512; do
    sips -z $size $size "$here/../icon.png" --out "$icons/icon_${size}x$size.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$here/../icon.png" --out "$icons/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/VirtMus.icns"
rm -r "$(dirname "$icons")"

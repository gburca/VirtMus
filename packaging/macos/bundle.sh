#!/bin/sh
# Make VirtMus.app from a compiled program: bundle.sh PROGRAM APP
set -e
here=$(cd "$(dirname "$0")" && pwd)
program=$1 app=$2
version=$("$here/../version.sh")

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp -f "$program" "$app/Contents/MacOS/virtmus"
# macOS wants plain numbers: 5.0-alpha.1 becomes 5.0.
sed -e "s/@SHORT@/${version%%-*}/" -e "s/@VERSION@/$version/" \
    "$here/Info.plist" > "$app/Contents/Info.plist"

icons=$(mktemp -d)/VirtMus.iconset
mkdir "$icons"
for size in 16 32 128 256 512; do
    double=$((size * 2))
    name=$icons/icon_${size}x$size
    sips -z $size $size "$here/../icon.png" --out "$name.png" >/dev/null
    sips -z $double $double "$here/../icon.png" --out "$name@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/VirtMus.icns"
rm -r "$(dirname "$icons")"

#!/bin/sh
# Make the disk image for both kinds of Mac: dmg.sh LICENSES.html OUTPUT.dmg
set -e
cd "$(dirname "$0")/../.."
licenses=$1 output=$2
target=${CARGO_TARGET_DIR:-target}
export MACOSX_DEPLOYMENT_TARGET=11.0
for arch in aarch64 x86_64; do
    cargo build --release --locked -p virtmus --target $arch-apple-darwin
done

disk=$(mktemp -d)
lipo -create "$target"/*-apple-darwin/release/virtmus -output "$disk/virtmus"
strip -x "$disk/virtmus"
packaging/macos/bundle.sh "$disk/virtmus" "$disk/VirtMus.app"
rm "$disk/virtmus"
cp LICENSE.txt "$licenses" "$disk/VirtMus.app/Contents/Resources/"
# Not from a registered developer, but Macs with Apple chips only start signed
# programs.
codesign --force --sign - "$disk/VirtMus.app"
codesign --verify --strict "$disk/VirtMus.app"
ln -s /Applications "$disk/Applications"
# This fails now and then with "Resource busy", while macOS scans the new files
# for viruses.
tries=5
until hdiutil create -ov -volname VirtMus -srcfolder "$disk" -format UDZO \
    "$output"
do
    tries=$((tries - 1))
    [ $tries -gt 0 ] || exit 1
    sleep 10
done
rm -r "$disk"

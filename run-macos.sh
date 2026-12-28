#!/bin/sh
# Build VirtMus and start it as a macOS app. Takes the same options as the program itself.
#
# macOS may refuse to give the keyboard to a bare program started from a terminal, tmux or ssh:
# it can fill the screen but never receives a key. Apps started with `open` don't have that problem.
set -e
here=$(cd "$(dirname "$0")" && pwd)
(cd "$here" && cargo build --release -p virtmus)

app="$here/target/release/VirtMus.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp -f "$here/target/release/virtmus" "$app/Contents/MacOS/virtmus"
sips -s format icns -z 128 128 "$here/app/ui/icons/virtmus-48.png" --out "$app/Contents/Resources/VirtMus.icns" >/dev/null
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
    <key>CFBundleExecutable</key><string>virtmus</string>
    <key>CFBundleIdentifier</key><string>com.ebixio.virtmus</string>
    <key>CFBundleIconFile</key><string>VirtMus</string>
    <key>CFBundleName</key><string>VirtMus</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

# Apps start in /, so make the paths of existing files absolute.
n=$#
while [ "$n" -gt 0 ]; do
    a=$1; shift; n=$((n - 1))
    case $a in /*|-*) ;; *) [ ! -e "$a" ] || a="$PWD/$a" ;; esac
    set -- "$@" "$a"
done

# Show messages and --bench results in this terminal.
if out=$(tty); then
    exec open -n --stdout "$out" --stderr "$out" "$app" --args "$@"
fi
exec open -n "$app" --args "$@"

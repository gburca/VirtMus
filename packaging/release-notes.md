VirtMus shows sheet music and turns the pages.

So far it has been used mostly on macOS. The Windows and Linux packages pass automatic tests, but have had
little real use, so please [report](https://github.com/gburca/VirtMus/issues) what doesn't work.

> [!IMPORTANT]
> **On a Mac, VirtMus won't open until you allow it.** See "macOS: how to open VirtMus the first time" below.

| System | File |
|---|---|
| macOS 11 or later, Apple and Intel | `macos.dmg` |
| Windows 10 or later | `windows-x64-setup.exe`, or the `.zip` to run it without installing |
| Debian 12, Ubuntu 22.04, Mint 21 or later | `linux-x64.deb` |
| Fedora and openSUSE | `linux-x64.rpm` |
| Other Linux systems | `linux-x64.tar.gz` |

The `arm64` files are for Linux on ARM, such as a 64-bit Raspberry Pi.

## macOS: how to open VirtMus the first time

macOS blocks VirtMus the first time, because it doesn't come from a registered Apple developer. You only
have to allow it once for each version:

1. Open the `.dmg` and drag VirtMus to *Applications*.
2. Open VirtMus. macOS says that it can't check it: click **Done**, not *Move to Trash*.
3. Open **System Settings > Privacy & Security** and scroll down to *Security*.
4. Next to the message about VirtMus, click **Open Anyway**, and confirm with your password.

The button is there for about an hour after step 2. If it's gone, open VirtMus again. On macOS 14 or older
you can also hold Control while clicking VirtMus in *Applications*, and choose *Open* twice.

If you prefer the Terminal, this does the same as steps 2 to 4:

    xattr -dr com.apple.quarantine /Applications/VirtMus.app

Only do this for a copy from <https://github.com/gburca/VirtMus/releases>.

## Windows

Windows may show "Windows protected your PC". Click *More info*, then *Run anyway*.

## New versions

VirtMus looks for a new version on GitHub once a day and tells you when there is one. You can turn that off
in *Tools > Options*, or look right away with *Help > Check for New Version*.

## Coming from VirtMus 4

Version 5 is rewritten from scratch and opens the songs and playlists of the older Java versions. Make a
copy of your music folder first, then choose the folder in *File > Open Music Folder* and run
*Tools > Repair Library*. The
[readme](https://github.com/gburca/VirtMus#coming-from-the-java-version) has the details.

As before, type a name in the playlists to find a song. The
[change log](https://github.com/gburca/VirtMus/wiki/ChangeLog) lists what is new, and what is missing.

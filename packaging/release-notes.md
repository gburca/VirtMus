VirtMus shows sheet music and turns the pages.

New in version 5.02:

- **Play along:** a song can have a recording, which turns the pages as it plays. VirtMus notes when you turn
  them the first time.
- **MIDI:** the pedals, keys and buttons of a MIDI instrument can turn the pages.
- **Another display:** the music has a window of its own, which can be on another display, such as a TV
  connected to a laptop.
- **Portrait displays:** the next page can replace the current one in two steps, so you can look ahead without
  scrolling.
- **Chords:** texts on a page can have raised and lowered parts, such as G⁷.
- **Sample music:** nine piano pieces to try VirtMus with, offered on the first start and in
  *Help > Add Sample Music*. *Help > Remove Sample Music* and the Windows uninstaller delete them again, except
  those you changed or use in your own songs and playlists.
- **Windows installer:** it shows the privacy policy, and can turn off the search for new versions and the usage
  statistics.
- **Windows paths** no longer start with `\\?\`.
- Songs and playlists say which version of VirtMus saved them. It was always 4.30.

VirtMus 5.0 doesn't know about recordings. If you save a song with it, the recording and its page turns are
lost, so update all your computers.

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

[Code signing policy](https://virtmus.com/CodeSigningPolicy/) ·
[Privacy policy](https://virtmus.com/PrivacyPolicy/)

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

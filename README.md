# VirtMus

[![Latest release](https://img.shields.io/github/v/release/gburca/VirtMus?display_name=release&label=download)](https://github.com/gburca/VirtMus/releases/latest)
[![Downloads since 2007](https://img.shields.io/sourceforge/dt/virtmus?label=downloads%20since%202007)](https://github.com/gburca/VirtMus/releases/latest)
[![Packages](https://github.com/gburca/VirtMus/actions/workflows/release.yml/badge.svg)](https://github.com/gburca/VirtMus/actions/workflows/release.yml)

**A free music stand for Windows, macOS and Linux.** VirtMus (virtual music) shows your sheet music and
turns the pages without taking your hands (or feet) off the instrument.

[**Download**](https://github.com/gburca/VirtMus/releases/latest) · [Website and manual](https://virtmus.com/) ·
[Screenshots](https://virtmus.com/ScreenShots/)

![Three pages of a Chopin étude in VirtMus, with highlights and notes](https://raw.githubusercontent.com/wiki/gburca/VirtMus/img/Live.png)

- **Turn pages your way:** with a USB or Bluetooth pedal, a pedal or key of a MIDI instrument, or the keyboard.
- **Play along with a recording** that turns the pages at the right time.
- **Use your own music:** PDFs, scans and photos. They stay on your computer.
- **Write on the pages:** draw, highlight, and add notes and chords.
- **Be ready for the concert:** sort your music into songs, playlists and tags.
- **See more music:** several pages side by side, on a second display or a display on its side.

There are no ads and no account, and it comes with nine piano pieces to try.

![The main window, with playlists, a page and its annotations](https://raw.githubusercontent.com/wiki/gburca/VirtMus/img/Main.png)

## Install

Get the package for your system from <https://github.com/gburca/VirtMus/releases>:

| System | File |
|---|---|
| macOS 11 or later | `macos.dmg` |
| Windows 10 or later | `windows-x64-setup.exe`, or the `.zip` to run it without installing |
| Debian, Ubuntu, Mint | `.deb` |
| Fedora, openSUSE | `.rpm` |
| other Linux systems | `.tar.gz` |

**Windows** may show "Windows protected your PC". Click *More info*, then *Run anyway*.

### macOS: how to open VirtMus the first time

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

### First steps

The first time, VirtMus offers some sample music: nine piano pieces and four playlists. It goes into a new
`VirtMus` folder in your Documents. Press F5 to show the selected song, or F6 to play along with its
recording. *Help > Add Sample Music* adds it later, and *Help > Remove Sample Music* deletes what you
haven't changed or used in your own songs and playlists. All of it is in the public domain; its
[README.txt](app/samples/README.txt) says where it comes from.

Choose the folders with your playlists and songs in *File > Open Music Folder*. If you have used
VirtMus 4 or older, see [Coming from the Java version](#coming-from-the-java-version).

Type a name in the playlists or tags to jump to it. Up and Down go to other matches, Esc ends the search.

## Performing

Select a playlist, song or page and press F5 (*Go Live*). A playlist plays all its songs as one strip.

| Input | Action |
|---|---|
| any key, left click or tap | forward |
| Page Up, Left, Up, other mouse buttons | back |
| 1, Home, F5 | first page |
| Esc, or move the mouse and click *Leave* | leave |

The red lines separate pages. What is at the blue marks moves to the edge at the next turn.
*Tools > Options* has the scroll amount and direction, and the orientation of the screen.
When scrolling vertically by less than 100% on a portrait screen, the next page can also replace the current
one in two steps. A torn edge shows where one page ends and the other starts.

### On another display

*Tools > Options > Show music on* chooses the display to perform on, for example a tablet or a TV that is
connected to a laptop. If it isn't connected, the music is shown on the display VirtMus is on.

The music has a window of its own. Meanwhile, the main window shows the song and page, and has buttons to turn
pages and to leave. Keys and pedals work in both.

### MIDI pedals and keys

*Tools > Options* can also turn pages with a pedal, key or button of a MIDI instrument. Press *Learn* next to
*Forward* or *Back*, and then the pedal or key. This fills in the device and the channel too. The line below
shows what arrives. Controllers (most pedals), notes and program changes can be used. If the device is
connected later, VirtMus finds it within a few seconds.

VirtMus only listens, so the instrument still reacts to its pedal. Use one that you don't need for the
music, such as the soft pedal, or a key that you never play.

## Playing along with a recording

A song can have a recording that plays while you perform and turns the pages for you.

1. Select the song and choose the file with *Song > Choose Music Track*: MP3, M4A, WAV, AIFF, FLAC or
   Ogg Vorbis. It isn't copied, only its path is stored, like for the pages.
2. *Song > Record Page Turns* shows the first page. Press the pedal or any key to start the music, and
   turn the pages as usual while it plays. At the end, or after Esc, VirtMus asks whether to keep the turns.
3. Save the song.

Songs with a recording have a blue icon.

Then select the song and press F6 (*View > Play Along*). The pedal or any key starts the music, and from
then on pauses it and continues. During the last 4 seconds before a turn, a bar at the bottom blue mark
gets shorter. 1, Home and F5 go back to the start of the song. If a page was selected, the music starts there.

A playlist plays its songs one after the other. Pages are turned by hand in songs without a recording or
without recorded turns. After a song without a recording, the next one waits for the pedal.

To correct a time, select the page and change its *Turn Time* in the Properties window. Empty it to remove
the turn. *Song > Edit Page Turns* shows all turns of a song as lines with a time and a page, such as `1:23.4   3.5` for
halfway through page 3. Turns made within a second of each other are recorded as one, and
turning back undoes a turn. Music only goes forward: for a repeat, clone the pages. Record the turns
again after adding, removing or moving pages. VirtMus 5.0 doesn't know about recordings: a song saved
with it loses them.

## Annotations

| Tool | Key | |
|---|---|---|
| Select | V | click a mark, then drag it, pull its corner, or change its colour, size and opacity; Delete removes it |
| Pen, Highlighter | P, H | draw freehand |
| Line | L | hold Shift to keep it level, upright or diagonal |
| Rectangle | R | |
| Text | T | click where it should go, or on a text to change it |
| Eraser | E | click or drag over marks to remove them whole |

For chords, a text can have raised and lowered parts: `C^maj7`, `V_7`. They end at a space, or at the
same sign again, as in `G^sus4^/D`. The buttons that appear while typing do this too, and have ♯, ♭ and ♮.
Type `\^` or `\_` for the signs themselves, and `\` before a space to keep it in the raised part.

The keys work after a click on the page or on a tool. Every tool remembers its own colour, size and
opacity. Ctrl+Z (Cmd+Z on a Mac) undoes and Ctrl+Shift+Z does it again. All this also works on marks
made with an SVG editor.

An annotation is an SVG drawing stored in the song file. Its coordinates are:

- for pictures: the pixels of the picture;
- for PDFs: the size in the `<svg>` element, stretched over the page. New drawings use
  1920 units for the short side of the page.

The `width` and `height` on `<annotationSVG>` are only a fallback, for a drawing without a size.

## Moving and repairing a library

Songs and playlists name their files twice: by the full path, and by the way there from the
song or playlist itself:

    <sourceFile pageNum="0" relative="../PDFs/x.pdf">/Users/me/Music/Sheet/PDFs/x.pdf</sourceFile>

The relative path is tried first, so a library can be moved, copied or shared between computers. PDFs
may be next to the songs or in folders of their own. If neither path works, VirtMus looks for the
end of the full path in the music folders. Files get relative paths when they are saved.

*Tools > Repair Library* does this for all songs and playlists at once. It also looks for missing
files by name, and writes the size of a drawing into it where that is missing or wrong. It shows
what it found before changing anything, and puts the old files in the `backups` folder next to
`settings.txt`. To go back, copy what is inside the backup's folder over the music folder.

## New versions

Once a day, when it starts, VirtMus asks GitHub for the number of the latest release, and says so if
it's newer. It sends nothing but its own version number. *Help > Check for New Version* asks right
away, and *Tools > Options* turns the daily check on or off. Answering *Never* to the question about
statistics turns it off too, and *Yes* turns it on.

## Usage statistics

The second time VirtMus starts it asks whether it may send anonymous statistics.
Nothing is sent unless the answer is *Yes*; *Never* also deletes what was collected. The answer
can be changed in *Tools > Options*.

Each start is sent right away to `https://ebixio.com/VirtMus/AnalyticsUpload` (`stats_url` in
`settings.txt` can name another address), and announced with the version and the installation's
random number to `CheckVersion` next to it. The rest of the run stays in a log in the `statistics`
folder next to `settings.txt`, which the next start sends. `gzip -dc` shows what is in a log: versions, operating system, processor, memory, screen
sizes, numbers of playlists, songs and pages by file type, how often each command and drawing tool
was used, and a random number for the installation. There are no names, files or music in it.

Runs with `--library` or `--bench` are not counted.

See the [privacy policy](https://virtmus.com/PrivacyPolicy/). The Windows installer shows it too, and
offers to turn both of these off.

## Building from source

Install Rust from <https://rustup.rs>.

**macOS** (also needs `xcode-select --install`):

    ./run-macos.sh

The script builds `target/release/VirtMus.app` and opens it. A bare program started from a terminal,
tmux or ssh may fill the screen but never receive a key.

**Linux** needs the headers for sound: `libasound2-dev` and `pkg-config` on Debian and Ubuntu,
`alsa-lib-devel` on Fedora.

**Linux and Windows:**

    cargo run --release -p virtmus

`--help` lists the command line options.

## Code

- `core`: file formats, finding moved files, rendering, editing and saving. No user interface.
- `app`: the program. `ui/*.slint` is the window, `src/*.rs` what it does.

`./check.sh` checks the format and the style, and `./check.sh --fix` corrects the format. Lines have
at most 79 characters. It uses rustfmt, Clippy and Slint's own formatter, with the settings in
`rustfmt.toml`, `clippy.toml` and `Cargo.toml`. GitHub runs it for every push and pull request.

`cargo test` runs the tests. To render every page of a library and check that every song survives
saving, without writing anything:

    cargo run --release -p virtmus-core --example check_library -- ~/Music/Sheet

## Making a release

1. Set `version` in `Cargo.toml`, with a third number that is always 0 (`5.2.0` for 5.02: the
   second number is shown with two digits). Run `cargo build`, and commit both `Cargo.toml` and `Cargo.lock`.
2. Edit `packaging/release-notes.md`.
3. Tag the commit with `rel-` and the version, and push both to GitHub:

        git tag rel-5.02
        git push gh master rel-5.02

GitHub then builds and tests everything (`.github/workflows/release.yml`) and makes a draft release.
Check it on the releases page and publish it there. A version with a `-`, such as `5.02-beta.1`, is
marked as a pre-release.

## Not tried yet

Windows, Wayland (which can't receive dropped files), touch screens, and MIDI with a real instrument.

## Licence

GPL 2 or later, see `LICENSE.txt`. Slint is used under its GPL 3 option, so programs built from this
code are covered by GPL 3.

## Coming from the Java version

VirtMus up to 4.20 was written in Java. Version 5 is a rewrite in Rust and [Slint](https://slint.dev).
The last Java release is still at <https://github.com/gburca/VirtMus/releases/tag/rel-4.20>.

### Moving your music over

1. Make a copy of your music folder. Version 5 reads all older songs and playlists, but the Java
   version isn't meant to read what version 5 has saved.
2. Choose the folders with your playlists and songs in *File > Open Music Folder*. Other settings
   aren't taken over; they are in *Tools > Options*.
3. Run *Tools > Repair Library*. The Java version stored only full paths, which stop working when the
   music is moved to another folder or computer. The repair finds the files and adds relative paths.
   It also corrects the sizes of drawings.
4. Look through what it lists as not found. Put those files back into the music folder and run it
   again, or remove their pages and songs.

Songs and playlists can also be used without the repair. VirtMus then searches for the files each time.

### What is different

- Not carried over: moving windows by dragging their tabs (they can be resized, closed and reopened),
  the shortcut editor, checking for new versions, and choosing the PDF renderer with a tag.
- The Java version drew on PDFs in a size taken from the PDF or from the largest screen. The size in
  the `<svg>` element says which, and such drawings keep it. It also changed the `width` and `height`
  on `<annotationSVG>` at every save, so these can't be relied on.
- The usage statistics have the same format as before.

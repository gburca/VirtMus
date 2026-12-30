//! Sample music for people who try VirtMus for the first time. It's part of
//! the program, and copied to where it can be changed.

use crate::tree::{Node, Parent};
use crate::State;
use std::path::{Path, PathBuf};
use virtmus_core::{
    library::link,
    model::{self, Playlist, Song},
    workspace::Item,
    Result,
};

/// The song to begin with. It has a recording and annotations.
const FIRST: &str = "Chopin/Etude Op 10 No 12.song.xml";
/// For the samples in a music folder that has other music as well.
const FOLDER: &str = "Samples";

macro_rules! files {
    ($($name:literal,)*) => {
        &[$(($name, include_bytes!(concat!("../samples/", $name)))),*]
    };
}

/// Songs come after their pages, and playlists after their songs.
const FILES: &[(&str, &[u8])] = files![
    "README.txt",
    "Beethoven/Sonata No 5 I.pdf",
    "Beethoven/Sonata No 5 I.song.xml",
    "Brahms/Intermezzo Op 118 No 2.pdf",
    "Brahms/Intermezzo Op 118 No 2.song.xml",
    "Chopin/Etude Op 10 No 1.pdf",
    "Chopin/Etude Op 10 No 1.song.xml",
    "Chopin/Etude Op 10 No 2.pdf",
    "Chopin/Etude Op 10 No 2.song.xml",
    "Chopin/Etude Op 10 No 5.pdf",
    "Chopin/Etude Op 10 No 5.song.xml",
    "Chopin/Etude Op 10 No 12.m4a",
    "Chopin/Etude Op 10 No 12.pdf",
    "Chopin/Etude Op 10 No 12.song.xml",
    "Debussy/Clair de Lune.pdf",
    "Debussy/Clair de Lune.song.xml",
    "Liszt/Ballade No 2.pdf",
    "Liszt/Ballade No 2.song.xml",
    "Scriabin/Prelude Op 59 No 2.pdf",
    "Scriabin/Prelude Op 59 No 2.song.xml",
    "Chopin Etudes.playlist.xml",
    "Competition, round 1.playlist.xml",
    "Encores.playlist.xml",
    "Recital, spring season.playlist.xml",
];

/// Copy the samples, except for files that are there already. Returns how many
/// were copied.
fn copy(songs: &Path, playlists: &Path) -> Result<usize> {
    let mut count = 0;
    for (name, data) in FILES {
        let name = Path::new(name);
        let is_playlist = model::is_playlist(name);
        let path = if is_playlist { playlists } else { songs }.join(name);
        if path.exists() {
            continue;
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        // These name other files, whose places are only known now.
        let text = || String::from_utf8_lossy(data);
        if is_playlist {
            let mut list = Playlist::parse(&text(), &path)?;
            for song in &mut list.songs {
                *song = link(&songs.join(&song.path), &path);
            }
            model::write_file(&path, list.to_xml().as_bytes())?;
        } else if model::is_song(name) {
            let mut song = Song::parse(&text(), &path)?;
            for file in song.files_mut() {
                *file = link(&path.with_file_name(&file.path), &path);
            }
            model::write_file(&path, song.to_xml().as_bytes())?;
        } else {
            model::write_file(&path, data)?;
        }
        count += 1;
    }
    Ok(count)
}

/// A folder that isn't in use: `VirtMus`, or `VirtMus 2` and so on.
fn free_folder(dir: &Path) -> PathBuf {
    let mut folder = dir.join("VirtMus");
    let mut number = 1;
    while std::fs::read_dir(&folder)
        .map_or_else(|_| folder.exists(), |mut d| d.next().is_some())
    {
        number += 1;
        folder = dir.join(format!("VirtMus {number}"));
    }
    folder
}

/// Where the music goes if no folder was chosen yet.
fn new_folder() -> Option<PathBuf> {
    let dir = dirs::document_dir().or_else(dirs::home_dir)?;
    Some(free_folder(&dir))
}

impl State {
    /// Offer the samples to someone without any music folder.
    pub fn welcome(&mut self) {
        let Some(folder) = new_folder() else {
            return self.show_options();
        };
        let text = format!(
            "Welcome to VirtMus.\n\nWould you like some sample music to try \
             it with? It will be put in this folder:\n\n{}\n\nOtherwise, \
             choose the folders with your playlists and songs.",
            folder.display()
        );
        self.ask(
            "VirtMus",
            &text,
            "question",
            &["Add Sample Music", "Choose My Folders"],
            |s, answer| match answer {
                0 => s.add_samples(),
                1 => s.show_options(),
                _ => {}
            },
        );
    }

    /// Copy the samples to the music folders, or to a new one.
    pub fn add_samples(&mut self) {
        self.when_saved(
            "Save all changes before adding the sample music?",
            |s| {
                if let Err(e) = s.copy_samples() {
                    s.message(&format!("Can't add the sample music.\n\n{e}"));
                }
            },
        );
    }

    fn copy_samples(&mut self) -> Result<()> {
        let settings = &self.settings;
        let mut dirs =
            [settings.song_dir.clone(), settings.playlist_dir.clone()];
        let mut to = dirs.clone();
        let folder = new_folder();
        for (dir, to) in dirs.iter_mut().zip(&mut to) {
            if dir.as_os_str().is_empty() {
                dir.clone_from(folder.as_ref().ok_or("No home folder")?);
                to.clone_from(dir);
            } else if dir.is_dir() {
                to.push(FOLDER);
            } else {
                // Perhaps on a disk that isn't connected.
                let dir = dir.display();
                return Err(format!("This folder doesn't exist:\n{dir}"));
            }
        }
        let [songs, playlists] = to;
        let count = copy(&songs, &playlists)?;
        [self.settings.song_dir, self.settings.playlist_dir] = dirs;
        self.save_settings();
        self.reload(move |s| {
            s.select_song_file(&songs.join(FIRST));
            let what = if count == 0 {
                "The sample music is already in this folder:"
            } else {
                "The sample music is in this folder:"
            };
            s.message(&format!(
                "{what}\n\n{}\n\nPress F5 to show the selected song, or F6 \
                 to play along with its recording. Any key turns the page, \
                 and Esc leaves.",
                songs.display()
            ));
        });
        Ok(())
    }

    /// Select a song in a playlist that has it.
    fn select_song_file(&mut self, path: &Path) {
        let Ok(song) = self.ws.open_song(path) else {
            return;
        };
        let place = self.ws.lists.iter().rev().find_map(|l| {
            let entry = l.items.iter().find(|e| e.item == Item::Song(song))?;
            Some(Parent::List {
                tag: None,
                list: l.id,
                entry: entry.uid,
            })
        });
        if let Some(parent) = place {
            self.select_one(Node::Song { parent, song });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use virtmus_core::workspace::Workspace;

    fn temp(name: &str) -> PathBuf {
        let name = format!("virtmus-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn check(ws: &Workspace) {
        assert_eq!(ws.problems, Vec::<String>::new());
        assert_eq!(ws.lists[1].items.len(), 9);
        assert_eq!(ws.lists.len(), 2 + 4);
        assert!(ws.lists.iter().all(|l| !l.is_missing_songs()));
        for id in ws.lists[1].song_ids() {
            let song = ws.song(id);
            assert!(!song.pages.is_empty());
            for file in song.files() {
                assert!(Path::new(&file.path).is_file(), "{file:?}");
                assert!(file.relative.is_some(), "{file:?}");
            }
        }
    }

    #[test]
    fn copies_complete_music() {
        let dir = temp("samples");
        assert_eq!(copy(&dir, &dir), Ok(FILES.len()));
        check(&Workspace::load(&dir, &dir));

        // What's there already stays as it is.
        std::fs::write(dir.join(FIRST), "mine").unwrap();
        std::fs::remove_file(dir.join("README.txt")).unwrap();
        assert_eq!(copy(&dir, &dir), Ok(1));
        assert_eq!(std::fs::read(dir.join(FIRST)).unwrap(), b"mine");

        let (songs, lists) = (dir.join("a/Samples"), dir.join("b/Samples"));
        assert_eq!(copy(&songs, &lists), Ok(FILES.len()));
        check(&Workspace::load(&lists, &songs));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn has_all_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
        let mut dirs = vec![root.clone()];
        let mut count = 0;
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.file_name() != Some(".DS_Store".as_ref()) {
                    count += 1;
                }
            }
        }
        assert_eq!(count, FILES.len());
    }

    #[test]
    fn finds_a_free_folder() {
        let dir = temp("folder");
        assert_eq!(free_folder(&dir), dir.join("VirtMus"));
        std::fs::create_dir(dir.join("VirtMus")).unwrap();
        assert_eq!(free_folder(&dir), dir.join("VirtMus"));
        std::fs::write(dir.join("VirtMus/a"), "").unwrap();
        std::fs::write(dir.join("VirtMus 2"), "").unwrap();
        assert_eq!(free_folder(&dir), dir.join("VirtMus 3"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

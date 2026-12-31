//! Sample music for people who try VirtMus for the first time. It's part of
//! the program, and copied to where it can be changed.

use crate::settings::Settings;
use crate::tree::{Node, Parent};
use crate::State;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use virtmus_core::{
    library::{link, Library},
    model::{self, FileRef, Playlist, Song},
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

/// The files a song or playlist needs, and the rest of it.
fn split(name: &Path, xml: &str) -> Option<(Vec<FileRef>, String)> {
    let mut files = vec![];
    let mut take = |file: &mut FileRef| {
        files.push(file.clone());
        // The same on every computer
        *file = FileRef {
            path: model::file_name(&file.path).into(),
            relative: None,
        };
    };
    let rest = if model::is_playlist(name) {
        let mut list = Playlist::parse(xml, name).ok()?;
        list.songs.iter_mut().for_each(&mut take);
        list.to_xml()
    } else {
        let mut song = Song::parse(xml, name).ok()?;
        song.files_mut().for_each(&mut take);
        song.to_xml()
    };
    Some((files, rest))
}

/// Is this file still as it was copied?
fn is_unchanged(path: &Path, name: &Path, sample: &[u8]) -> bool {
    let Ok(data) = std::fs::read(path) else {
        return false;
    };
    if !model::is_song(name) && !model::is_playlist(name) {
        return data == sample;
    }
    let rest = |data| Some(split(name, std::str::from_utf8(data).ok()?)?.1);
    rest(&data).is_some_and(|r| Some(r) == rest(sample))
}

/// The samples that can be deleted without losing anything.
#[derive(Default)]
pub struct Removal {
    files: Vec<PathBuf>,
    /// To delete if they are empty then, the inner ones first.
    folders: Vec<PathBuf>,
}

impl Removal {
    /// Look in the music folders and, unless they are `temporary`, where
    /// samples are put at first.
    pub fn find(settings: &Settings, temporary: bool) -> Self {
        let chosen = [&settings.song_dir, &settings.playlist_dir];
        let mut places =
            vec![chosen.map(Clone::clone), chosen.map(|dir| dir.join(FOLDER))];
        // An empty path would mean the current folder.
        if chosen.iter().any(|dir| dir.as_os_str().is_empty()) {
            places.clear();
        }
        let first = dirs::document_dir().or_else(dirs::home_dir);
        if let Some(dir) = first.filter(|_| !temporary) {
            places.push([dir.join("VirtMus"), dir.join("VirtMus")]);
        }
        Self::find_in(&places, &chosen.map(Clone::clone))
    }

    /// Look in `places`, which are for songs and for playlists. What the music
    /// in `chosen` uses is kept.
    fn find_in(places: &[[PathBuf; 2]], chosen: &[PathBuf]) -> Self {
        let mut unchanged = HashSet::new();
        let mut kept = vec![];
        let mut found = Self::default();
        for [songs, playlists] in places {
            let mut here = false;
            for (name, data) in FILES {
                let name = Path::new(name);
                let is_playlist = model::is_playlist(name);
                let path = if is_playlist { playlists } else { songs };
                let Ok(path) = model::real_path(&path.join(name)) else {
                    continue;
                };
                if is_unchanged(&path, name, data) {
                    here = true;
                    unchanged.insert(path);
                }
            }
            if here {
                let inner = FILES
                    .iter()
                    .filter_map(|(name, _)| Path::new(name).parent())
                    .filter(|dir| !dir.as_os_str().is_empty())
                    .map(|dir| songs.join(dir));
                found.folders.extend(inner);
                found.folders.extend([songs.clone(), playlists.clone()]);
            }
        }
        if unchanged.is_empty() {
            return found;
        }

        // What other songs and playlists use has to stay, and what that uses.
        let library = Library::new(
            chosen.iter().chain(places.iter().flatten()).cloned(),
        );
        for root in &library.roots {
            let index = Library::scan(root);
            kept.extend(index.songs.into_iter().chain(index.playlists));
        }
        kept.retain(|path| !unchanged.contains(path));
        while let Some(path) = kept.pop() {
            let files = std::fs::read_to_string(&path)
                .ok()
                .and_then(|xml| split(&path, &xml))
                .map_or(vec![], |(files, _)| files);
            for file in files {
                let used = library
                    .resolve(&file, &path)
                    .and_then(|p| model::real_path(&p).ok())
                    .and_then(|p| unchanged.take(&p));
                kept.extend(
                    used.filter(|p| {
                        model::is_song(p) || model::is_playlist(p)
                    }),
                );
            }
        }

        // The credits stay with the music.
        for [songs, playlists] in places {
            let stays = FILES[1..].iter().any(|(name, _)| {
                [songs, playlists].iter().any(|dir| {
                    model::real_path(&dir.join(name))
                        .is_ok_and(|p| !unchanged.contains(&p))
                })
            });
            if stays {
                if let Ok(credits) = model::real_path(&songs.join(FILES[0].0))
                {
                    unchanged.remove(&credits);
                }
            }
        }
        found.files = unchanged.into_iter().collect();
        found.files.sort();
        found
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Delete the files, and the folders that have nothing else.
    fn delete(&self) -> Result<()> {
        let mut problems = vec![];
        for file in &self.files {
            if let Err(e) = std::fs::remove_file(file) {
                problems.push(format!("{}: {e}", file.display()));
            }
        }
        for folder in &self.folders {
            remove_if_empty(folder);
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("\n"))
        }
    }

    /// Delete the samples, and forget music folders that are gone with them.
    pub fn run(&self, settings: &mut Settings) -> Result<()> {
        let result = self.delete();
        for dir in [&mut settings.song_dir, &mut settings.playlist_dir] {
            if self.folders.contains(dir) && !dir.exists() {
                *dir = PathBuf::new();
            }
        }
        result
    }
}

/// The Finder's own file doesn't count.
fn remove_if_empty(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
    if names.iter().all(|n| n == ".DS_Store") {
        for name in names {
            let _ = std::fs::remove_file(folder.join(name));
        }
        // This fails if there's something in it after all.
        let _ = std::fs::remove_dir(folder);
    }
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

    /// Delete the samples that weren't changed and aren't used.
    pub fn remove_samples(&mut self) {
        self.when_saved(
            "Save all changes before removing the sample music?",
            |s| {
                if Removal::find(&s.settings, s.temporary).is_empty() {
                    return s.message(
                        "There is no sample music to remove. Samples that you \
                         changed, or use in your own songs and playlists, are \
                         kept.",
                    );
                }
                s.ask(
                    "Remove Sample Music",
                    "Delete the sample music from your music folder?\n\nYour \
                     own music is kept, and so are samples that you changed \
                     or use in your own songs and playlists.",
                    "question",
                    &["Delete", "Cancel"],
                    |s, answer| {
                        if answer == 0 {
                            s.delete_samples();
                        }
                    },
                );
            },
        );
    }

    fn delete_samples(&mut self) {
        let result = Removal::find(&self.settings, self.temporary)
            .run(&mut self.settings);
        self.save_settings();
        self.reload(move |s| match result {
            Ok(()) => s.status("The sample music was removed"),
            Err(e) => {
                s.message(&format!("These files were not deleted:\n\n{e}"));
            }
        });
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

    fn find(songs: &Path, lists: &Path, chosen: &Path) -> Removal {
        let place = [songs.to_path_buf(), lists.to_path_buf()];
        Removal::find_in(&[place], &[chosen.to_path_buf()])
    }

    #[test]
    fn removes_unchanged_samples() {
        let dir = temp("remove");
        let root = dir.join("VirtMus");
        copy(&root, &root).unwrap();
        std::fs::write(root.join("Liszt/.DS_Store"), "").unwrap();
        let mut settings = Settings::default();
        settings.song_dir.clone_from(&root);
        settings.playlist_dir.clone_from(&dir);
        let removal = find(&root, &root, &root);
        assert_eq!(removal.files.len(), FILES.len());
        removal.run(&mut settings).unwrap();
        assert!(!root.exists());
        assert_eq!(settings.song_dir, PathBuf::new());
        assert_eq!(settings.playlist_dir, dir);
        assert!(find(&root, &root, &root).is_empty());

        // In folders of their own, after the music was moved
        let (songs, lists) = (dir.join("a/Samples"), dir.join("b/Samples"));
        copy(&songs, &lists).unwrap();
        std::fs::rename(dir.join("a"), dir.join("c")).unwrap();
        let songs = dir.join("c/Samples");
        find(&songs, &lists, &dir).run(&mut settings).unwrap();
        assert!(!songs.exists() && !lists.exists());
        assert!(dir.join("b").exists() && dir.join("c").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keeps_music_in_use() {
        let dir = temp("keep");
        let root = dir.join("VirtMus");
        copy(&root, &root).unwrap();
        // A changed song needs its pages and recording.
        let path = root.join(FIRST);
        let mut song = Song::load(&path).unwrap();
        song.notes = Some("mine".into());
        std::fs::write(&path, song.to_xml()).unwrap();
        // Someone's playlist elsewhere has a sample, and so its pages.
        let own = dir.join("own.playlist.xml");
        let debussy = root.join("Debussy/Clair de Lune.song.xml");
        let list = Playlist {
            songs: vec![link(&debussy, &own)],
            ..Default::default()
        };
        std::fs::write(&own, list.to_xml()).unwrap();
        std::fs::write(root.join("Liszt/mine.pdf"), "mine").unwrap();

        find(&root, &root, &dir).delete().unwrap();
        let mut left = vec![];
        let mut dirs = vec![root.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    let name = path.file_name().unwrap();
                    left.push(name.to_string_lossy().into_owned());
                }
            }
        }
        left.sort();
        assert_eq!(
            left,
            [
                "Clair de Lune.pdf",
                "Clair de Lune.song.xml",
                "Etude Op 10 No 12.m4a",
                "Etude Op 10 No 12.pdf",
                "Etude Op 10 No 12.song.xml",
                "README.txt",
                "mine.pdf",
            ]
        );
        assert!(!root.join("Brahms").exists());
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

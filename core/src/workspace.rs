//! The open playlists and songs, and every change that can be made to them.
//!
//! A song is loaded once and shared by the playlists that contain it, so a
//! change shows up in all of them. Nothing is written until a song or playlist
//! is saved.

use crate::library::{link, relative_target, Library};
use crate::model::{self, FileRef, Page, Playlist, Song};
use crate::Result;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub type SongId = usize;
pub type ListId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Songs opened without a playlist. Not saved.
    Default,
    /// Everything in the songs folder. Not saved.
    AllSongs,
    Normal,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Song(SongId),
    /// Kept so that saving the playlist doesn't silently drop it.
    Missing(FileRef),
}

/// A line in a playlist. The same song can be in it more than once.
#[derive(Clone, Debug)]
pub struct Entry {
    pub uid: u64,
    pub item: Item,
}

impl From<Item> for Entry {
    fn from(item: Item) -> Self {
        Self {
            uid: model::next_uid(),
            item,
        }
    }
}

#[derive(Clone, Debug)]
pub struct List {
    pub id: ListId,
    pub kind: Kind,
    /// `songs` is only used while loading and saving; `items` is what's in
    /// the list now.
    pub file: Playlist,
    pub items: Vec<Entry>,
    pub dirty: bool,
}

impl List {
    pub fn name(&self) -> String {
        match self.kind {
            Kind::Default => "Default Play List".into(),
            Kind::AllSongs => "All Songs".into(),
            Kind::Normal => self.file.display_name(),
        }
    }

    pub fn is_missing_songs(&self) -> bool {
        self.items
            .iter()
            .any(|e| matches!(e.item, Item::Missing(_)))
    }

    pub fn song_ids(&self) -> impl Iterator<Item = SongId> + '_ {
        self.items.iter().filter_map(|e| match e.item {
            Item::Song(s) => Some(s),
            Item::Missing(_) => None,
        })
    }

    fn contains(&self, item: &Item) -> bool {
        self.items.iter().any(|e| e.item == *item)
    }

    pub fn position(&self, entry: u64) -> Option<usize> {
        self.items.iter().position(|e| e.uid == entry)
    }
}

#[derive(Clone, Debug)]
pub struct OpenSong {
    pub song: Song,
    pub dirty: bool,
}

/// What carries a tag.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tagged {
    pub lists: Vec<ListId>,
    pub songs: Vec<SongId>,
}

pub struct Workspace {
    pub library: Library,
    songs: Vec<OpenSong>,
    by_path: HashMap<PathBuf, SongId>,
    /// Default, All Songs, then the rest by name.
    pub lists: Vec<List>,
    /// Files that couldn't be read, to tell the user.
    pub problems: Vec<String>,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::load(Path::new(""), Path::new(""))
    }
}

impl Workspace {
    /// Read all playlists in one folder and all songs in another. Slow: keep
    /// it off the UI thread.
    pub fn load(playlist_dir: &Path, song_dir: &Path) -> Self {
        let mut ws = Self {
            library: Library::new([
                song_dir.to_path_buf(),
                playlist_dir.to_path_buf(),
            ]),
            songs: vec![],
            by_path: HashMap::new(),
            lists: vec![],
            problems: vec![],
        };
        for kind in [Kind::Default, Kind::AllSongs] {
            ws.lists.push(List {
                id: model::next_uid(),
                kind,
                file: Playlist::default(),
                items: vec![],
                dirty: false,
            });
        }
        // Playlists that name songs outside the songs folder don't add them to
        // All Songs.
        for path in Library::scan(song_dir).songs {
            match ws.open_song(&path) {
                Ok(id) => ws.lists[1].items.push(Item::Song(id).into()),
                Err(e) => ws.problems.push(e),
            }
        }
        for path in Library::scan(playlist_dir).playlists {
            match Playlist::load(&path) {
                Ok(p) => {
                    let list = ws.make_list(p);
                    ws.lists.push(list);
                }
                Err(e) => ws.problems.push(e),
            }
        }
        ws.sort_lists();
        ws.sort_all_songs();
        ws
    }

    fn make_list(&mut self, file: Playlist) -> List {
        let items = file
            .songs
            .iter()
            .map(|raw| match self.library.resolve(raw, &file.path) {
                Some(path) => match self.open_song(&path) {
                    Ok(id) => Item::Song(id),
                    Err(e) => {
                        self.problems.push(e);
                        Item::Missing(raw.clone())
                    }
                },
                None => Item::Missing(raw.clone()),
            })
            .map(Entry::from)
            .collect();
        List {
            id: model::next_uid(),
            kind: Kind::Normal,
            file,
            items,
            dirty: false,
        }
    }

    fn sort_lists(&mut self) {
        self.lists
            .sort_by_cached_key(|l| (l.kind, l.name().to_lowercase()));
    }

    fn sort_all_songs(&mut self) {
        let songs = &self.songs;
        self.lists[1].items.sort_by_cached_key(|e| match &e.item {
            Item::Song(s) => songs[*s].song.display_name().to_lowercase(),
            Item::Missing(m) => m.path.clone(),
        });
    }

    // ---- Lookup

    pub fn song(&self, id: SongId) -> &Song {
        &self.songs[id].song
    }

    pub fn song_dirty(&self, id: SongId) -> bool {
        self.songs[id].dirty
    }

    pub fn list(&self, id: ListId) -> Option<&List> {
        self.lists.iter().find(|l| l.id == id)
    }

    fn list_mut(&mut self, id: ListId) -> Option<&mut List> {
        self.lists.iter_mut().find(|l| l.id == id)
    }

    pub fn default_list(&self) -> ListId {
        self.lists[0].id
    }

    pub fn page(&self, song: SongId, uid: u64) -> Option<(usize, &Page)> {
        // Songs are numbered anew by a reload, but page ids are never used
        // twice.
        self.songs
            .get(song)?
            .song
            .pages
            .iter()
            .enumerate()
            .find(|(_, p)| p.uid == uid)
    }

    pub fn is_dirty(&self) -> bool {
        self.lists.iter().any(|l| l.dirty)
            || self.songs.iter().any(|s| s.dirty)
    }

    pub fn tags(&self) -> BTreeMap<String, Tagged> {
        let mut tags: BTreeMap<String, Tagged> = BTreeMap::new();
        for l in self.lists.iter().filter(|l| l.kind == Kind::Normal) {
            for t in model::split_tags(l.file.tags.as_deref()) {
                let lists = &mut tags.entry(t.into()).or_default().lists;
                if !lists.contains(&l.id) {
                    lists.push(l.id);
                }
            }
        }
        for (id, s) in self.songs.iter().enumerate() {
            for t in model::split_tags(s.song.tags.as_deref()) {
                let songs = &mut tags.entry(t.into()).or_default().songs;
                if !songs.contains(&id) {
                    songs.push(id);
                }
            }
        }
        for t in tags.values_mut() {
            t.songs.sort_by_cached_key(|s| {
                self.song(*s).display_name().to_lowercase()
            });
        }
        tags
    }

    // ---- Songs

    /// Load a song, or find it if it's open already.
    pub fn open_song(&mut self, path: &Path) -> Result<SongId> {
        let path = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(id) = self.by_path.get(&path) {
            return Ok(*id);
        }
        let song = Song::load(&path)?;
        Ok(self.adopt(song, false))
    }

    fn adopt(&mut self, song: Song, dirty: bool) -> SongId {
        let id = self.songs.len();
        self.by_path.insert(song.path.clone(), id);
        self.songs.push(OpenSong { song, dirty });
        id
    }

    /// Create a song file. An open song that used the same file is replaced.
    pub fn new_song(&mut self, mut song: Song) -> Result<SongId> {
        relink(&self.library, &mut song);
        model::write_file(&song.path, song.to_xml().as_bytes())?;
        song.path = song.path.canonicalize().map_err(|e| e.to_string())?;
        for p in &mut song.pages {
            p.dirty = false;
        }
        if let Some(&id) = self.by_path.get(&song.path) {
            self.songs[id] = OpenSong { song, dirty: false };
            return Ok(id);
        }
        Ok(self.adopt(song, false))
    }

    /// A song that has no file yet. It gets one if it's saved. If the file
    /// exists, open that.
    pub fn temporary_song(&mut self, song: Song) -> Result<SongId> {
        if song.path.exists() {
            return self.open_song(&song.path);
        }
        if let Some(&id) = self.by_path.get(&song.path) {
            return Ok(id);
        }
        Ok(self.adopt(song, false))
    }

    /// Change a song and mark it as changed.
    pub fn edit_song<T>(
        &mut self,
        id: SongId,
        f: impl FnOnce(&mut Song) -> T,
    ) -> T {
        self.songs[id].dirty = true;
        f(&mut self.songs[id].song)
    }

    /// Change one page and mark it as changed.
    pub fn edit_page(
        &mut self,
        song: SongId,
        uid: u64,
        f: impl FnOnce(&mut Page),
    ) -> bool {
        let Some((i, _)) = self.page(song, uid) else {
            return false;
        };
        self.edit_song(song, |s| {
            s.pages[i].dirty = true;
            f(&mut s.pages[i]);
        });
        true
    }

    pub fn save_song(&mut self, id: SongId) -> Result<()> {
        let library = &self.library;
        let open = &mut self.songs[id];
        relink(library, &mut open.song);
        model::write_file(&open.song.path, open.song.to_xml().as_bytes())?;
        open.dirty = false;
        for p in &mut open.song.pages {
            p.dirty = false;
        }
        Ok(())
    }

    /// Save under a new name. The open song becomes the new file, also in
    /// the playlists that contain it. The old file stays as it was last saved.
    pub fn save_song_as(&mut self, id: SongId, path: &Path) -> Result<()> {
        let old = self.song(id).path.clone();
        // Find the pages while the old location is still known.
        for i in 0..self.song(id).pages.len() {
            let found =
                self.library.resolve(&self.song(id).pages[i].source, &old);
            if let Some(found) = found {
                self.songs[id].song.pages[i].source = found.as_path().into();
            }
        }
        model::write_file(path, self.song(id).to_xml().as_bytes())?;
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        if path == old {
            return self.save_song(id);
        }
        self.by_path.remove(&old);
        // If the overwritten file was open as another song, that one is gone
        // from disk now.
        if let Some(other) = self.by_path.insert(path.clone(), id) {
            self.songs[other].dirty = false;
            for l in &mut self.lists {
                l.items
                    .iter_mut()
                    .filter(|e| e.item == Item::Song(other))
                    .for_each(|e| e.item = Item::Song(id));
            }
        }
        self.songs[id].song.path = path;
        for l in &mut self.lists {
            l.dirty |= l.kind == Kind::Normal && l.contains(&Item::Song(id));
        }
        self.save_song(id)?;
        // The original is still in the songs folder.
        if self.lists[1].contains(&Item::Song(id)) {
            if let Ok(original) = self.open_song(&old) {
                self.lists[1].items.push(Item::Song(original).into());
                self.sort_all_songs();
            }
        }
        Ok(())
    }

    // ---- Playlists

    pub fn open_list(&mut self, path: &Path) -> Result<ListId> {
        let path = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(l) = self.lists.iter().find(|l| l.file.path == path) {
            return Ok(l.id);
        }
        let file = Playlist::load(&path)?;
        let list = self.make_list(file);
        let id = list.id;
        self.lists.push(list);
        self.sort_lists();
        Ok(id)
    }

    pub fn new_list(&mut self, path: &Path) -> Result<ListId> {
        let file = Playlist {
            path: path.to_path_buf(),
            ..Default::default()
        };
        model::write_file(path, file.to_xml().as_bytes())?;
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        self.lists.retain(|l| l.file.path != path);
        self.open_list(&path)
    }

    pub fn save_list(&mut self, id: ListId) -> Result<()> {
        let Some(i) = self
            .lists
            .iter()
            .position(|l| l.id == id && l.kind == Kind::Normal)
        else {
            return Ok(());
        };
        let file = &self.lists[i].file;
        // Links that work stay as they are.
        let known: HashMap<PathBuf, &FileRef> = file
            .songs
            .iter()
            .filter_map(|r| Some((relative_target(r, &file.path)?, r)))
            .collect();
        let songs = self.lists[i]
            .items
            .iter()
            .map(|e| match &e.item {
                Item::Song(s) => {
                    let song = &self.song(*s).path;
                    known.get(song).map_or_else(
                        || link(song, &file.path),
                        |r| (*r).clone(),
                    )
                }
                Item::Missing(raw) => raw.clone(),
            })
            .collect();
        let l = &mut self.lists[i];
        l.file.songs = songs;
        model::write_file(&l.file.path, l.file.to_xml().as_bytes())?;
        l.dirty = false;
        Ok(())
    }

    /// Go back to what's on disk.
    pub fn revert_list(&mut self, id: ListId) -> Result<()> {
        let Some(i) = self
            .lists
            .iter()
            .position(|l| l.id == id && l.kind == Kind::Normal)
        else {
            return Ok(());
        };
        let file = Playlist::load(&self.lists[i].file.path)?;
        let list = self.make_list(file);
        self.lists[i] = List { id, ..list };
        self.sort_lists();
        Ok(())
    }

    /// Delete the playlist file. The songs stay.
    pub fn delete_list(&mut self, id: ListId) -> Result<()> {
        let Some(i) = self
            .lists
            .iter()
            .position(|l| l.id == id && l.kind == Kind::Normal)
        else {
            return Ok(());
        };
        let path = &self.lists[i].file.path;
        std::fs::remove_file(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        self.lists.remove(i);
        Ok(())
    }

    /// Change a playlist's name, tags or notes.
    pub fn edit_list(&mut self, id: ListId, f: impl FnOnce(&mut Playlist)) {
        if let Some(l) = self.list_mut(id).filter(|l| l.kind == Kind::Normal) {
            f(&mut l.file);
            l.dirty = true;
        }
        self.sort_lists();
    }

    /// Add a song before `at`, or at the end.
    pub fn insert(&mut self, id: ListId, item: Item, at: Option<usize>) {
        let all_songs = self.lists[1].id;
        if let (true, Item::Song(_)) = (id != all_songs, &item) {
            // Every song in use is also listed under All Songs.
            self.insert(all_songs, item.clone(), None);
        }
        let Some(l) = self.list_mut(id) else { return };
        if l.kind == Kind::AllSongs {
            if !l.contains(&item) {
                l.items.push(item.into());
                self.sort_all_songs();
            }
            return;
        }
        let at = at.unwrap_or(l.items.len()).min(l.items.len());
        l.items.insert(at, item.into());
        l.dirty = l.kind == Kind::Normal;
    }

    pub fn remove(&mut self, id: ListId, index: usize) -> Option<Item> {
        let l = self
            .list_mut(id)
            .filter(|l| l.kind != Kind::AllSongs && index < l.items.len())?;
        l.dirty = l.kind == Kind::Normal;
        Some(l.items.remove(index).item)
    }

    /// Move a song so that it ends up before the one that is at `before` now.
    pub fn reorder(
        &mut self,
        id: ListId,
        from: usize,
        before: usize,
    ) -> usize {
        let Some(l) = self.list_mut(id).filter(|l| l.kind != Kind::AllSongs)
        else {
            return from;
        };
        let to = move_item(&mut l.items, from, before);
        l.dirty |= l.kind == Kind::Normal && to != from;
        to
    }

    pub fn reorder_page(
        &mut self,
        song: SongId,
        from: usize,
        before: usize,
    ) -> usize {
        let to = move_item(&mut self.songs[song].song.pages, from, before);
        self.songs[song].dirty |= to != from;
        to
    }

    // ---- Everything

    /// Save every changed song and playlist. Returns how many were saved, and
    /// what went wrong.
    pub fn save_all(&mut self) -> (usize, Vec<String>) {
        let songs: Vec<SongId> = (0..self.songs.len())
            .filter(|i| self.songs[*i].dirty)
            .collect();
        let lists: Vec<ListId> = self
            .lists
            .iter()
            .filter(|l| l.dirty)
            .map(|l| l.id)
            .collect();
        let results = songs
            .into_iter()
            .map(|s| self.save_song(s))
            .collect::<Vec<_>>();
        let results = results
            .into_iter()
            .chain(lists.into_iter().map(|l| self.save_list(l)));
        let (ok, bad): (Vec<_>, Vec<_>) =
            results.partition(std::result::Result::is_ok);
        (
            ok.len(),
            bad.into_iter()
                .filter_map(std::result::Result::err)
                .collect(),
        )
    }

    /// After moving files: point every page at the PDF's new place, and the
    /// song at its own.
    pub fn files_moved(
        &mut self,
        pdf: (&Path, &Path),
        song: SongId,
        song_to: &Path,
    ) {
        let library = self.library.clone();
        for (id, s) in self.songs.iter_mut().enumerate() {
            let referrer = s.song.path.clone();
            for p in &mut s.song.pages {
                let was = relative_target(&p.source, &referrer)
                    .unwrap_or_else(|| (&p.source.path).into());
                let found = library.resolve(&p.source, &referrer);
                if was == pdf.0 || found.as_deref() == Some(pdf.1) {
                    p.source = pdf.1.into();
                    s.dirty = true;
                } else if let (true, Some(found)) = (id == song, found) {
                    // The way there from the song's new folder is another one.
                    p.source = found.as_path().into();
                }
            }
            if id == song {
                self.by_path.remove(&referrer);
                self.by_path.insert(song_to.to_path_buf(), id);
                s.song.path = song_to.to_path_buf();
                s.dirty = true;
            }
        }
        for l in &mut self.lists {
            l.dirty |= l.kind == Kind::Normal && l.contains(&Item::Song(song));
        }
    }
}

/// Write where the files are now, not where they once were.
fn relink(library: &Library, song: &mut Song) {
    // Saved in a folder that is reached through a link.
    let real = || {
        Some(
            song.path
                .parent()?
                .canonicalize()
                .ok()?
                .join(song.path.file_name()?),
        )
    };
    let referrer = real().unwrap_or_else(|| song.path.clone());
    for p in &mut song.pages {
        if let Some(new) = library.relink(&p.source, &referrer) {
            p.source = new;
        }
    }
}

fn move_item<T>(items: &mut Vec<T>, from: usize, before: usize) -> usize {
    if from >= items.len() {
        return from;
    }
    let to =
        if before > from { before - 1 } else { before }.min(items.len() - 1);
    let item = items.remove(from);
    items.insert(to, item);
    to
}

/// Page ranges as typed by the user, such as `1-4,7`. Numbers start at 1.
pub fn parse_range(text: &str, pages: usize) -> Vec<usize> {
    text.split(',')
        .filter_map(|part| {
            let digits: String = part
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            let (a, b) = digits.split_once('-').unwrap_or((&digits, &digits));
            Some(a.parse::<usize>().ok()?..=b.parse().ok()?)
        })
        .flat_map(|r| *r.start().max(&1)..=*r.end().min(&pages))
        .collect()
}

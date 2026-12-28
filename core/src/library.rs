//! Finds library files, and maps paths written on other machines onto this one.

use crate::model::{is_playlist, is_song};
use std::path::{Path, PathBuf};

/// The folders chosen in the options.
#[derive(Clone, Default)]
pub struct Library {
    pub roots: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Index {
    pub songs: Vec<PathBuf>,
    pub playlists: Vec<PathBuf>,
}

impl Library {
    pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut found: Vec<PathBuf> = Vec::new();
        for root in roots {
            // An empty path would mean the current folder.
            if let Ok(root) = root.canonicalize() {
                if !found.contains(&root) {
                    found.push(root);
                }
            }
        }
        Self { roots: found }
    }

    /// All songs and playlists in `dir` and the folders below it.
    pub fn scan(dir: &Path) -> Index {
        let mut index = Index::default();
        let mut dirs: Vec<PathBuf> = dir.canonicalize().into_iter().collect();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                // file_type() doesn't follow symlinks, so link cycles can't trap us.
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    dirs.push(path);
                } else if is_song(&path) {
                    index.songs.push(path);
                } else if is_playlist(&path) {
                    index.playlists.push(path);
                }
            }
        }
        for list in [&mut index.songs, &mut index.playlists] {
            list.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        }
        index
    }

    /// Resolve a path from a song or playlist file. `None` means the file isn't there.
    ///
    /// Tries the path as written, then relative to the referring file. Then it swaps the old
    /// library folder for this one: with a root of `.../Music/Sheet`, the part after `Sheet` in
    /// `C:\Data\Music\Sheet\PDFs\x.pdf` is looked up under the root. Last,
    /// it looks for the end of the path in every folder above the referring file.
    pub fn resolve(&self, raw: &str, referrer: &Path) -> Option<PathBuf> {
        let as_is = Path::new(raw);
        if as_is.is_absolute() && as_is.is_file() {
            return Some(as_is.to_path_buf());
        }
        let parts: Vec<&str> = raw.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        let dir = referrer.parent()?;
        let foreign_absolute = raw.starts_with(['/', '\\']) || raw.as_bytes().get(1) == Some(&b':');
        if !foreign_absolute {
            let path = join(dir, &parts);
            return path.is_file().then_some(path);
        }
        for root in &self.roots {
            let Some(name) = root.file_name().map(|n| n.to_string_lossy()) else { continue };
            for (i, _) in parts.iter().enumerate().filter(|(_, p)| p.eq_ignore_ascii_case(&name)) {
                let path = join(root, &parts[i + 1..]);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
        // The longer the matching end of the path, the more likely it's the right file.
        (0..parts.len())
            .flat_map(|i| dir.ancestors().map(move |base| (base, i)))
            .map(|(base, i)| join(base, &parts[i..]))
            .find(|p| p.is_file())
    }
}

fn join(base: &Path, parts: &[&str]) -> PathBuf {
    let mut path = base.to_path_buf();
    path.extend(parts);
    path
}

//! Finds library files, and maps paths written on other machines onto this
//! one.

use crate::model::{is_playlist, is_song, real_path, FileRef};
use std::path::{Component, Path, PathBuf};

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
            if let Ok(root) = real_path(&root) {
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
        let mut dirs: Vec<PathBuf> = real_path(dir).into_iter().collect();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten()
            {
                let path = entry.path();
                // file_type() doesn't follow symlinks, so link cycles can't
                // trap us.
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
            list.sort_by_key(|p| {
                p.file_name().map(|n| n.to_string_lossy().to_lowercase())
            });
        }
        index
    }

    /// Find a file named by a song or playlist. `None` means it isn't there.
    ///
    /// The relative path goes first, so that a copied or moved library uses
    /// its own files.
    pub fn resolve(&self, file: &FileRef, referrer: &Path) -> Option<PathBuf> {
        let near = relative_target(file, referrer).filter(|p| p.is_file());
        near.or_else(|| {
            let path = Path::new(&file.path);
            (path.is_absolute() && path.is_file()).then(|| path.to_path_buf())
        })
        .or_else(|| self.search(&file.path, referrer))
    }

    /// What to write in `referrer` instead of `file`, or `None` if that's fine
    /// as it is.
    ///
    /// The full path stays while the relative one works, even if it's from
    /// another machine. Otherwise machines that share a library would keep
    /// changing it.
    pub fn relink(&self, file: &FileRef, referrer: &Path) -> Option<FileRef> {
        if relative_target(file, referrer).is_some_and(|p| p.is_file()) {
            return None;
        }
        let new = link(&self.resolve(file, referrer)?, referrer);
        (new != *file).then_some(new)
    }

    /// Look for a file that isn't where its path says.
    ///
    /// Tries the path relative to the referring file. Then it swaps the old
    /// library folder for this one: with a root of `.../Music/Sheet`, the part
    /// after `Sheet` in `C:\Data\Music\Sheet\PDFs\x.pdf` is looked up under
    /// the root. Last, it looks for the end of the path in every folder above
    /// the referring file.
    pub fn search(&self, raw: &str, referrer: &Path) -> Option<PathBuf> {
        let parts: Vec<&str> =
            raw.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        let dir = referrer.parent()?;
        let foreign_absolute = raw.starts_with(['/', '\\'])
            || raw.as_bytes().get(1) == Some(&b':');
        if !foreign_absolute {
            let path = join(dir, &parts);
            return path.is_file().then_some(path);
        }
        for root in &self.roots {
            let Some(name) = root.file_name().map(|n| n.to_string_lossy())
            else {
                continue;
            };
            for (i, _) in parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.eq_ignore_ascii_case(&name))
            {
                let path = join(root, &parts[i + 1..]);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
        // The longer the matching end of the path, the more likely it's the
        // right file.
        (0..parts.len())
            .flat_map(|i| dir.ancestors().map(move |base| (base, i)))
            .map(|(base, i)| join(base, &parts[i..]))
            .find(|p| p.is_file())
    }
}

/// Where the relative path leads, whether there's a file or not.
pub fn relative_target(file: &FileRef, referrer: &Path) -> Option<PathBuf> {
    let mut path = referrer.parent()?.to_path_buf();
    for part in file.relative.as_deref()?.split('/') {
        match part {
            ".." => drop(path.pop()),
            part => path.push(part),
        }
    }
    Some(path)
}

/// Name `target` in `referrer`: the full path, and the relative one if they
/// have a folder in common.
pub fn link(target: &Path, referrer: &Path) -> FileRef {
    let real =
        |p: &Path| Some(real_path(p.parent()?).ok()?.join(p.file_name()?));
    let mut file = FileRef::from(target);
    // With links to folders there can be two ways. Take the shorter one that
    // really leads there.
    let mut ways: Vec<String> = [Some(target.to_path_buf()), real(target)]
        .into_iter()
        .flatten()
        .filter_map(|t| relative(&t, referrer.parent()?))
        .collect();
    ways.sort_by_key(|w| w.split('/').count());
    file.relative = ways.into_iter().find(|way| {
        let there = FileRef {
            path: String::new(),
            relative: Some(way.clone()),
        };
        relative_target(&there, referrer)
            .is_some_and(|p| p.is_file() && real(&p) == real(target))
    });
    file
}

fn relative(target: &Path, dir: &Path) -> Option<String> {
    let (to, from): (Vec<_>, Vec<_>) =
        (target.components().collect(), dir.components().collect());
    let same = to.iter().zip(&from).take_while(|(a, b)| a == b).count();
    let names = |c: &[Component]| {
        c.iter()
            .filter(|c| matches!(c, Component::Normal(_)))
            .count()
    };
    // Only the root in common: that's another disk or system folder.
    if names(&to[..same]) == 0 {
        return None;
    }
    let up = from[same..].iter().map(|_| Some("..".to_string()));
    let down = to[same..]
        .iter()
        .map(|c| c.as_os_str().to_str().map(Into::into));
    Some(up.chain(down).collect::<Option<Vec<String>>>()?.join("/"))
}

fn join(base: &Path, parts: &[&str]) -> PathBuf {
    let mut path = base.to_path_buf();
    path.extend(parts);
    path
}

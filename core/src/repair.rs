//! Repairs a library: file paths that are out of date, and drawings that don't
//! say how large they are.
//!
//! `Repair::scan` only reads. What it would change can be shown before `apply`
//! writes it.

use crate::annot;
use crate::library::{link, relative_target, Library};
use crate::model::{self, file_name, FileRef, Page, Playlist, Song};
use crate::render::{Layer, Renderer};
use crate::Result;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Width of the drawings compared to make sure that a repair doesn't change
/// them.
const COMPARED: f32 = 800.0;

enum Doc {
    Song(Song),
    List(Playlist),
}

struct File {
    path: PathBuf,
    old: Vec<u8>,
    doc: Doc,
    /// What changes, one line each. Empty if nothing does.
    changes: Vec<String>,
}

/// A missing file, when there is more than one with its name.
pub struct Unsure {
    pub path: String,
    pub candidates: Vec<PathBuf>,
    /// The file that needs it, and the number of the page or song in there.
    spots: Vec<(usize, usize)>,
}

pub struct Repair {
    library: Library,
    renderer: Arc<Renderer>,
    files: Vec<File>,
    names: HashMap<String, Vec<PathBuf>>,
    pub unsure: Vec<Unsure>,
    drawings: usize,
    missing: Vec<String>,
    by_name: Vec<String>,
    problems: Vec<String>,
}

/// What was repaired.
pub struct Outcome {
    pub files: usize,
    pub problems: Vec<String>,
}

/// Where a file that's named somewhere is.
enum Found {
    Nowhere,
    /// The reference is fine as it is.
    AsWritten,
    At(PathBuf),
}

impl Repair {
    /// Read every song and playlist and work out what's wrong. `progress` gets
    /// a number up to 1.
    pub fn scan(
        song_dir: &Path,
        playlist_dir: &Path,
        renderer: &Arc<Renderer>,
        progress: impl Fn(f32),
    ) -> Self {
        let library =
            Library::new([song_dir.to_path_buf(), playlist_dir.to_path_buf()]);
        let mut r = Self {
            names: names(&library),
            library,
            renderer: renderer.clone(),
            files: vec![],
            unsure: vec![],
            drawings: 0,
            missing: vec![],
            by_name: vec![],
            problems: vec![],
        };
        let paths = [
            Library::scan(song_dir).songs,
            Library::scan(playlist_dir).playlists,
        ]
        .concat();
        for (i, path) in paths.iter().enumerate() {
            match read(path) {
                Ok(file) => {
                    r.files.push(file);
                    r.check(r.files.len() - 1);
                }
                Err(e) => r.problems.push(e),
            }
            progress((i + 1) as f32 / paths.len() as f32);
        }
        r
    }

    fn check(&mut self, file: usize) {
        let count = match &self.files[file].doc {
            Doc::Song(s) => s.files().count(),
            Doc::List(l) => l.songs.len(),
        };
        for item in 0..count {
            match self.find(file, item) {
                Found::Nowhere => {}
                Found::AsWritten => self.point(file, item, None),
                Found::At(target) => self.point(file, item, Some(&target)),
            }
        }
    }

    fn reference(&self, file: usize, item: usize) -> &FileRef {
        let reference = match &self.files[file].doc {
            Doc::Song(s) => s.files().nth(item),
            Doc::List(l) => l.songs.get(item),
        };
        reference.expect("items are counted before they are used")
    }

    fn name(&self, path: &Path) -> String {
        let inside = self
            .library
            .roots
            .iter()
            .find_map(|r| path.strip_prefix(r).ok());
        inside.unwrap_or(path).display().to_string()
    }

    /// Look for the file that a page or a playlist's song names.
    fn find(&mut self, file: usize, item: usize) -> Found {
        let referrer = self.files[file].path.clone();
        let r = self.reference(file, item).clone();
        if relative_target(&r, &referrer).is_some_and(|p| p.is_file()) {
            return Found::AsWritten;
        }
        let who = self.name(&referrer);
        if let Some(found) = self.library.resolve(&r, &referrer) {
            let inside = |p: &Path| {
                let real = model::real_path(p).unwrap_or_default();
                self.library
                    .roots
                    .iter()
                    .any(|root| real.starts_with(root) || p.starts_with(root))
            };
            // Someone copied the library, and the path still leads to the
            // original.
            let own = self
                .library
                .search(&r.path, &referrer)
                .filter(|own| !inside(&found) && inside(own));
            return match own {
                Some(own) if same_content(&own, &found) => Found::At(own),
                Some(own) => {
                    self.problems.push(format!(
                        "{who} uses {}, which is outside the library and \
                         differs from {}. It wasn't changed.",
                        found.display(),
                        self.name(&own)
                    ));
                    Found::AsWritten
                }
                None => Found::At(found),
            };
        }
        let mut same_name = self
            .names
            .get(&file_name(&r.path).to_lowercase())
            .cloned()
            .unwrap_or_default();
        let page = match &self.files[file].doc {
            Doc::Song(s) => s.pages.get(item),
            Doc::List(_) => None,
        };
        if let Some(page) = page {
            // A PDF with too few pages is another one.
            same_name.retain(|p| {
                let page = Page {
                    source: p.as_path().into(),
                    ..page.clone()
                };
                self.renderer
                    .prepare_page(&page, &referrer, &self.library)
                    .file
                    .is_ok()
            });
        }
        match &same_name[..] {
            [] => {
                self.missing.push(format!("{who}: {}", r.path));
                Found::Nowhere
            }
            [only] => {
                self.by_name.push(format!(
                    "{who}: {}  →  {}",
                    r.path,
                    self.name(only)
                ));
                Found::At(only.clone())
            }
            _ => {
                match self.unsure.iter_mut().find(|u| u.path == r.path) {
                    Some(u) => {
                        u.spots.push((file, item));
                        // Only what suits every page.
                        u.candidates.retain(|c| same_name.contains(c));
                    }
                    None => self.unsure.push(Unsure {
                        path: r.path,
                        candidates: same_name,
                        spots: vec![(file, item)],
                    }),
                }
                Found::Nowhere
            }
        }
    }

    /// Point a page or a playlist's song at a file, unless it's `None`, and
    /// check the page's drawing.
    fn point(&mut self, file: usize, item: usize, target: Option<&Path>) {
        let f = &mut self.files[file];
        let old = match &mut f.doc {
            Doc::Song(s) => s.files_mut().nth(item),
            Doc::List(l) => l.songs.get_mut(item),
        }
        .expect("items are counted before they are used");
        if let Some(new) =
            target.map(|t| link(t, &f.path)).filter(|new| new != old)
        {
            // The full path is the same place, but too long to read.
            let line = format!(
                "{}  →  {}",
                old.path,
                new.relative.as_ref().unwrap_or(&new.path)
            );
            // Often all pages come from one PDF.
            if !f.changes.contains(&line) {
                f.changes.push(line);
            }
            *old = new;
        }
        let Doc::Song(song) = &mut f.doc else { return };
        // The recording comes after the pages.
        let Some(page) = song.pages.get(item) else {
            return;
        };
        match resize(page, &f.path, &self.library, &self.renderer) {
            Ok(Some((new, (w, h)))) => {
                song.pages[item].annotation = Some(new);
                f.changes.push(format!(
                    "Page {}: the drawing is {w} x {h}",
                    item + 1
                ));
                self.drawings += 1;
            }
            Ok(None) => {}
            Err(e) => self.problems.push(format!(
                "{}, page {}: {e}",
                song.path.display(),
                item + 1
            )),
        }
    }

    /// Settle the last of the `unsure`. `None` leaves the file missing.
    pub fn choose(&mut self, candidate: Option<usize>) {
        let Some(u) = self.unsure.pop() else { return };
        let target = candidate.and_then(|c| u.candidates.get(c));
        for (file, item) in u.spots {
            let who = self.name(&self.files[file].path);
            match target {
                Some(t) => {
                    self.by_name.push(format!(
                        "{who}: {}  →  {}",
                        u.path,
                        self.name(t)
                    ));
                    self.point(file, item, Some(t));
                }
                None => self.missing.push(format!("{who}: {}", u.path)),
            }
        }
    }

    fn changed(&self) -> impl Iterator<Item = &File> {
        self.files.iter().filter(|f| !f.changes.is_empty())
    }

    pub fn has_changes(&self) -> bool {
        self.changed().next().is_some()
    }

    pub fn summary(&self) -> String {
        let lists = self
            .changed()
            .filter(|f| matches!(f.doc, Doc::List(_)))
            .count();
        let songs = self.changed().count() - lists;
        let mut out = if songs + lists == 0 {
            "There is nothing to repair.".to_string()
        } else {
            format!(
                "{songs} song(s) and {lists} playlist(s) can be repaired. {} \
                 drawing(s) get their true size.",
                self.drawings
            )
        };
        // Often all pages come from one PDF.
        let files =
            |lines: &[String]| lines.iter().collect::<HashSet<_>>().len();
        for (n, what) in [
            (
                files(&self.by_name),
                "file(s) were found only by their name. Please check them.",
            ),
            (files(&self.missing), "missing file(s) can't be found."),
            (self.problems.len(), "other problem(s) need a look."),
        ] {
            if n > 0 {
                let _ = write!(out, "\n{n} {what}");
            }
        }
        out
    }

    /// Everything that was found, for the user to read.
    pub fn details(&self) -> Vec<String> {
        let mut out = vec![];
        for (title, lines) in [
            ("NOT FOUND", &self.missing),
            ("FOUND BY NAME", &self.by_name),
            ("OTHER PROBLEMS", &self.problems),
        ] {
            if !lines.is_empty() {
                out.push(title.to_string());
                let mut seen = HashSet::new();
                out.extend(
                    lines
                        .iter()
                        .filter(|l| seen.insert(*l))
                        .map(|l| format!("    {l}")),
                );
                out.push(String::new());
            }
        }
        if self.has_changes() {
            out.push("CHANGES".to_string());
        }
        for f in self.changed() {
            out.push(format!("    {}", self.name(&f.path)));
            out.extend(f.changes.iter().map(|c| format!("        {c}")));
        }
        out
    }

    /// Write the changes. The old files go to `backup` first, a folder that
    /// doesn't exist yet.
    pub fn apply(
        &self,
        backup: &Path,
        progress: impl Fn(f32),
    ) -> Result<Outcome> {
        let fail = |e: std::io::Error| {
            format!(
                "The old files can't be backed up, so nothing was \
                 changed.\n{}: {e}",
                backup.display()
            )
        };
        if backup.exists() {
            return Err(fail(std::io::ErrorKind::AlreadyExists.into()));
        }
        for f in self.changed() {
            let to = backup.join(self.backup_name(&f.path));
            std::fs::create_dir_all(to.parent().unwrap_or(backup))
                .map_err(fail)?;
            std::fs::write(&to, &f.old).map_err(fail)?;
        }
        std::fs::write(backup.join("report.txt"), self.details().join("\n"))
            .map_err(fail)?;
        let mut outcome = Outcome {
            files: 0,
            problems: vec![],
        };
        let total = self.changed().count() as f32;
        for (i, f) in self.changed().enumerate() {
            let xml = match &f.doc {
                Doc::Song(s) => s.to_xml(),
                Doc::List(l) => l.to_xml(),
            };
            let result = match std::fs::read(&f.path) {
                Ok(now) if now == f.old => {
                    model::write_file(&f.path, xml.as_bytes())
                }
                Ok(_) => Err(format!(
                    "{} was changed by another program meanwhile",
                    f.path.display()
                )),
                Err(e) => Err(format!("{}: {e}", f.path.display())),
            };
            match result {
                Ok(()) => outcome.files += 1,
                Err(e) => outcome.problems.push(e),
            }
            progress((i + 1) as f32 / total);
        }
        Ok(outcome)
    }

    /// The same folders as in the library, under the name of the library's
    /// folder.
    fn backup_name(&self, path: &Path) -> PathBuf {
        let roots = &self.library.roots;
        for (i, root) in roots.iter().enumerate() {
            if let Ok(inside) = path.strip_prefix(root) {
                let name = |r: &Path| {
                    r.file_name().map_or("library".into(), |n| {
                        n.to_string_lossy().into_owned()
                    })
                };
                let twice =
                    roots.iter().filter(|r| name(r) == name(root)).count() > 1;
                let folder = if twice {
                    format!("{} {}", name(root), i + 1)
                } else {
                    name(root)
                };
                return Path::new(&folder).join(inside);
            }
        }
        Path::new("other").join(path.file_name().unwrap_or_default())
    }
}

fn read(path: &Path) -> Result<File> {
    let old =
        std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let xml = std::str::from_utf8(&old)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let doc = if model::is_song(path) {
        Doc::Song(Song::parse(xml, path)?)
    } else {
        Doc::List(Playlist::parse(xml, path)?)
    };
    Ok(File {
        path: path.to_path_buf(),
        old,
        doc,
        changes: vec![],
    })
}

/// Every file in the library by its name in lower case.
fn names(library: &Library) -> HashMap<String, Vec<PathBuf>> {
    let mut names: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut dirs = library.roots.clone();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                dirs.push(path);
            } else {
                let same = names
                    .entry(entry.file_name().to_string_lossy().to_lowercase())
                    .or_default();
                // One library folder can be inside the other.
                if !same.contains(&path) {
                    same.push(path);
                }
            }
        }
    }
    for n in names.values_mut() {
        n.sort();
    }
    names
}

fn same_content(a: &Path, b: &Path) -> bool {
    let size = |p: &Path| p.metadata().map(|m| m.len()).ok();
    size(a) == size(b)
        && std::fs::read(a)
            .is_ok_and(|a| std::fs::read(b).is_ok_and(|b| a == b))
}

/// The page's drawing with its true size, or `None` if it has that already.
fn resize(
    page: &Page,
    song: &Path,
    library: &Library,
    renderer: &Renderer,
) -> Result<Option<(annot::Annotation, annot::Size)>> {
    let Some(old) = &page.annotation else {
        return Ok(None);
    };
    let before = renderer.prepare_page(page, song, library);
    // Without the page there's no telling how large its drawing is.
    if before.file.is_err() {
        return Ok(None);
    }
    let canvas = before.canvas();
    let Some(new) = annot::with_true_size(old, canvas)? else {
        return Ok(None);
    };
    let mut after = before.clone();
    after.annotation = Some(new.clone());
    let (w, h) = (
        COMPARED as u32,
        (COMPARED * canvas.1 / canvas.0).round() as u32,
    );
    let draw = |p| renderer.render(p, Layer::Annotation, w, h).map(|b| b.rgba);
    if after.canvas() != canvas || draw(&before)? != draw(&after)? {
        return Err("the size of the drawing can't be written without \
                    changing how it looks"
            .into());
    }
    Ok(Some((new, canvas)))
}

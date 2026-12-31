//! Everything that opens a file dialog or works with files outside the
//! library.

use crate::{tree::Node, with_state, App, Dialog, State};
use slint::ComponentHandle;
use std::path::{Path, PathBuf};
use virtmus_core::{
    annot,
    model::{self, Page, Song, PLAYLIST_EXT, SONG_EXT},
    render::{self, is_pdf, Layer},
    workspace::{parse_range, Item, Kind, ListId, SongId},
    Result,
};

pub enum Pick {
    Files,
    Folder,
    Save(String),
}

const SONG_FILES: Option<(&str, &[&str])> = Some(("Songs", &["xml"]));
const LIST_FILES: Option<(&str, &[&str])> = Some(("PlayLists", &["xml"]));

/// Where to put pages once they have been chosen.
#[derive(Clone)]
enum Target {
    Song(SongId),
    /// A new song in this file, for this playlist.
    New(PathBuf, ListId),
}

impl State {
    /// Show the system's file dialog, and call `then` unless it's cancelled.
    pub fn pick(
        &self,
        title: &str,
        what: Pick,
        dir: &Path,
        filter: Option<(&str, &[&str])>,
        then: impl FnOnce(&mut State, Vec<PathBuf>) + 'static,
    ) {
        let ui = self.ui();
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(title)
            .set_parent(&ui.window().window_handle());
        if dir.is_dir() {
            dialog = dialog.set_directory(dir);
        }
        if let Some((name, extensions)) = filter {
            dialog = dialog.add_filter(name, extensions);
        }
        let load = self.load;
        let result = slint::spawn_local(async move {
            let picked = match what {
                Pick::Files => dialog.pick_files().await,
                Pick::Folder => dialog.pick_folder().await.map(|f| vec![f]),
                Pick::Save(name) => dialog
                    .set_file_name(name)
                    .save_file()
                    .await
                    .map(|f| vec![f]),
            };
            let paths: Vec<PathBuf> = picked
                .unwrap_or_default()
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            if !paths.is_empty() {
                with_state(|s| {
                    // After a reload the songs `then` knows about may be
                    // others.
                    if s.load == load {
                        then(s, paths);
                    }
                });
            }
        });
        result.expect("dialogs are opened from the event loop");
    }

    /// Ask where to save. Adds the extension, and asks before overwriting
    /// because of that.
    fn pick_save(
        &self,
        title: &str,
        dir: &Path,
        name: String,
        ext: &'static str,
        then: impl FnOnce(&mut State, PathBuf) + 'static,
    ) {
        let filter = if ext == SONG_EXT {
            SONG_FILES
        } else {
            LIST_FILES
        };
        self.pick(title, Pick::Save(name), dir, filter, move |s, paths| {
            let chosen = &paths[0];
            let name = chosen
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if name.to_lowercase().ends_with(ext) {
                return then(s, chosen.clone()); // the system dialog asked
                                                // already
            }
            let path = chosen.with_file_name(format!(
                "{}{ext}",
                name.strip_suffix(".xml").unwrap_or(&name)
            ));
            if !path.exists() {
                return then(s, path);
            }
            let text =
                format!("{}\n\nOverwrite existing file?", path.display());
            s.ask(
                "Overwrite",
                &text,
                "warning",
                &["Yes", "No"],
                move |s, answer| {
                    if answer == 0 {
                        then(s, path);
                    }
                },
            );
        });
    }

    /// The playlist that new songs go into.
    fn target_list(&self) -> ListId {
        self.current
            .as_ref()
            .and_then(Node::list)
            .unwrap_or(self.ws.default_list())
    }

    pub fn new_playlist(&mut self) {
        let dir = self.settings.playlist_dir.clone();
        self.pick_save(
            "New PlayList",
            &dir,
            format!("New PlayList{PLAYLIST_EXT}"),
            PLAYLIST_EXT,
            |s, path| match s.ws.new_list(&path) {
                Ok(list) => {
                    s.status(format!("Created {}", path.display()));
                    s.select_one(Node::List { tag: None, list });
                }
                Err(e) => s.message(&e),
            },
        );
    }

    pub fn open_playlist(&mut self) {
        let dir = self.settings.playlist_dir.clone();
        self.pick(
            "Open PlayList",
            Pick::Files,
            &dir,
            LIST_FILES,
            super::State::open_files,
        );
    }

    pub fn new_song(&mut self, files: Vec<PathBuf>) {
        let list = self.target_list();
        let name = files
            .first()
            .and_then(|f| f.file_stem())
            .map_or("New Song".into(), |n| n.to_string_lossy());
        let dir = files
            .first()
            .and_then(|f| f.parent())
            .unwrap_or(&self.settings.song_dir)
            .to_path_buf();
        let name = format!("{name}{SONG_EXT}");
        self.pick_save("New Song", &dir, name, SONG_EXT, move |s, path| {
            s.add_files(files, Target::New(path, list), vec![], vec![]);
        });
    }

    pub fn open_song(&mut self) {
        let dir = self.settings.song_dir.clone();
        self.pick("Open Song", Pick::Files, &dir, SONG_FILES, |s, paths| {
            s.open_files(paths);
        });
    }

    /// Open songs and playlists. Anything else becomes a new song.
    pub fn open_files(&mut self, files: Vec<PathBuf>) {
        let list = self.target_list();
        let (mut pages, mut problems, mut show) = (vec![], vec![], None);
        for path in files {
            if model::is_playlist(&path) {
                match self.ws.open_list(&path) {
                    Ok(list) => show = Some(Node::List { tag: None, list }),
                    Err(e) => problems.push(e),
                }
            } else if model::is_song(&path) {
                match self.ws.open_song(&path) {
                    Ok(song) => {
                        self.ws.insert(list, Item::Song(song), None);
                        show = self.song_node(list, song);
                    }
                    Err(e) => problems.push(e),
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
            {
                problems.push(format!(
                    "{} is neither a song nor a playlist",
                    path.display()
                ));
            } else if path.exists() {
                pages.push(path);
            } else {
                problems.push(format!("{} doesn't exist", path.display()));
            }
        }
        match show {
            Some(node) => self.select_one(node),
            None => self.refresh(),
        }
        if !problems.is_empty() {
            self.message(&problems.join("\n"));
        } else if !pages.is_empty() {
            self.new_song(pages);
        }
    }

    /// Files from the command line. Unlike dropped files these don't ask for a
    /// place to save.
    pub fn open_arguments(&mut self, files: Vec<PathBuf>) {
        let (known, others): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|p| {
                model::is_song(p) || model::is_playlist(p) || !p.is_file()
            });
        let mut songs: Vec<(PathBuf, Vec<Page>)> = vec![];
        let mut problems = vec![];
        for path in others {
            let path = model::real_path(&path).unwrap_or(path);
            if is_pdf(&path) {
                match self.renderer.pdf_page_count(&path) {
                    Ok(n) => songs.push((
                        path.clone(),
                        (0..n).map(|i| Page::new(&path, i)).collect(),
                    )),
                    Err(e) => problems.push(e),
                }
            } else {
                // Pictures given together are the pages of one song.
                match songs.iter_mut().find(|s| !is_pdf(&s.0)) {
                    Some(s) => s.1.push(Page::new(&path, 0)),
                    None => {
                        songs.push((path.clone(), vec![Page::new(&path, 0)]));
                    }
                }
            }
        }
        let list = self.ws.default_list();
        for (path, pages) in songs {
            match self.ws.temporary_song(Song {
                path: path.with_extension(&SONG_EXT[1..]),
                pages,
                ..Default::default()
            }) {
                Ok(song) => {
                    self.ws.insert(list, Item::Song(song), None);
                    if let Some(node) = self.song_node(list, song) {
                        self.select_one(node);
                    }
                }
                Err(e) => problems.push(e),
            }
        }
        if !known.is_empty() {
            self.open_files(known);
        }
        if !problems.is_empty() {
            self.message(&problems.join("\n"));
        }
    }

    pub fn add_pages(&mut self) {
        let Some(song) = self.current.as_ref().and_then(Node::song) else {
            return;
        };
        let dir = self
            .ws
            .song(song)
            .path
            .parent()
            .map_or(self.settings.song_dir.clone(), Into::into);
        self.pick("Add Pages", Pick::Files, &dir, None, move |s, files| {
            s.add_files(files, Target::Song(song), vec![], vec![]);
        });
    }

    pub fn drop_pages_on(&mut self, song: SongId, files: Vec<PathBuf>) {
        self.add_files(files, Target::Song(song), vec![], vec![]);
    }

    /// Turn files into pages, asking which pages of each PDF to use.
    fn add_files(
        &mut self,
        mut files: Vec<PathBuf>,
        target: Target,
        mut pages: Vec<Page>,
        mut problems: Vec<String>,
    ) {
        while !files.is_empty() {
            let path = files.remove(0);
            if path.is_dir() {
                let entries = std::fs::read_dir(&path)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path());
                let hidden = |p: &PathBuf| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
                };
                let usable =
                    |p: &PathBuf| p.is_dir() || is_pdf(p) || image_file(p);
                let mut inside: Vec<_> = entries
                    .filter(|p| !hidden(p) && usable(p) && !p.is_symlink())
                    .collect();
                inside.sort();
                files.splice(0..0, inside);
                continue;
            }
            let source = model::real_path(&path).unwrap_or(path.clone());
            if !is_pdf(&path) {
                if image_file(&path) {
                    pages.push(Page::new(&source, 0));
                } else {
                    problems.push(format!(
                        "{} is not a PDF or a picture",
                        path.display()
                    ));
                }
                continue;
            }
            match self.renderer.pdf_page_count(&path) {
                Ok(1) => pages.push(Page::new(&source, 0)),
                Ok(n) => {
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let text = format!("{name}\n\nPage range?");
                    return self.input(
                        "Add Pages",
                        &text,
                        &format!("1-{n}"),
                        move |s, range| {
                            let Some(range) = range else { return };
                            pages.extend(
                                parse_range(&range, n)
                                    .into_iter()
                                    .map(|p| Page::new(&source, p - 1)),
                            );
                            s.add_files(files, target, pages, problems);
                        },
                    );
                }
                Err(e) => problems.push(e),
            }
        }
        match target {
            Target::Song(song) => {
                let first = pages.first().map(|p| p.uid);
                if !pages.is_empty() {
                    // After the selected page, or at the end.
                    let at = self.current_page().filter(|p| p.0 == song);
                    let at = at
                        .and_then(|(s, uid)| self.ws.page(s, uid))
                        .map(|(i, _)| i + 1);
                    self.ws.edit_song(song, |s| {
                        let at = at.unwrap_or(s.pages.len());
                        s.pages.splice(at..at, pages);
                    });
                }
                self.show_song(Some(song));
                if let Some(uid) = first {
                    self.select_page(song, uid);
                }
                self.refresh();
            }
            Target::New(path, list) => match self.ws.new_song(Song {
                path,
                pages,
                ..Default::default()
            }) {
                Ok(song) => {
                    self.ws.insert(list, Item::Song(song), None);
                    if let Some(node) = self.song_node(list, song) {
                        self.select_one(node);
                    }
                    self.status(format!(
                        "Saved song to {}",
                        self.ws.song(song).path.display()
                    ));
                }
                Err(e) => problems.push(e),
            },
        }
        if !problems.is_empty() {
            self.message(&problems.join("\n"));
        }
    }

    pub fn save_song_as(&mut self) {
        let Some(id) = self.current.as_ref().and_then(Node::song) else {
            return;
        };
        let path = self.ws.song(id).path.clone();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let dir = path
            .parent()
            .unwrap_or(&self.settings.song_dir)
            .to_path_buf();
        self.pick_save(
            "Save Song As",
            &dir,
            name,
            SONG_EXT,
            move |s, path| {
                match s.ws.save_song_as(id, &path) {
                    Ok(()) => {
                        s.status(format!("Saved song to {}", path.display()));
                    }
                    Err(e) => s.message(&e),
                }
                s.refresh();
                s.show_song(Some(id));
            },
        );
    }

    // ---- External annotation editor

    pub fn edit_annotations(&mut self) {
        let Some((song, uid)) = self.current_page() else {
            return;
        };
        let Some(source) = self.editor_source() else {
            return;
        };
        let editor = self.settings.svg_editor.clone();
        if !editor.exists() {
            return self.message(
                "Please select an SVG editor in Tools > Options.\n\n\
                 Inkscape is a free one: https://inkscape.org/",
            );
        }
        if let Err(e) = &source.file {
            return self.message(&e.clone());
        }
        self.status(
            "The annotations are open in the SVG editor. Save and close it \
             when done.",
        );
        let renderer = self.renderer.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<_> {
                let dir = std::env::temp_dir()
                    .join(format!("virtmus-{}-{uid}", std::process::id()));
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let canvas = source.canvas();
                let (w, h) =
                    (canvas.0.round() as u32, canvas.1.round() as u32);
                let picture = renderer.render(&source, Layer::Page, w, h)?;
                render::write_jpg(picture, &dir.join("page.jpg"))?;
                let file = dir.join("annotations.svg");
                let sent = annot::with_background(
                    source.annotation.as_ref(),
                    canvas,
                    "page.jpg",
                )?;
                std::fs::write(&file, &sent).map_err(|e| e.to_string())?;
                run_and_wait(&editor, &file)?;
                let back = std::fs::read_to_string(&file)
                    .map_err(|e| e.to_string())?;
                let _ = std::fs::remove_dir_all(&dir);
                if back == sent {
                    Ok(None)
                } else {
                    annot::from_editor(&back, canvas).map(Some)
                }
            })();
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| match result {
                    Ok(Some(new)) => {
                        s.annotate(song, uid, new);
                        s.status("Annotations updated");
                    }
                    Ok(None) => s.status("The annotations weren't changed"),
                    Err(e) => s.message(&e),
                });
            });
        });
    }

    // ---- PDF to JPG

    /// The PDF, if all pages of the song come from the same one.
    pub fn only_pdf(&self, song: SongId) -> Option<PathBuf> {
        let song = self.ws.song(song);
        let first = song.pages.first()?;
        let file = |p: &Page| self.ws.library.resolve(&p.source, &song.path);
        let pdf = file(first).filter(|_| first.is_pdf())?;
        // The same file can be written in more than one way.
        let same = |p: &Page| {
            p.source == first.source || file(p).as_ref() == Some(&pdf)
        };
        song.pages.iter().all(same).then_some(pdf)
    }

    pub fn pdf_to_jpg(&mut self) {
        let Some(song) = self.current.as_ref().and_then(Node::song) else {
            return;
        };
        let Some(pdf) = self.only_pdf(song) else {
            return self.message(
                "Only songs whose pages all come from one PDF can be \
                 converted.",
            );
        };
        if self.ws.is_dirty() {
            return self.message(
                "Unsaved changes exist. Please save all changes first.",
            );
        }
        let entry = self.current.as_ref().and_then(Node::entry);
        let dir = pdf.parent().unwrap_or(Path::new("")).to_path_buf();
        self.pick(
            "Folder for the JPG files",
            Pick::Folder,
            &dir,
            None,
            move |s, dirs| {
                let to = dirs[0].clone();
                let same = pdf.parent().and_then(|p| model::real_path(p).ok())
                    == model::real_path(&to).ok();
                if same {
                    return s.convert_check(song, pdf, to, entry, false);
                }
                let text = "Move the PDF and the song to the new folder too?";
                s.ask(
                    "Convert to JPG",
                    text,
                    "question",
                    &["Yes", "No", "Cancel"],
                    move |s, answer| {
                        if answer == 0 || answer == 1 {
                            s.convert_check(song, pdf, to, entry, answer == 0);
                        }
                    },
                );
            },
        );
    }

    fn convert_check(
        &mut self,
        song: SongId,
        pdf: PathBuf,
        to: PathBuf,
        entry: Option<(ListId, u64)>,
        move_too: bool,
    ) {
        let stem = pdf
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let jpg = move |page: &Page| {
            to.join(format!("{stem}-{:03}.jpg", page.page_num))
        };
        let source = self.ws.song(song).clone();
        let song_file = source
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let song_stem = song_file.strip_suffix(SONG_EXT).unwrap_or(&song_file);
        let folder = jpg(&source.pages[0])
            .parent()
            .unwrap_or(Path::new(""))
            .to_path_buf();
        let new_path = folder.join(format!("{song_stem}-jpg{SONG_EXT}"));
        let moves: Vec<(PathBuf, PathBuf)> = [&pdf, &source.path]
            .into_iter()
            .filter(|_| move_too)
            .map(|from| {
                (
                    from.clone(),
                    folder.join(from.file_name().unwrap_or_default()),
                )
            })
            .collect();
        if let Some((_, to)) =
            moves.iter().find(|(from, to)| from != to && to.exists())
        {
            return self.message(&format!(
                "{} already exists. Nothing was converted.",
                to.display()
            ));
        }
        let existing = source
            .pages
            .iter()
            .map(&jpg)
            .chain([new_path.clone()])
            .filter(|p| p.exists())
            .count();
        let go = move |s: &mut State, overwrite: bool| {
            let files = source.pages.iter().map(&jpg).collect();
            s.convert(song, source, files, new_path, moves, entry, overwrite);
        };
        if existing == 0 {
            return go(self, true);
        }
        let text = format!(
            "{existing} of the files to write exist already. Overwrite \
             them?\n\n\"No\" keeps the pictures that are there."
        );
        self.ask(
            "Convert to JPG",
            &text,
            "warning",
            &["Yes", "No", "Cancel"],
            move |s, answer| {
                if answer == 0 || answer == 1 {
                    go(s, answer == 0);
                }
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn convert(
        &mut self,
        id: SongId,
        source: Song,
        files: Vec<PathBuf>,
        new_path: PathBuf,
        moves: Vec<(PathBuf, PathBuf)>,
        entry: Option<(ListId, u64)>,
        overwrite: bool,
    ) {
        self.show_dialog(
            Dialog::Progress,
            "Convert to JPG",
            &format!("Converting {}", source.display_name()),
            &[],
            "",
        );
        let (renderer, library) =
            (self.renderer.clone(), self.ws.library.clone());
        std::thread::spawn(move || {
            let total = files.len();
            let result = (|| -> Result<Vec<Page>> {
                let mut written = std::collections::HashSet::new();
                let mut pages = vec![];
                for (i, (page, prepared)) in source
                    .pages
                    .iter()
                    .zip(renderer.prepare(&source, &library))
                    .enumerate()
                {
                    let canvas = prepared.canvas();
                    // A page can be in a song more than once, but there's one
                    // picture of it.
                    if written.insert(&files[i])
                        && (overwrite || !files[i].exists())
                    {
                        let (w, h) =
                            (canvas.0.round() as u32, canvas.1.round() as u32);
                        render::write_jpg(
                            renderer.render(&prepared, Layer::Page, w, h)?,
                            &files[i],
                        )?;
                    }
                    let mut new = Page::new(&files[i], 0);
                    (new.name, new.rotation) =
                        (page.name.clone(), page.rotation);
                    // The picture has the size of the canvas, so annotations
                    // fit as they are.
                    let size = image_size(&files[i]);
                    new.annotation = page
                        .annotation
                        .clone()
                        .filter(|_| size == Some(canvas));
                    if page.annotation.is_some() && new.annotation.is_none() {
                        return Err(format!(
                            "{} has another size, so the annotations would \
                             be in the wrong place. Convert again and \
                             overwrite it.",
                            files[i].display()
                        ));
                    }
                    pages.push(new);
                    let done = (i + 1) as f32 / total as f32;
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            s.ui().global::<App>().set_progress(done);
                        });
                    });
                }
                Ok(pages)
            })();
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.close_dialog();
                    let done = result.and_then(|pages| {
                        s.converted(
                            id, &source, pages, new_path, &moves, entry,
                            overwrite,
                        )
                    });
                    match done {
                        Ok(()) => s.status(format!(
                            "Converted {total} page(s) to JPG"
                        )),
                        Err(e) => s.message(&e),
                    }
                    s.refresh();
                });
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn converted(
        &mut self,
        id: SongId,
        source: &Song,
        pages: Vec<Page>,
        new_path: PathBuf,
        moves: &[(PathBuf, PathBuf)],
        entry: Option<(ListId, u64)>,
        overwrite: bool,
    ) -> Result<()> {
        if new_path.exists() && !overwrite {
            return Err(format!(
                "{} was kept, so the pictures aren't in a song yet.",
                new_path.display()
            ));
        }
        let mut track = source.track.clone();
        if let Some(t) = &mut track {
            if let Some(f) = self.ws.library.resolve(&t.file, &source.path) {
                t.file = f.as_path().into();
            }
        }
        let new = self.ws.new_song(Song {
            path: new_path,
            name: Some(format!("{} JPG", source.display_name())),
            tags: source.tags.clone(),
            notes: source.notes.clone(),
            track,
            pages,
        })?;
        // Next to the original in the playlist.
        let (list, at) = match entry {
            Some((list, entry)) => (
                list,
                self.ws
                    .list(list)
                    .and_then(|l| l.position(entry))
                    .map(|i| i + 1),
            ),
            None => (self.target_list(), None),
        };
        self.ws.insert(list, Item::Song(new), at);
        if let [(pdf, pdf_to), (_, song_to)] = moves {
            for (from, to) in moves.iter().filter(|(from, to)| from != to) {
                move_file(from, to)?;
            }
            self.ws.files_moved((pdf, pdf_to), id, song_to);
        }
        self.save_all();
        Ok(())
    }

    pub fn song_node(&self, list: ListId, song: SongId) -> Option<Node> {
        let l = self.ws.list(list)?;
        let e = l.items.iter().rfind(|e| e.item == Item::Song(song))?;
        let parent = crate::tree::Parent::List {
            tag: None,
            list,
            entry: e.uid,
        };
        Some(Node::Song { parent, song })
    }

    pub fn is_all_songs(&self, list: ListId) -> bool {
        self.ws.list(list).is_some_and(|l| l.kind == Kind::AllSongs)
    }
}

fn image_size(path: &Path) -> Option<(f32, f32)> {
    render::image_size(path).ok()
}

fn image_file(path: &Path) -> bool {
    render::image_size(path).is_ok()
}

/// Works across disks too.
fn move_file(from: &Path, to: &Path) -> Result<()> {
    if to.exists() {
        return Err(format!("{} already exists", to.display()));
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let fail =
        |e: std::io::Error| format!("Can't move {}: {e}", from.display());
    std::fs::copy(from, to).map_err(fail)?;
    std::fs::remove_file(from).map_err(fail)
}

fn run_and_wait(program: &Path, file: &Path) -> Result<()> {
    let mut command = if program.extension().is_some_and(|e| e == "app") {
        // A macOS app bundle: a new instance, and wait until it quits.
        let mut c = std::process::Command::new("/usr/bin/open");
        c.args(["-W", "-n", "-a"]).arg(program);
        c
    } else {
        std::process::Command::new(program)
    };
    let status = command
        .arg(file)
        .status()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{} stopped with {status}", program.display()))
    }
}

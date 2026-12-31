//! What the menus, toolbar and trees do.

use crate::{
    files::Pick,
    play::Along,
    tree::{find, find_next, Node, Parent, Search},
    usage::Upload,
    App, Can, Dialog, NodeKind, Property, State,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::path::{Path, PathBuf};
use virtmus_core::{
    model::{self, Page},
    track::{clock, number_of},
    workspace::{Entry, Item, Kind, ListId, SongId},
};

/// Set after cutting or copying. Pages are copies, so they can be pasted into
/// any song.
#[derive(Clone, Default)]
pub enum Clipboard {
    #[default]
    Empty,
    Songs(Vec<SongId>),
    Pages(Vec<Page>),
}

pub struct Drag {
    nodes: Vec<Node>,
    copy: bool,
    target: Option<Drop>,
}

#[derive(Clone)]
enum Drop {
    /// Into a playlist, before this position or at the end.
    List(ListId, Option<usize>),
    Song(SongId, Option<usize>),
}

/// A line in the Properties window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    Name,
    Tags,
    Notes,
    /// When the music turns to this place in the song.
    Turn(f32),
    Fixed,
}

/// What someone means by a path they typed or pasted: maybe with quotes,
/// spaces around it, or `~`.
fn typed_path(text: &str) -> PathBuf {
    let text = text.trim();
    let quoted =
        |q: char| text.strip_prefix(q).and_then(|t| t.strip_suffix(q));
    let path = Path::new(quoted('"').or_else(|| quoted('\'')).unwrap_or(text));
    match (path.strip_prefix("~"), std::env::home_dir()) {
        (Ok(rest), Some(home)) if rest.as_os_str().is_empty() => home,
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.components().collect(), // without a slash at the end
    }
}

impl State {
    pub fn command(&mut self, command: &str) {
        self.usage.command(command);
        self.commit_property();
        if self.live.is_some() {
            // Menu shortcuts still work while performing.
            return match command {
                "exit" => self.exit(),
                "leave-live" => self.stop_live(),
                "go-live" => self.first_page(),
                "play-along" => self.turn(true),
                _ => {}
            };
        }
        if self.ui().global::<App>().get_dialog() != Dialog::None
            && !command.starts_with("choose-")
            && command != "inkscape"
        {
            return;
        }
        match command {
            "go-live" => self.start_live(false),
            "play-along" => self.start_live(true),
            "track-choose" | "track-record" | "track-edit"
            | "track-remove" => {
                let song = self.current.as_ref().and_then(Node::song);
                let Some(song) = song else { return };
                match command {
                    "track-choose" => self.choose_track(song),
                    "track-record" => self.record_turns(song),
                    "track-edit" => self.edit_turns(song),
                    _ => self.remove_track(song),
                }
            }
            "exit" => self.exit(),
            "options" => self.show_options(),
            "choose-playlist-dir" => {
                let dir = self.settings.playlist_dir.clone();
                self.pick(
                    "PlayList Directory",
                    Pick::Folder,
                    &dir,
                    None,
                    |s, p| {
                        s.ui().global::<App>().set_playlist_dir(
                            p[0].to_string_lossy().as_ref().into(),
                        );
                    },
                );
            }
            "choose-song-dir" => {
                let dir = self.settings.song_dir.clone();
                self.pick(
                    "Songs Directory",
                    Pick::Folder,
                    &dir,
                    None,
                    |s, p| {
                        s.ui().global::<App>().set_song_dir(
                            p[0].to_string_lossy().as_ref().into(),
                        );
                    },
                );
            }
            "choose-svg-editor" => {
                let dir = self
                    .settings
                    .svg_editor
                    .parent()
                    .unwrap_or("/Applications".as_ref())
                    .to_path_buf();
                self.pick("SVG Editor", Pick::Files, &dir, None, |s, p| {
                    s.ui().global::<App>().set_svg_editor(
                        p[0].to_string_lossy().as_ref().into(),
                    );
                });
            }
            "inkscape" => self.browse("https://inkscape.org/"),
            "help" => self.browse("http://virtmus.com/"),
            "samples" => self.add_samples(),
            "remove-samples" => self.remove_samples(),
            "update" => self.check_for_update(),
            "about" => {
                self.show_dialog(
                    Dialog::About,
                    "About VirtMus",
                    "",
                    &["Close"],
                    "",
                );
                self.answer = None;
            }
            "save-all" => {
                self.save_all();
            }
            "repair" => self.repair(),
            "refresh" => self.when_saved(
                "Save all changes before loading new playlists?",
                |s| s.reload(|_| {}),
            ),
            "playlist-new" => self.new_playlist(),
            "playlist-open" => self.open_playlist(),
            "playlist-save" => {
                for list in self.selected_lists() {
                    let result = self.ws.save_list(list);
                    self.report(result, "Saved the playlist");
                }
            }
            "playlist-revert" => {
                for list in self.selected_lists() {
                    let result = self.ws.revert_list(list);
                    self.report(result, "Reverted to the saved playlist");
                }
                self.drop_dead_selection();
            }
            "playlist-delete" => self.delete_playlists(),
            "song-new" => self.new_song(vec![]),
            "song-open" => self.open_song(),
            "song-save" => {
                for song in self.selected_songs() {
                    let result = self.ws.save_song(song);
                    let text = format!(
                        "Saved song to {}",
                        self.ws.song(song).path.display()
                    );
                    self.report(result, &text);
                }
            }
            "song-save-as" => self.save_song_as(),
            "song-remove" => self.remove_songs(),
            "pdf2jpg" => self.pdf_to_jpg(),
            "pages-add" => self.add_pages(),
            "page-clone" => {
                self.copy_pages(true);
            }
            "pages-remove" => self.remove_pages(),
            "annotations-edit" => self.edit_annotations(),
            "annotations-clear" => {
                if let Some((song, uid)) = self.current_page() {
                    self.deselect();
                    self.annotate(song, uid, None);
                }
            }
            "rename" => self.rename(),
            "undo" => self.undo(),
            "redo" => self.redo(),
            "mark-delete" => self.delete_mark(),
            "zoom-fit" => self.zoom_to_fit(),
            "copy" => self.copy(),
            "cut" => {
                self.copy();
                match self.current {
                    Some(Node::Page { .. }) => self.remove_pages(),
                    _ => self.remove_songs(),
                }
            }
            "paste" => self.paste(),
            "move-up" => self.move_by(-1),
            "move-down" => self.move_by(1),
            _ => eprintln!("Unknown command {command}"),
        }
    }

    pub fn browse(&mut self, url: &str) {
        if let Err(e) = open::that_detached(url) {
            self.message(&format!("Can't open {url}: {e}"));
        }
    }

    fn report(&mut self, result: Result<(), String>, ok: &str) {
        match result {
            Ok(()) => self.status(ok),
            Err(e) => self.message(&e),
        }
        self.refresh();
    }

    /// Returns whether everything was saved.
    pub fn save_all(&mut self) -> bool {
        self.commit_property();
        let (saved, problems) = self.ws.save_all();
        self.refresh();
        if problems.is_empty() {
            self.status(format!("Save All finished. Saved {saved} file(s)."));
            return true;
        }
        self.message(&format!(
            "These files were not saved:\n\n{}",
            problems.join("\n")
        ));
        false
    }

    // ---- What's selected

    pub fn selected_lists(&self) -> Vec<ListId> {
        let mut out = vec![];
        for n in &self.selection {
            if let Node::List { list, .. } = n {
                if !out.contains(list) {
                    out.push(*list);
                }
            }
        }
        out
    }

    fn selected_songs(&self) -> Vec<SongId> {
        let mut out = vec![];
        for id in self.selection.iter().filter_map(Node::song) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    /// Selected pages in the order of the song.
    fn selected_pages(&self) -> Vec<(SongId, u64)> {
        let mut pages: Vec<_> =
            self.selection.iter().filter_map(Node::page).collect();
        pages.sort_by_key(|(song, uid)| {
            (*song, self.ws.page(*song, *uid).map(|p| p.0))
        });
        pages.dedup();
        pages
    }

    /// The first selected list is a normal one that can be changed.
    fn is_normal(&self, list: ListId) -> bool {
        self.ws.list(list).is_some_and(|l| l.kind == Kind::Normal)
    }

    pub fn refresh_commands(&mut self) {
        let lists = self.selected_lists();
        let normal =
            !lists.is_empty() && lists.iter().all(|l| self.is_normal(*l));
        let songs = self.selected_songs();
        let song = self.current.as_ref().and_then(Node::song);
        let page = self.current_page().is_some();
        let removable = self
            .selection
            .iter()
            .filter_map(Node::entry)
            .any(|(l, _)| !self.is_all_songs(l));
        let listed = self
            .current
            .as_ref()
            .and_then(Node::entry)
            .is_some_and(|(l, _)| !self.is_all_songs(l));
        let changed = |l: &ListId| self.ws.list(*l).is_some_and(|l| l.dirty);
        let list = self.current.as_ref().and_then(Node::list);
        let can = Can {
            playlist_save: normal && lists.iter().any(changed),
            playlist_revert: normal && lists.iter().any(changed),
            playlist_delete: normal,
            song_save: songs.iter().any(|s| self.ws.song_dirty(*s)),
            song_save_as: song.is_some(),
            song_remove: removable,
            pdf2jpg: song.is_some_and(|s| {
                let pages = &self.ws.song(s).pages;
                let name =
                    |p: &Page| model::file_name(&p.source.path).to_string();
                pages.first().is_some_and(|f| {
                    f.is_pdf() && pages.iter().all(|p| name(p) == name(f))
                })
            }),
            pages_add: song.is_some(),
            page,
            rename: normal || song.is_some(),
            save_all: self.ws.is_dirty(),
            go_live: match &self.current {
                Some(Node::List { list, .. }) => self
                    .ws
                    .list(*list)
                    .is_some_and(|l| l.song_ids().next().is_some()),
                Some(Node::Missing { .. }) | None => false,
                Some(n) => {
                    n.song().is_none_or(|s| !self.ws.song(s).pages.is_empty())
                }
            },
            play_along: self.live_songs().into_iter().any(|s| {
                let s = self.ws.song(s);
                s.track.is_some() && !s.pages.is_empty()
            }),
            song: song.is_some(),
            track: song.is_some_and(|s| self.ws.song(s).track.is_some()),
            undo: self.can_undo(),
            redo: self.can_redo(),
            copy: song.is_some(),
            cut: page || removable,
            paste: match &self.clipboard {
                Clipboard::Empty => false,
                Clipboard::Songs(_) => {
                    list.is_some_and(|l| !self.is_all_songs(l))
                }
                Clipboard::Pages(_) => song.is_some(),
            },
            r#move: page || listed,
        };
        let node = match &self.current {
            None | Some(Node::Missing { .. }) => NodeKind::None,
            Some(Node::Tag(_)) => NodeKind::Tag,
            Some(Node::Page { .. }) => NodeKind::Page,
            Some(Node::Song { .. }) => {
                if listed {
                    NodeKind::ListedSong
                } else {
                    NodeKind::Song
                }
            }
            Some(Node::List { list, .. }) => {
                match self.ws.list(*list).map(|l| l.kind) {
                    Some(Kind::Default) => NodeKind::DefaultList,
                    Some(Kind::AllSongs) => NodeKind::AllSongs,
                    _ => NodeKind::Playlist,
                }
            }
        };
        let ui = self.ui();
        ui.global::<App>().set_can(can);
        ui.global::<App>().set_node(node);
    }

    /// Forget selected items that don't exist any more.
    fn drop_dead_selection(&mut self) {
        self.refresh();
        let tree = &self.trees[self.tree];
        let alive: Vec<_> = self
            .selection
            .iter()
            .filter(|n| tree.position(n).is_some())
            .cloned()
            .collect();
        let current = self
            .current
            .clone()
            .filter(|n| alive.contains(n))
            .or_else(|| alive.last().cloned());
        self.set_selection(alive, current);
    }

    // ---- Trees

    pub fn tree_press(
        &mut self,
        tree: i32,
        row: i32,
        right: bool,
        toggle: bool,
        range: bool,
    ) {
        self.end_search();
        let tree = tree as usize;
        let node = self.trees[tree].nodes.get(row as usize).cloned();
        let Some(node) = node else {
            self.tree = tree;
            return self.set_selection(vec![], None);
        };
        let already = self.tree == tree && self.selection.contains(&node);
        if already && (right || (!toggle && !range)) {
            // Keep a multiple selection: this may be the start of a drag, or
            // open a menu.
            let selection = self.selection.clone();
            if self.current.as_ref() != Some(&node) {
                self.set_selection(selection, Some(node));
            }
            return;
        }
        self.pick_row(tree, node, toggle && !right, range && !right);
    }

    fn pick_row(
        &mut self,
        tree: usize,
        node: Node,
        toggle: bool,
        range: bool,
    ) {
        let mut selection = if self.tree == tree {
            self.selection.clone()
        } else {
            vec![]
        };
        // Only items of the same kind can be selected together.
        selection.retain(|n| n.same_kind(&node));
        self.tree = tree;
        if range {
            let nodes = &self.trees[tree].nodes;
            let at = |n: &Node| nodes.iter().position(|m| m == n);
            if let (Some(a), Some(b)) =
                (self.anchor.as_ref().and_then(at), at(&node))
            {
                let between = &nodes[a.min(b)..=a.max(b)];
                let selection = between
                    .iter()
                    .filter(|n| n.same_kind(&node))
                    .cloned()
                    .collect();
                return self.set_selection(selection, Some(node));
            }
        }
        if toggle {
            match selection.iter().position(|n| *n == node) {
                Some(i) => {
                    selection.remove(i);
                }
                None => selection.push(node.clone()),
            }
            let current = if selection.contains(&node) {
                Some(node.clone())
            } else {
                selection.last().cloned()
            };
            self.anchor = Some(node);
            return self.set_selection(selection, current);
        }
        self.anchor = Some(node.clone());
        self.set_selection(vec![node.clone()], Some(node));
    }

    /// A press that turned out not to be a drag: reduce a multiple selection
    /// to this row.
    pub fn tree_click(
        &mut self,
        tree: i32,
        row: i32,
        toggle: bool,
        range: bool,
    ) {
        if !toggle && !range && self.selection.len() > 1 {
            if let Some(node) =
                self.trees[tree as usize].nodes.get(row as usize).cloned()
            {
                self.pick_row(tree as usize, node, false, false);
            }
        }
    }

    pub fn tree_expand(&mut self, tree: i32, row: i32) {
        let tree = &mut self.trees[tree as usize];
        if let Some(node) = tree.nodes.get(row as usize).cloned() {
            if !tree.expanded.remove(&node) {
                tree.expanded.insert(node);
            }
            self.refresh();
        }
    }

    pub fn tree_key(&mut self, tree: i32, key: &str, typing: bool) -> bool {
        use slint::platform::Key;
        let index = tree as usize;
        if typing && self.search_key(index, key) {
            return true;
        }
        let is = |k: Key| key == slint::SharedString::from(k).as_str();
        let current = self.current.clone().filter(|_| self.tree == index);
        let row = current.as_ref().and_then(|n| self.trees[index].position(n));
        let last = self.trees[index].nodes.len().saturating_sub(1);
        let open = current
            .as_ref()
            .is_some_and(|n| self.trees[index].expanded.contains(n));
        let to = match row {
            _ if is(Key::Home) => 0,
            _ if is(Key::End) => last,
            None if is(Key::DownArrow) || is(Key::UpArrow) => 0,
            Some(r) if is(Key::DownArrow) => (r + 1).min(last),
            Some(r) if is(Key::UpArrow) => r.saturating_sub(1),
            Some(r) if is(Key::RightArrow) => {
                let expandable =
                    slint::Model::row_data(&*self.trees[index].rows, r)
                        .is_some_and(|t| t.expandable);
                if expandable && !open {
                    self.tree_expand(tree, r as i32);
                    return true;
                }
                if expandable {
                    (r + 1).min(last)
                } else {
                    r
                }
            }
            Some(r) if is(Key::LeftArrow) => {
                if open {
                    self.tree_expand(tree, r as i32);
                    return true;
                }
                let parent = current.as_ref().and_then(Node::parent);
                parent
                    .and_then(|p| self.trees[index].position(&p))
                    .unwrap_or(r)
            }
            Some(r) if is(Key::Return) => {
                self.tree_expand(tree, r as i32);
                return true;
            }
            _ => return false,
        };
        if let Some(node) = self.trees[index].nodes.get(to).cloned() {
            self.pick_row(index, node, false, false);
            self.reveal_current();
        }
        true
    }

    /// Typing a name jumps to it. Returns whether the key was used for that.
    fn search_key(&mut self, tree: usize, key: &str) -> bool {
        use slint::platform::Key;
        let is = |k: Key| key == slint::SharedString::from(k).as_str();
        // Slint has control characters and private ones for keys that don't
        // write anything.
        let writes = !key.is_empty()
            && !key.chars().any(|c| {
                c.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&c)
            });
        let row = self
            .current
            .as_ref()
            .filter(|_| self.tree == tree)
            .and_then(|n| self.trees[tree].position(n));
        let Some(mut search) = self.search.take().filter(|s| s.tree == tree)
        else {
            if !writes || key == " " {
                return false;
            }
            self.search = Some(Search {
                tree,
                text: String::new(),
                from: row.unwrap_or(0),
            });
            return self.search_key(tree, key);
        };
        let step = is(Key::DownArrow) || is(Key::UpArrow);
        if writes {
            search.text += key;
        } else if is(Key::Backspace) {
            search.text.pop();
        } else if !step {
            if [Key::Shift, Key::ShiftR, Key::CapsLock, Key::Alt, Key::AltGr]
                .into_iter()
                .any(is)
            {
                self.search = Some(search);
                return false;
            }
            self.end_search();
            // Other keys do what they always do.
            return is(Key::Escape) || is(Key::Return);
        }
        if search.text.is_empty() {
            self.end_search();
            return true;
        }
        let rows: Vec<_> = slint::Model::iter(&*self.trees[tree].rows)
            .map(|r| r.name)
            .collect();
        let names = rows.iter().map(slint::SharedString::as_str);
        let found = if step {
            let found = find_next(
                names,
                &search.text,
                row.unwrap_or(0),
                is(Key::DownArrow),
            );
            search.from = found.unwrap_or(search.from);
            found
        } else {
            find(names, &search.text, search.from)
        };
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_search(search.text.as_str().into());
        g.set_search_tree(tree as i32);
        g.set_search_found(found.is_some());
        self.search = Some(search);
        if let Some(node) = found
            .filter(|f| Some(*f) != row)
            .and_then(|f| self.trees[tree].nodes.get(f).cloned())
        {
            self.pick_row(tree, node, false, false);
            self.reveal_current();
        }
        true
    }

    pub fn end_search(&mut self) {
        self.search = None;
        self.ui().global::<App>().set_search_tree(-1);
    }

    // ---- Dragging in the playlists

    pub fn tree_drag(&mut self, position: f32, copy: bool) {
        if self.drag.is_none() {
            let nodes: Vec<_> = self.selection.clone();
            if !matches!(
                self.current,
                Some(
                    Node::Song { .. }
                        | Node::Page { .. }
                        | Node::Missing { .. }
                )
            ) {
                return;
            }
            self.drag = Some(Drag {
                nodes,
                copy,
                target: None,
            });
        }
        let pages = matches!(self.current, Some(Node::Page { .. }));
        let row = position.max(0.0) as usize;
        let after = position.fract() > 0.5;
        let (mut target, mut into, mut line) = (None, -1, -1);
        match self.trees[0].nodes.get(row) {
            Some(Node::List { list, .. })
                if !pages && !self.is_all_songs(*list) =>
            {
                (target, into) = (Some(Drop::List(*list, None)), row as i32);
            }
            Some(n @ (Node::Song { .. } | Node::Missing { .. })) if !pages => {
                if let Some((list, entry)) =
                    n.entry().filter(|(l, _)| !self.is_all_songs(*l))
                {
                    let at = self
                        .ws
                        .list(list)
                        .and_then(|l| l.position(entry))
                        .map(|i| i + usize::from(after));
                    (target, line) = (
                        Some(Drop::List(list, at)),
                        (row + usize::from(after)) as i32,
                    );
                }
            }
            Some(Node::Song { song, .. }) => {
                (target, into) = (Some(Drop::Song(*song, None)), row as i32);
            }
            Some(Node::Page { song, uid, .. }) if pages => {
                let at = self
                    .ws
                    .page(*song, *uid)
                    .map(|(i, _)| i + usize::from(after));
                (target, line) = (
                    Some(Drop::Song(*song, at)),
                    (row + usize::from(after)) as i32,
                );
            }
            _ => {}
        }
        let ui = self.ui();
        ui.global::<App>().set_drop_row(into);
        ui.global::<App>().set_drop_line(line);
        if let Some(d) = &mut self.drag {
            (d.copy, d.target) = (copy, target);
        }
    }

    pub fn end_drag(&mut self) {
        let ui = self.ui();
        ui.global::<App>().set_drop_row(-1);
        ui.global::<App>().set_drop_line(-1);
        self.drag = None;
    }

    pub fn tree_drop(&mut self) {
        let drag = self.drag.take();
        self.end_drag();
        let Some(Drag {
            nodes,
            copy,
            target: Some(target),
        }) = drag
        else {
            return;
        };
        match target {
            Drop::List(list, at) => {
                // Take the songs out first, so that the position can be put
                // right.
                let mut at = at.unwrap_or(usize::MAX);
                let mut items = vec![];
                for (from, entry) in nodes.iter().filter_map(Node::entry) {
                    let Some(l) = self.ws.list(from) else {
                        continue;
                    };
                    let Some(i) = l.position(entry) else { continue };
                    items.push(l.items[i].item.clone());
                    if !copy && !self.is_all_songs(from) {
                        self.ws.remove(from, i);
                        if from == list && i < at && at != usize::MAX {
                            at -= 1;
                        }
                    }
                }
                let mut song = None;
                for item in items {
                    if let Item::Song(s) = item {
                        song = Some((s, at));
                    }
                    self.ws.insert(list, item, Some(at));
                    at = at.saturating_add(1);
                }
                if let Some((s, at)) = song {
                    let l = self
                        .ws
                        .list(list)
                        .expect("the playlist was just changed");
                    let entry = l.items[at.min(l.items.len() - 1)].uid;
                    self.select_one(Node::Song {
                        parent: Parent::List {
                            tag: None,
                            list,
                            entry,
                        },
                        song: s,
                    });
                } else {
                    self.drop_dead_selection();
                }
            }
            Drop::Song(song, at) => {
                let mut at = at.unwrap_or(self.ws.song(song).pages.len());
                let mut pages = vec![];
                for (from, uid) in self.selected_pages() {
                    let Some((i, page)) = self.ws.page(from, uid) else {
                        continue;
                    };
                    if copy {
                        pages.push(self.portable(from, &page.duplicate()));
                        continue;
                    }
                    let page = self.portable(from, page);
                    self.ws.edit_song(from, |s| s.pages.remove(i));
                    if from == song && i < at {
                        at -= 1;
                    }
                    pages.push(page);
                }
                self.put_pages(song, at, pages);
            }
        }
    }

    /// The way to the file is another one from another song, so note where it
    /// really is.
    fn portable(&self, song: SongId, page: &Page) -> Page {
        let mut page = page.clone();
        page.dirty = true;
        if let Some(found) = self
            .ws
            .library
            .resolve(&page.source, &self.ws.song(song).path)
        {
            page.source = found.as_path().into();
        } else {
            page.source.relative = None;
        }
        page
    }

    fn put_pages(&mut self, song: SongId, at: usize, pages: Vec<Page>) {
        let last = pages.last().map(|p| p.uid);
        self.ws.edit_song(song, |s| {
            let at = at.min(s.pages.len());
            s.pages.splice(at..at, pages);
        });
        if let Some(uid) = last {
            self.select_page(song, uid);
        }
        self.show_song(Some(song));
    }

    /// Select a page under the song that is selected now, or in All Songs.
    pub fn select_page(&mut self, song: SongId, uid: u64) {
        let node = match &self.current {
            Some(
                Node::Song { parent, song: s }
                | Node::Page {
                    parent, song: s, ..
                },
            ) if *s == song => Node::Page {
                parent: parent.clone(),
                song,
                uid,
            },
            _ => {
                let drop = self
                    .ws
                    .lists
                    .iter()
                    .find_map(|l| self.song_node(l.id, song));
                let Some(Node::Song { parent, .. }) = drop else {
                    return;
                };
                self.tree = 0;
                Node::Page { parent, song, uid }
            }
        };
        let tree = self.tree;
        let mut up = node.parent();
        while let Some(p) = up {
            up = p.parent();
            self.trees[tree].expanded.insert(p);
        }
        self.anchor = Some(node.clone());
        self.set_selection(vec![node.clone()], Some(node));
        self.reveal_current();
    }

    pub fn thumb_open(&mut self, i: usize) {
        if let (Some(song), Some(uid)) = (self.shown.song, self.thumb_uid(i)) {
            self.select_page(song, uid);
        }
    }

    pub fn thumb_move(&mut self, from: usize, before: usize) {
        let Some(song) = self.shown.song else { return };
        self.ws.reorder_page(song, from, before);
        self.show_song(Some(song));
        self.refresh();
    }

    // ---- Songs and pages

    /// The songs that would be performed.
    fn live_songs(&self) -> Vec<SongId> {
        match &self.current {
            Some(Node::List { list, .. }) => self
                .ws
                .list(*list)
                .map(|l| l.song_ids().collect())
                .unwrap_or_default(),
            Some(Node::Tag(t)) => self
                .ws
                .tags()
                .remove(t)
                .map(|t| t.songs)
                .unwrap_or_default(),
            Some(n) => n.song().into_iter().collect(),
            None => vec![],
        }
    }

    /// `along`: with the recordings of the songs.
    fn start_live(&mut self, along: bool) {
        let ids = self.live_songs();
        let songs = ids.iter().map(|id| (*id, self.ws.song(*id)));
        let along = along.then(|| Along::new(songs.clone(), false));
        let songs = songs.map(|(_, s)| s.clone()).collect();
        self.go_live(songs, self.current_page().map(|p| p.1), along);
    }

    fn remove_songs(&mut self) {
        let mut next = None;
        for (list, entry) in self
            .selection
            .iter()
            .filter_map(Node::entry)
            .collect::<Vec<_>>()
        {
            if let Some(i) = self.ws.list(list).and_then(|l| l.position(entry))
            {
                if self.ws.remove(list, i).is_some() {
                    next = Some((list, i));
                }
            }
        }
        // Go on with the song that took its place, or the playlist.
        let Some((list, i)) = next else { return };
        let Some(l) = self.ws.list(list) else { return };
        let node = match l.items.get(i.min(l.items.len().saturating_sub(1))) {
            Some(Entry {
                uid,
                item: Item::Song(song),
            }) => Node::Song {
                parent: Parent::List {
                    tag: None,
                    list,
                    entry: *uid,
                },
                song: *song,
            },
            Some(Entry { uid, .. }) => Node::Missing {
                tag: None,
                list,
                entry: *uid,
            },
            None => Node::List { tag: None, list },
        };
        self.select_one(node);
    }

    fn remove_pages(&mut self) {
        let pages = self.selected_pages();
        let Some(&(song, first)) = pages.first() else {
            return;
        };
        let at = self.ws.page(song, first).map_or(0, |p| p.0);
        for (song, uid) in pages {
            self.ws
                .edit_song(song, |s| s.pages.retain(|p| p.uid != uid));
        }
        // Go on with the page that took its place.
        let left = &self.ws.song(song).pages;
        match left
            .get(at.min(left.len().saturating_sub(1)))
            .map(|p| p.uid)
        {
            Some(uid) => self.select_page(song, uid),
            None => self.drop_dead_selection(),
        }
        self.show_song(Some(song));
    }

    /// Copy the selected pages; with `insert`, put the copies right behind
    /// them.
    fn copy_pages(&mut self, insert: bool) -> Vec<Page> {
        let pages = self.selected_pages();
        let copies: Vec<Page> = pages
            .iter()
            .filter_map(|(s, uid)| {
                Some(self.portable(*s, &self.ws.page(*s, *uid)?.1.duplicate()))
            })
            .collect();
        if let (true, Some((song, uid))) = (insert, pages.last()) {
            let at = self.ws.page(*song, *uid).map_or(usize::MAX, |p| p.0 + 1);
            self.put_pages(*song, at, copies.clone());
        }
        copies
    }

    fn copy(&mut self) {
        self.clipboard = match self.current {
            Some(Node::Page { .. }) => {
                Clipboard::Pages(self.copy_pages(false))
            }
            Some(Node::Song { .. }) => Clipboard::Songs(self.selected_songs()),
            _ => return,
        };
        self.refresh_commands();
    }

    fn paste(&mut self) {
        match self.clipboard.clone() {
            Clipboard::Empty => {}
            Clipboard::Songs(songs) => {
                let Some(list) = self.current.as_ref().and_then(Node::list)
                else {
                    return;
                };
                // Behind the selected song, or at the end.
                let entry = match &self.current {
                    Some(Node::Page {
                        parent: Parent::List { entry, .. },
                        ..
                    }) => Some(*entry),
                    Some(n) => n.entry().map(|e| e.1),
                    None => None,
                };
                let at = entry.and_then(|e| self.ws.list(list)?.position(e));
                for (i, song) in songs.into_iter().enumerate() {
                    self.ws.insert(
                        list,
                        Item::Song(song),
                        at.map(|a| a + 1 + i),
                    );
                }
                self.refresh();
            }
            Clipboard::Pages(pages) => {
                let Some(song) = self.current.as_ref().and_then(Node::song)
                else {
                    return;
                };
                let at = self
                    .current_page()
                    .and_then(|(s, u)| self.ws.page(s, u))
                    .map_or(usize::MAX, |p| p.0 + 1);
                let pages = pages.iter().map(Page::duplicate).collect();
                self.put_pages(song, at, pages);
            }
        }
    }

    fn move_by(&mut self, by: isize) {
        let before =
            |i: usize| if by < 0 { i.saturating_sub(1) } else { i + 2 };
        if let Some((song, uid)) = self.current_page() {
            if let Some((i, _)) = self.ws.page(song, uid) {
                self.ws.reorder_page(
                    song,
                    i,
                    before(i).min(self.ws.song(song).pages.len()),
                );
                self.show_song(Some(song));
            }
        } else if let Some((list, entry)) =
            self.current.as_ref().and_then(Node::entry)
        {
            if let Some((i, len)) = self
                .ws
                .list(list)
                .and_then(|l| Some((l.position(entry)?, l.items.len())))
            {
                self.ws.reorder(list, i, before(i).min(len));
            }
        }
        self.refresh();
        self.reveal_current();
    }

    fn delete_playlists(&mut self) {
        let lists: Vec<_> = self
            .selected_lists()
            .into_iter()
            .filter(|l| self.is_normal(*l))
            .collect();
        let names: Vec<_> = lists
            .iter()
            .filter_map(|l| self.ws.list(*l))
            .map(virtmus_core::workspace::List::name)
            .collect();
        if names.is_empty() {
            return;
        }
        let text = format!(
            "Delete from the disk the following PlayList(s)?\n\n{}\n\nThe \
             songs are kept.",
            names.join("\n")
        );
        self.ask(
            "Delete PlayList(s)",
            &text,
            "warning",
            &["Delete", "Cancel"],
            move |s, answer| {
                if answer != 0 {
                    return;
                }
                let problems: Vec<_> = lists
                    .into_iter()
                    .filter_map(|l| s.ws.delete_list(l).err())
                    .collect();
                s.drop_dead_selection();
                if !problems.is_empty() {
                    s.message(&problems.join("\n"));
                }
            },
        );
    }

    fn rename(&mut self) {
        let Some(node) = self.current.clone() else {
            return;
        };
        let name = match &node {
            Node::List { list, .. } if self.is_normal(*list) => {
                self.ws.list(*list).map(virtmus_core::workspace::List::name)
            }
            Node::Song { song, .. } => {
                Some(self.ws.song(*song).display_name())
            }
            Node::Page { song, uid, .. } => {
                self.ws.page(*song, *uid).map(|(_, p)| p.display_name())
            }
            _ => None,
        };
        let Some(name) = name else { return };
        self.input("Rename", "New Name:", &name, move |s, new| {
            if let Some(new) = new {
                s.set_field(&node, Field::Name, new);
            }
        });
    }

    // ---- Properties

    fn set_field(&mut self, node: &Node, field: Field, text: String) {
        let text = Some(text.trim().to_string()).filter(|t| !t.is_empty());
        match node {
            Node::List { list, .. } => {
                self.ws.edit_list(*list, |l| match field {
                    Field::Name => l.name = text,
                    Field::Tags => l.tags = text,
                    Field::Notes => l.notes = text,
                    Field::Turn(_) | Field::Fixed => {}
                });
            }
            Node::Song { song, .. } => {
                self.ws.edit_song(*song, |s| match field {
                    Field::Name => s.name = text,
                    Field::Tags => s.tags = text,
                    Field::Notes => s.notes = text,
                    Field::Turn(_) | Field::Fixed => {}
                });
            }
            Node::Page { song, .. } if matches!(field, Field::Turn(_)) => {
                if let Field::Turn(page) = field {
                    self.set_turn(*song, page, &text.unwrap_or_default());
                }
            }
            Node::Page { song, uid, .. } => {
                self.ws.edit_page(*song, *uid, |p| p.name = text);
                self.show_song(Some(*song));
            }
            _ => {}
        }
        self.refresh();
    }

    pub fn property_edited(&mut self, row: usize, text: String) {
        if let (Some(node), Some(field)) =
            (self.current.clone(), self.properties.get(row))
        {
            self.typed = Some((node, *field, text));
        }
    }

    /// Use what was typed in the Properties window.
    pub fn commit_property(&mut self) {
        self.commit_text();
        if let Some((node, field, text)) = self.typed.take() {
            self.set_field(&node, field, text);
        }
    }

    pub fn refresh_properties(&mut self) {
        const TAGS: &str = "Space or comma separated list of tags";
        const TURN: &str = "When the music turns to this page, like 1:23.4";
        let mut rows: Vec<(Field, Property)> = vec![];
        let mut add = |field, label: &str, value: String, hint: &str| {
            let editable = field != Field::Fixed;
            rows.push((
                field,
                Property {
                    label: label.into(),
                    value: value.into(),
                    editable,
                    hint: hint.into(),
                },
            ));
        };
        match &self.current {
            Some(Node::List { list, .. }) => {
                if let Some(l) = self.ws.list(*list) {
                    let edit = |f| {
                        if l.kind == Kind::Normal {
                            f
                        } else {
                            Field::Fixed
                        }
                    };
                    let text =
                        |t: &Option<String>| t.clone().unwrap_or_default();
                    add(edit(Field::Name), "Name", l.name(), "");
                    add(
                        Field::Fixed,
                        "Source File",
                        l.file.path.display().to_string(),
                        "",
                    );
                    add(Field::Fixed, "Songs", l.items.len().to_string(), "");
                    add(edit(Field::Tags), "Tags", text(&l.file.tags), TAGS);
                    add(edit(Field::Notes), "Notes", text(&l.file.notes), "");
                }
            }
            Some(Node::Song { song, .. }) => {
                let s = self.ws.song(*song);
                add(Field::Name, "Name", s.display_name(), "");
                add(
                    Field::Fixed,
                    "Source File",
                    s.path.display().to_string(),
                    "",
                );
                add(Field::Fixed, "Pages", s.pages.len().to_string(), "");
                add(
                    Field::Tags,
                    "Tags",
                    s.tags.clone().unwrap_or_default(),
                    TAGS,
                );
                add(
                    Field::Notes,
                    "Notes",
                    s.notes.clone().unwrap_or_default(),
                    "",
                );
                if let Some(t) = &s.track {
                    let found = self.ws.library.resolve(&t.file, &s.path);
                    let file = found.map_or_else(
                        || format!("Not found: {}", t.file.path),
                        |f| f.display().to_string(),
                    );
                    add(Field::Fixed, "Music Track", file, "");
                    let turns = t.turns.len().to_string();
                    add(Field::Fixed, "Page Turns", turns, "");
                }
            }
            Some(Node::Page { song, uid, .. }) => {
                if let Some((i, p)) = self.ws.page(*song, *uid) {
                    let found = self
                        .ws
                        .library
                        .resolve(&p.source, &self.ws.song(*song).path);
                    let file = found.map_or(
                        format!("Not found: {}", p.source.path),
                        |f| f.display().to_string(),
                    );
                    let kind = model::extension(&p.source.path).to_uppercase();
                    add(Field::Name, "Name", p.display_name(), "");
                    add(Field::Fixed, "Source File", file, "");
                    add(
                        Field::Fixed,
                        "Page Number in Song",
                        (i + 1).to_string(),
                        "",
                    );
                    add(Field::Fixed, "Page Type", kind, "");
                    if p.is_pdf() {
                        add(
                            Field::Fixed,
                            "PDF Page Number",
                            (p.page_num + 1).to_string(),
                            "",
                        );
                    }
                    let track = self.ws.song(*song).track.as_ref();
                    for turn in track.map_or(vec![], |t| t.times_of(i)) {
                        let (page, time) = turn;
                        let label = if page == i as f32 {
                            "Turn Time".into()
                        } else {
                            format!("Turn Time at {}", number_of(page))
                        };
                        let time = time.map(clock).unwrap_or_default();
                        add(Field::Turn(page), &label, time, TURN);
                    }
                }
            }
            _ => {}
        }
        let (fields, rows): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        self.properties = fields;
        self.ui()
            .global::<App>()
            .set_properties(ModelRc::new(VecModel::from(rows)));
    }

    // ---- Options

    pub fn show_options(&mut self) {
        let ui = self.ui();
        let g = ui.global::<App>();
        let text = |p: &std::path::Path| {
            slint::SharedString::from(p.to_string_lossy().as_ref())
        };
        g.set_playlist_dir(text(&self.settings.playlist_dir));
        g.set_song_dir(text(&self.settings.song_dir));
        g.set_svg_editor(text(&self.settings.svg_editor));
        g.set_rotation(self.settings.rotation);
        g.set_scroll_percent(self.settings.scroll_percent);
        g.set_scroll_vertical(self.settings.scroll_vertical);
        g.set_scroll_replace(self.settings.scroll_replace);
        g.set_upload_stats(
            Upload::ALL
                .iter()
                .position(|u| *u == self.settings.upload)
                .unwrap_or(0) as i32,
        );
        g.set_check_updates(self.settings.check_updates);
        self.start_midi_options();
        self.show_displays();
        self.open_options();
    }

    /// Show the options as they were last edited.
    fn open_options(&mut self) {
        self.show_dialog(
            Dialog::Options,
            "Options",
            "",
            &["OK", "Cancel"],
            "",
        );
        self.answer = Some(Box::new(|s, answer| {
            if answer != 0 {
                return;
            }
            let ui = s.ui();
            let g = ui.global::<App>();
            let old = s.settings.clone();
            let playlist_dir = typed_path(&g.get_playlist_dir());
            let song_dir = typed_path(&g.get_song_dir());
            let svg_editor = typed_path(&g.get_svg_editor());
            // Something that was there before may just be on a disk that isn't
            // connected now.
            let wrong = |new: &Path, old: &Path, ok: bool| {
                !ok && new != old && !new.as_os_str().is_empty()
            };
            let problem = if wrong(
                &playlist_dir,
                &old.playlist_dir,
                playlist_dir.is_absolute() && playlist_dir.is_dir(),
            ) {
                Some(("The PlayList Directory doesn't exist", &playlist_dir))
            } else if wrong(
                &song_dir,
                &old.song_dir,
                song_dir.is_absolute() && song_dir.is_dir(),
            ) {
                Some(("The Songs Directory doesn't exist", &song_dir))
            } else if wrong(
                &svg_editor,
                &old.svg_editor,
                svg_editor.is_absolute() && svg_editor.exists(),
            ) {
                Some(("The SVG Editor doesn't exist", &svg_editor))
            } else {
                None
            };
            if let Some((what, path)) = problem {
                let text = format!("{what}:\n\n{}", path.display());
                return s.ask("Options", &text, "warning", &["OK"], |s, _| {
                    s.open_options();
                });
            }
            (
                s.settings.playlist_dir,
                s.settings.song_dir,
                s.settings.svg_editor,
            ) = (playlist_dir, song_dir, svg_editor);
            s.settings.rotation = g.get_rotation();
            s.settings.scroll_percent = g.get_scroll_percent();
            s.settings.scroll_vertical = g.get_scroll_vertical();
            s.settings.scroll_replace = g.get_scroll_replace();
            g.set_scroll_amount(s.settings.scroll_percent);
            s.settings.check_updates = g.get_check_updates();
            s.settings.midi = s.midi.draft.clone();
            s.settings.live_display = s.chosen_display();
            s.set_upload(
                Upload::ALL
                    .get(g.get_upload_stats() as usize)
                    .copied()
                    .unwrap_or_default(),
            );
            let dirs = |s: &crate::settings::Settings| {
                (s.playlist_dir.clone(), s.song_dir.clone())
            };
            if dirs(&old) == dirs(&s.settings) {
                return s.save_settings();
            }
            // Folders chosen here are meant to stay, whatever the command line
            // said.
            s.temporary = false;
            let new = dirs(&s.settings);
            (s.settings.playlist_dir, s.settings.song_dir) = dirs(&old);
            s.when_saved(
                "Save all changes before loading the new folders?",
                move |s| {
                    (s.settings.playlist_dir, s.settings.song_dir) = new;
                    s.save_settings();
                    s.reload(|_| {});
                },
            );
        }));
    }

    pub fn set_scroll_amount(&mut self, percent: i32) {
        self.settings.scroll_percent = percent;
        self.ui().global::<App>().set_scroll_amount(percent);
        self.save_settings();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(typed_path(" /a/b c/\n"), Path::new("/a/b c"));
        assert_eq!(typed_path("'/a/b'"), Path::new("/a/b"));
        assert_eq!(typed_path("\"/a/b\""), Path::new("/a/b"));
        assert_eq!(typed_path("~/Music/Sheet"), home.join("Music/Sheet"));
        assert_eq!(typed_path("~"), home);
        assert_eq!(typed_path("").as_os_str(), "");
    }
}

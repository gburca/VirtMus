//! The two trees, flattened to rows: playlists, and tags.

use crate::{App, TreeRow};
use slint::{Image, Model, VecModel};
use std::collections::HashSet;
use std::rc::Rc;
use virtmus_core::{
    model::name_from_file,
    workspace::{Item, Kind, ListId, SongId, Workspace},
};

/// Where a song's row is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Parent {
    List {
        tag: Option<String>,
        list: ListId,
        entry: u64,
    },
    Tag(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    Tag(String),
    List {
        tag: Option<String>,
        list: ListId,
    },
    Song {
        parent: Parent,
        song: SongId,
    },
    Page {
        parent: Parent,
        song: SongId,
        uid: u64,
    },
    Missing {
        tag: Option<String>,
        list: ListId,
        entry: u64,
    },
}

impl Node {
    pub fn parent(&self) -> Option<Node> {
        let from = |p: &Parent| match p {
            Parent::List { tag, list, .. } => Node::List {
                tag: tag.clone(),
                list: *list,
            },
            Parent::Tag(t) => Node::Tag(t.clone()),
        };
        match self {
            Node::Tag(_) => None,
            Node::List { tag, .. } => tag.clone().map(Node::Tag),
            Node::Song { parent, .. } => Some(from(parent)),
            Node::Page { parent, song, .. } => Some(Node::Song {
                parent: parent.clone(),
                song: *song,
            }),
            Node::Missing { tag, list, .. } => Some(Node::List {
                tag: tag.clone(),
                list: *list,
            }),
        }
    }

    pub fn song(&self) -> Option<SongId> {
        match self {
            Node::Song { song, .. } | Node::Page { song, .. } => Some(*song),
            _ => None,
        }
    }

    pub fn page(&self) -> Option<(SongId, u64)> {
        match self {
            Node::Page { song, uid, .. } => Some((*song, *uid)),
            _ => None,
        }
    }

    pub fn list(&self) -> Option<ListId> {
        match self {
            Node::List { list, .. } | Node::Missing { list, .. } => {
                Some(*list)
            }
            Node::Song {
                parent: Parent::List { list, .. },
                ..
            }
            | Node::Page {
                parent: Parent::List { list, .. },
                ..
            } => Some(*list),
            _ => None,
        }
    }

    /// The line in the playlist, for songs in one.
    pub fn entry(&self) -> Option<(ListId, u64)> {
        match self {
            Node::Song {
                parent: Parent::List { list, entry, .. },
                ..
            }
            | Node::Missing { list, entry, .. } => Some((*list, *entry)),
            _ => None,
        }
    }

    pub fn same_kind(&self, other: &Node) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

pub struct Icons {
    list: Image,
    song: Image,
    /// With a recording to play along with.
    song_track: Image,
    page: Image,
    tag: Image,
}

impl Icons {
    pub fn new(app: &App) -> Self {
        Self {
            list: app.get_icon_list(),
            song: app.get_icon_song(),
            song_track: app.get_icon_song_track(),
            page: app.get_icon_page(),
            tag: app.get_icon_tag(),
        }
    }
}

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub expanded: HashSet<Node>,
    pub rows: Rc<VecModel<TreeRow>>,
}

pub struct Context<'a> {
    pub ws: &'a Workspace,
    pub icons: &'a Icons,
    pub selection: &'a [Node],
    pub loading: bool,
}

impl Tree {
    pub fn position(&self, node: &Node) -> Option<usize> {
        self.nodes.iter().position(|n| n == node)
    }

    pub fn show_playlists(&mut self, c: &Context) {
        let mut b = Builder {
            c,
            expanded: &self.expanded,
            out: vec![],
        };
        for l in &c.ws.lists {
            b.list(None, l.id, 0);
        }
        let out = b.out;
        self.update(out);
    }

    pub fn show_tags(&mut self, c: &Context) {
        let mut b = Builder {
            c,
            expanded: &self.expanded,
            out: vec![],
        };
        for (tag, tagged) in c.ws.tags() {
            if b.add(
                Node::Tag(tag.clone()),
                0,
                tag.clone(),
                &c.icons.tag,
                true,
                |_| {},
            ) {
                for l in tagged.lists {
                    b.list(Some(tag.clone()), l, 1);
                }
                for s in tagged.songs {
                    b.song(Parent::Tag(tag.clone()), s, 1);
                }
            }
        }
        let out = b.out;
        self.update(out);
    }

    /// Touch only what changed, so that the view keeps its place.
    fn update(&mut self, out: Vec<(Node, TreeRow)>) {
        let (nodes, rows): (Vec<_>, Vec<_>) = out.into_iter().unzip();
        self.nodes = nodes;
        if rows.len() != self.rows.row_count() {
            return self.rows.set_vec(rows);
        }
        for (i, row) in rows.into_iter().enumerate() {
            if self.rows.row_data(i).as_ref() != Some(&row) {
                self.rows.set_row_data(i, row);
            }
        }
    }
}

/// Text typed in a tree, to jump to an item by its name.
pub struct Search {
    pub tree: usize,
    pub text: String,
    /// The row to look from.
    pub from: usize,
}

/// The row that `text` leads to. Names that start with it go first, then those
/// that contain it.
pub fn find<'a>(
    names: impl Iterator<Item = &'a str>,
    text: &str,
    from: usize,
) -> Option<usize> {
    let text = text.to_lowercase();
    let mut best = None;
    for (i, name) in names.enumerate() {
        let name = name.to_lowercase();
        if name.contains(&text) {
            // After the last row it goes on at the top.
            let rank = (!name.starts_with(&text), i < from, i);
            best =
                Some(best.map_or(rank, |b: (bool, bool, usize)| b.min(rank)));
        }
    }
    best.map(|b| b.2)
}

/// The next row that contains `text`, or the one before.
pub fn find_next<'a>(
    names: impl Iterator<Item = &'a str>,
    text: &str,
    from: usize,
    forward: bool,
) -> Option<usize> {
    let text = text.to_lowercase();
    let hits: Vec<_> = names
        .enumerate()
        .filter(|(_, n)| n.to_lowercase().contains(&text))
        .map(|(i, _)| i)
        .collect();
    if forward {
        hits.iter().find(|i| **i > from).or(hits.first()).copied()
    } else {
        hits.iter().rfind(|i| **i < from).or(hits.last()).copied()
    }
}

struct Builder<'a> {
    c: &'a Context<'a>,
    expanded: &'a HashSet<Node>,
    out: Vec<(Node, TreeRow)>,
}

impl Builder<'_> {
    /// Returns whether to add the children too.
    fn add(
        &mut self,
        node: Node,
        depth: i32,
        name: String,
        icon: &Image,
        expandable: bool,
        f: impl FnOnce(&mut TreeRow),
    ) -> bool {
        let expanded = expandable && self.expanded.contains(&node);
        let mut row = TreeRow {
            depth,
            name: name.into(),
            icon: icon.clone(),
            expandable,
            expanded,
            selected: self.c.selection.contains(&node),
            ..Default::default()
        };
        f(&mut row);
        self.out.push((node, row));
        expanded
    }

    fn list(&mut self, tag: Option<String>, id: ListId, depth: i32) {
        let c = self.c;
        let Some(l) = c.ws.list(id) else { return };
        let node = Node::List {
            tag: tag.clone(),
            list: id,
        };
        let open = self.add(
            node,
            depth,
            l.name(),
            &c.icons.list,
            !l.items.is_empty(),
            |r| {
                r.changed = l.dirty;
                r.incomplete = l.is_missing_songs();
                r.loading = c.loading && l.kind != Kind::Default;
            },
        );
        if !open {
            return;
        }
        for e in &l.items {
            match &e.item {
                Item::Song(s) => self.song(
                    Parent::List {
                        tag: tag.clone(),
                        list: id,
                        entry: e.uid,
                    },
                    *s,
                    depth + 1,
                ),
                Item::Missing(raw) => {
                    let node = Node::Missing {
                        tag: tag.clone(),
                        list: id,
                        entry: e.uid,
                    };
                    self.add(
                        node,
                        depth + 1,
                        name_from_file(&raw.path),
                        &c.icons.song,
                        false,
                        |r| r.incomplete = true,
                    );
                }
            }
        }
    }

    fn song(&mut self, parent: Parent, id: SongId, depth: i32) {
        let c = self.c;
        let song = c.ws.song(id);
        let node = Node::Song {
            parent: parent.clone(),
            song: id,
        };
        let dirty = c.ws.song_dirty(id);
        if self.add(
            node,
            depth,
            song.display_name(),
            if song.track.is_some() {
                &c.icons.song_track
            } else {
                &c.icons.song
            },
            !song.pages.is_empty(),
            |r| r.changed = dirty,
        ) {
            for p in &song.pages {
                let node = Node::Page {
                    parent: parent.clone(),
                    song: id,
                    uid: p.uid,
                };
                self.add(
                    node,
                    depth + 1,
                    p.display_name(),
                    &c.icons.page,
                    false,
                    |r| r.changed = p.dirty,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_found_by_name() {
        let names = [
            "All Songs",
            "Air (Bach)",
            "Bourrée",
            "Țuștă",
            "Bach: Minuet",
            "Largo",
        ];
        let get = |text, from| find(names.into_iter(), text, from);
        assert_eq!(
            (get("b", 0), get("ba", 0), get("BACH", 0)),
            (Some(2), Some(4), Some(4))
        );
        assert_eq!(
            (get("b", 3), get("b", 5)),
            (Some(4), Some(2)),
            "it goes on at the top"
        );
        assert_eq!(
            (get("minuet", 0), get("țuș", 0), get("x", 0)),
            (Some(4), Some(3), None)
        );
        let next = |from, forward| {
            find_next(names.into_iter(), "bach", from, forward)
        };
        assert_eq!(
            (next(4, true), next(1, true), next(4, false), next(1, false)),
            (Some(1), Some(4), Some(1), Some(4))
        );
    }
}

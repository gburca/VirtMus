//! The `.song.xml` and `.playlist.xml` formats, of all versions.

use crate::annot::Annotation;
use crate::track::Track;
use crate::Result;
use roxmltree::{Document, Node};
use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const SONG_EXT: &str = ".song.xml";
pub const PLAYLIST_EXT: &str = ".playlist.xml";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    pub const ALL: [Self; 4] = [Self::R0, Self::R90, Self::R180, Self::R270];

    pub fn parse(s: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|r| r.name() == s)
            .unwrap_or_default()
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::R0 => "Clockwise_0",
            Self::R90 => "Clockwise_90",
            Self::R180 => "Clockwise_180",
            Self::R270 => "Clockwise_270",
        }
    }

    pub fn swaps_axes(self) -> bool {
        matches!(self, Self::R90 | Self::R270)
    }
}

/// Where a song's page or a playlist's song is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileRef {
    /// The full path, often from another machine. Older files have only this
    /// one.
    pub path: String,
    /// The way there from the folder of the file that names it, with `/`
    /// between folders.
    pub relative: Option<String>,
}

impl From<&Path> for FileRef {
    fn from(path: &Path) -> Self {
        Self {
            path: plain(&path.to_string_lossy()).into_owned(),
            relative: None,
        }
    }
}

impl FileRef {
    pub(crate) fn read(node: Node) -> Option<Self> {
        let relative = node
            .attribute("relative")
            .filter(|r| !r.is_empty())
            .map(Into::into);
        Some(Self {
            path: node.text()?.trim().to_string(),
            relative,
        })
    }

    pub(crate) fn attribute(&self) -> String {
        let quoted = |r| {
            escape(r)
                .replace('"', "&quot;")
                .replace('\n', "&#10;")
                .replace('\t', "&#9;")
        };
        self.relative
            .as_deref()
            .map_or(String::new(), |r| format!(" relative=\"{}\"", quoted(r)))
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    /// Identifies the page while the program runs. Clones get a new one.
    pub uid: u64,
    pub name: Option<String>,
    /// Exactly as written in the song file.
    pub source: FileRef,
    /// Zero-based page within a PDF.
    pub page_num: usize,
    pub rotation: Rotation,
    pub annotation: Option<Annotation>,
    /// Changed since the song was last saved.
    pub dirty: bool,
}

impl Page {
    pub fn new(file: &Path, page_num: usize) -> Self {
        Self {
            uid: next_uid(),
            name: None,
            source: file.into(),
            page_num,
            rotation: Rotation::R0,
            annotation: None,
            dirty: true,
        }
    }

    #[must_use]
    pub fn duplicate(&self) -> Self {
        Self {
            uid: next_uid(),
            dirty: true,
            ..self.clone()
        }
    }

    pub fn is_pdf(&self) -> bool {
        self.source.path.to_lowercase().ends_with(".pdf")
    }

    pub fn display_name(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        let file = file_name(&self.source.path);
        let stem = file.split_once('.').map_or(file, |(stem, _)| stem);
        if self.is_pdf() {
            format!("{stem} p{}", self.page_num + 1)
        } else {
            stem.to_string()
        }
    }
}

pub fn next_uid() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug, Default)]
pub struct Song {
    pub path: PathBuf,
    /// `None` means the song goes by its file name.
    pub name: Option<String>,
    pub tags: Option<String>,
    pub notes: Option<String>,
    /// A recording to play along with.
    pub track: Option<Track>,
    pub pages: Vec<Page>,
}

#[derive(Clone, Debug, Default)]
pub struct Playlist {
    pub path: PathBuf,
    pub name: Option<String>,
    pub tags: Option<String>,
    pub notes: Option<String>,
    /// Exactly as written in the playlist.
    pub songs: Vec<FileRef>,
}

pub fn is_song(p: &Path) -> bool {
    has_suffix(p, SONG_EXT)
}

pub fn is_playlist(p: &Path) -> bool {
    has_suffix(p, PLAYLIST_EXT)
}

fn has_suffix(p: &Path, suffix: &str) -> bool {
    p.file_name()
        .is_some_and(|n| n.to_string_lossy().to_lowercase().ends_with(suffix))
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

pub fn extension(path: &str) -> &str {
    file_name(path).rsplit_once('.').map_or("", |(_, ext)| ext)
}

/// Display name for files that don't carry a `<name>`.
pub fn name_from_file(path: &str) -> String {
    let file = file_name(path);
    for ext in [SONG_EXT, PLAYLIST_EXT] {
        if let Some(stem) = file.strip_suffix(ext) {
            return stem.to_string();
        }
    }
    file.rsplit_once('.')
        .map_or(file, |(stem, _)| stem)
        .to_string()
}

/// Tags are separated by spaces or commas.
pub fn split_tags(tags: Option<&str>) -> impl Iterator<Item = &str> {
    tags.unwrap_or("")
        .split([',', ' ', '\t', '\n', '\r'])
        .filter(|t| !t.is_empty())
}

fn child_text(node: Node, tag: &str) -> Option<String> {
    // Older versions used lower-case tags, newer ones capitalised them.
    node.children()
        .find(|n| n.tag_name().name().eq_ignore_ascii_case(tag))
        .map(|n| n.text().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Without the `\\?\` that `canonicalize()` puts before paths on Windows. It
/// is ugly, and means nothing to other programs.
fn plain(path: &str) -> Cow<'_, str> {
    let Some(rest) = path.strip_prefix(r"\\?\") else {
        return path.into();
    };
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        format!(r"\\{share}").into()
    } else if rest.as_bytes().get(1) == Some(&b':') {
        rest.into()
    } else {
        path.into()
    }
}

/// The full path of an existing file or folder, with all links followed.
///
/// Use this and not `canonicalize()`, so that paths can be shown, and compared
/// with each other.
pub fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    let path = path.canonicalize()?;
    Ok(match path.to_str() {
        Some(path) => plain(path).into_owned().into(),
        None => path,
    })
}

/// Replace a file in one step, so that a crash or full disk can't leave half a
/// file behind.
pub fn write_file(path: &Path, data: &[u8]) -> Result<()> {
    // Follow links: replace the file they point to, not the link.
    let path = real_path(path).unwrap_or_else(|_| path.to_path_buf());
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut tmp = path.clone().into_os_string();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let written = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, data)?;
        f.sync_all()?;
        if let Ok(old) = std::fs::metadata(&path) {
            std::fs::set_permissions(&tmp, old.permissions())?;
        }
        std::fs::rename(&tmp, &path)
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        fail(e)
    })
}

pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // A plain carriage return would be read back as a line feed.
            '\r' => out.push_str("&#13;"),
            // Control characters can't appear in XML at all.
            c if c < ' ' && !matches!(c, '\t' | '\n') => {}
            c => out.push(c),
        }
    }
    out
}

fn write_header(
    root: &str,
    name: Option<&str>,
    tags: Option<&str>,
    notes: Option<&str>,
) -> String {
    // The version of VirtMus that saved the file. Nothing depends on it.
    let mut x = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<{root} \
         version=\"{}.{:0>2}\">\n",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR")
    );
    for (tag, value) in [("Name", name), ("Tags", tags), ("Notes", notes)] {
        if let Some(v) = value {
            let _ = writeln!(x, "  <{tag}>{}</{tag}>", escape(v));
        }
    }
    x
}

impl Song {
    /// Every file it uses: those of the pages, and then the recording.
    pub fn files(&self) -> impl Iterator<Item = &FileRef> {
        let track = self.track.iter().map(|t| &t.file);
        self.pages.iter().map(|p| &p.source).chain(track)
    }

    pub fn files_mut(&mut self) -> impl Iterator<Item = &mut FileRef> {
        let track = self.track.iter_mut().map(|t| &mut t.file);
        self.pages.iter_mut().map(|p| &mut p.source).chain(track)
    }

    pub fn load(path: &Path) -> Result<Self> {
        Self::parse(&read(path)?, path)
    }

    pub fn parse(xml: &str, path: &Path) -> Result<Self> {
        let doc = Document::parse(xml)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let root = doc.root_element();
        if root.tag_name().name() != "song" {
            return Err(format!("{}: not a song file", path.display()));
        }
        let pages = root
            .descendants()
            .filter(|n| n.has_tag_name("page"))
            .filter_map(|p| {
                let src =
                    p.children().find(|n| n.has_tag_name("sourceFile"))?;
                let annotation =
                    p.children().find(|n| n.has_tag_name("annotationSVG"));
                Some(Page {
                    uid: next_uid(),
                    name: child_text(p, "name"),
                    source: FileRef::read(src)?,
                    page_num: src
                        .attribute("pageNum")
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0),
                    rotation: Rotation::parse(
                        &child_text(p, "rotation").unwrap_or_default(),
                    ),
                    annotation: annotation.and_then(|a| {
                        let size = |n| {
                            a.attribute(n)?
                                .parse::<f32>()
                                .ok()
                                .filter(|v| *v > 1.0)
                        };
                        let svg = a.text()?.trim();
                        (!svg.is_empty()).then(|| Annotation {
                            svg: svg.into(),
                            saved_size: size("width").zip(size("height")),
                        })
                    }),
                    dirty: false,
                })
            })
            .collect();
        Ok(Self {
            path: path.to_path_buf(),
            name: child_text(root, "name"),
            tags: child_text(root, "tags"),
            notes: child_text(root, "notes"),
            track: Track::read(root),
            pages,
        })
    }

    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| name_from_file(&self.path.to_string_lossy()))
    }

    pub fn to_xml(&self) -> String {
        let mut x = write_header(
            "song",
            self.name.as_deref(),
            self.tags.as_deref(),
            self.notes.as_deref(),
        );
        if let Some(track) = &self.track {
            x.push_str(&track.to_xml());
        }
        x.push_str("  <Pages>\n");
        for p in &self.pages {
            x.push_str("    <page>\n");
            if let Some(name) = &p.name {
                let _ = writeln!(x, "      <name>{}</name>", escape(name));
            }
            let num = if p.is_pdf() {
                format!(" pageNum=\"{}\"", p.page_num)
            } else {
                String::new()
            };
            let _ = writeln!(
                x,
                "      <sourceFile{num}{}>{}</sourceFile>",
                p.source.attribute(),
                escape(&p.source.path)
            );
            let _ = writeln!(
                x,
                "      <rotation>{}</rotation>",
                p.rotation.name()
            );
            if let Some(a) = &p.annotation {
                let size = a.saved_size.map_or(String::new(), |(w, h)| {
                    format!(
                        " width=\"{}\" height=\"{}\"",
                        w.round(),
                        h.round()
                    )
                });
                let _ = writeln!(
                    x,
                    "      <annotationSVG{size}>{}</annotationSVG>",
                    escape(&a.svg)
                );
            }
            x.push_str("    </page>\n");
        }
        x.push_str("  </Pages>\n</song>\n");
        x
    }
}

impl Playlist {
    pub fn load(path: &Path) -> Result<Self> {
        Self::parse(&read(path)?, path)
    }

    pub fn parse(xml: &str, path: &Path) -> Result<Self> {
        let doc = Document::parse(xml)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let root = doc.root_element();
        if root.tag_name().name() != "PlayList" {
            return Err(format!("{}: not a playlist file", path.display()));
        }
        Ok(Self {
            path: path.to_path_buf(),
            name: child_text(root, "name"),
            tags: child_text(root, "tags"),
            notes: child_text(root, "notes"),
            songs: root
                .descendants()
                .filter(|n| n.has_tag_name("file"))
                .filter_map(FileRef::read)
                .collect(),
        })
    }

    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| name_from_file(&self.path.to_string_lossy()))
    }

    pub fn to_xml(&self) -> String {
        let mut x = write_header(
            "PlayList",
            self.name.as_deref(),
            self.tags.as_deref(),
            self.notes.as_deref(),
        );
        x.push_str("  <SongFiles>\n");
        for s in &self.songs {
            let _ = writeln!(
                x,
                "    <file{}>{}</file>",
                s.attribute(),
                escape(&s.path)
            );
        }
        x.push_str("  </SongFiles>\n</PlayList>\n");
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_are_plain() {
        for (path, expected) in [
            (r"\\?\C:\Music\a.pdf", r"C:\Music\a.pdf"),
            (r"\\?\UNC\nas\music\a.pdf", r"\\nas\music\a.pdf"),
            (r"\\?\Volume{1}\a.pdf", r"\\?\Volume{1}\a.pdf"),
            (r"C:\Music\a.pdf", r"C:\Music\a.pdf"),
            ("/music/a.pdf", "/music/a.pdf"),
        ] {
            assert_eq!(plain(path), expected);
        }
        let real = real_path(&std::env::temp_dir()).unwrap();
        assert!(real.is_dir());
        assert!(!real.to_string_lossy().starts_with(r"\\?\"));
    }
}

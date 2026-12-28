//! Options that are remembered, in a small text file of `name=value` lines.

use std::path::PathBuf;
use virtmus_core::{model, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub playlist_dir: PathBuf,
    pub song_dir: PathBuf,
    pub svg_editor: PathBuf,
    /// Quarter turns clockwise.
    pub rotation: i32,
    /// How much of a page to scroll. 0 shows one page at a time.
    pub scroll_percent: i32,
    pub scroll_vertical: bool,
    /// Window layout: left, right (widths), left, right (shares of the height).
    pub layout: [f32; 4],
    /// PlayList, Tags, Annotations, Thumbs, Properties.
    pub open: [bool; 5],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            playlist_dir: PathBuf::new(),
            song_dir: PathBuf::new(),
            svg_editor: PathBuf::new(),
            rotation: 0,
            scroll_percent: 100,
            scroll_vertical: false,
            layout: [256.0, 256.0, 0.5, 0.5],
            open: [true; 5],
        }
    }
}

fn file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("VIRTMUS_SETTINGS") {
        return Some(path.into());
    }
    let var = |name| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let dir = if cfg!(windows) {
        var("APPDATA")?.join("VirtMus")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support/VirtMus")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?.join("virtmus")
    };
    Some(dir.join("settings.txt"))
}

impl Settings {
    pub fn load() -> Self {
        file().and_then(|f| std::fs::read_to_string(f).ok()).map_or_else(Self::default, |t| Self::parse(&t))
    }

    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let num = value.parse::<i32>().ok();
            match name {
                "playlist_dir" => s.playlist_dir = value.into(),
                "song_dir" => s.song_dir = value.into(),
                "svg_editor" => s.svg_editor = value.into(),
                "rotation" => s.rotation = num.unwrap_or(0).rem_euclid(4),
                "scroll_percent" => s.scroll_percent = num.unwrap_or(100).clamp(0, 100),
                "scroll_vertical" => s.scroll_vertical = value == "true",
                "layout" => {
                    for (to, v) in s.layout.iter_mut().zip(value.split(' ').filter_map(|v| v.parse().ok())) {
                        *to = v;
                    }
                }
                "open" => {
                    for (to, v) in s.open.iter_mut().zip(value.split(' ')) {
                        *to = v == "true";
                    }
                }
                _ => {}
            }
        }
        s
    }

    fn to_text(&self) -> String {
        let join = |v: Vec<String>| v.join(" ");
        format!(
            "playlist_dir={}\nsong_dir={}\nsvg_editor={}\nrotation={}\nscroll_percent={}\nscroll_vertical={}\nlayout={}\nopen={}\n",
            self.playlist_dir.display(),
            self.song_dir.display(),
            self.svg_editor.display(),
            self.rotation,
            self.scroll_percent,
            self.scroll_vertical,
            join(self.layout.iter().map(f32::to_string).collect()),
            join(self.open.iter().map(bool::to_string).collect()),
        )
    }

    pub fn save(&self) -> Result<()> {
        let path = file().ok_or("There is no folder to keep the options in")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        model::write_file(&path, self.to_text().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_saving() {
        let s = Settings {
            song_dir: "/a=b/c d".into(),
            rotation: 3,
            scroll_percent: 0,
            scroll_vertical: true,
            layout: [1.5, 2.0, 0.25, 0.75],
            open: [true, false, true, false, true],
            ..Default::default()
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(Settings::parse("junk\nrotation=x\n"), Settings::default());
    }
}

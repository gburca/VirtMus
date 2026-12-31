//! Options that are remembered, in a small text file of `name=value` lines.

use crate::display::Target;
use crate::midi::{self, Device, Signal};
use crate::usage::Upload;
use std::path::PathBuf;
use virtmus_core::{model, Result};

/// What a drawing tool draws with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolBrush {
    pub rgb: [u8; 3],
    /// In percent.
    pub opacity: f32,
    /// On screen.
    pub size: f32,
}

const RED: [u8; 3] = [220, 30, 30];
const YELLOW: [u8; 3] = [255, 225, 0];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub playlist_dir: PathBuf,
    pub song_dir: PathBuf,
    pub svg_editor: PathBuf,
    /// Where to perform.
    pub live_display: Target,
    /// Quarter turns clockwise.
    pub rotation: i32,
    /// How much of a page to scroll. 0 shows one page at a time.
    pub scroll_percent: i32,
    pub scroll_vertical: bool,
    /// When scrolling vertically on a high screen, the next page covers the
    /// current one instead.
    pub scroll_replace: bool,
    /// Window layout: left, right (widths), left, right (shares of the
    /// height).
    pub layout: [f32; 4],
    /// PlayList, Tags, Annotations, Thumbs, Properties.
    pub open: [bool; 5],
    /// Pen, highlighter, line, rectangle, text.
    pub brushes: [ToolBrush; 5],

    /// Turning pages with MIDI.
    pub midi: midi::Options,

    /// Look for new versions.
    pub check_updates: bool,
    /// Where to look for them, if not in the usual place.
    pub update_url: String,
    /// The day of the last look, counted from 1970.
    pub update_checked: i32,
    /// The user doesn't want to hear about this version.
    pub skip_version: String,

    pub upload: Upload,
    /// Where to send the usage statistics, if not to the usual place.
    pub stats_url: String,
    /// A random number for this installation. 0 until it's chosen.
    pub install_id: i64,
    pub app_version: String,
    pub prev_version: String,
    /// How many times this version was started, plus one.
    pub launches: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            playlist_dir: PathBuf::new(),
            song_dir: PathBuf::new(),
            svg_editor: PathBuf::new(),
            live_display: Target::Same,
            rotation: 0,
            scroll_percent: 100,
            scroll_vertical: false,
            scroll_replace: false,
            layout: [256.0, 256.0, 0.5, 0.5],
            open: [true; 5],
            brushes: [
                ToolBrush {
                    rgb: RED,
                    opacity: 100.0,
                    size: 3.0,
                },
                ToolBrush {
                    rgb: YELLOW,
                    opacity: 45.0,
                    size: 16.0,
                },
                ToolBrush {
                    rgb: RED,
                    opacity: 100.0,
                    size: 3.0,
                },
                ToolBrush {
                    rgb: YELLOW,
                    opacity: 45.0,
                    size: 6.0,
                },
                ToolBrush {
                    rgb: RED,
                    opacity: 100.0,
                    size: 22.0,
                },
            ],
            midi: midi::Options::default(),
            check_updates: true,
            update_url: String::new(),
            update_checked: 0,
            skip_version: String::new(),
            upload: Upload::Unknown,
            stats_url: String::new(),
            install_id: 0,
            app_version: "0.00".into(),
            prev_version: "0.00".into(),
            launches: 1,
        }
    }
}

pub fn file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("VIRTMUS_SETTINGS") {
        return Some(path.into());
    }
    let var = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let dir = if cfg!(windows) {
        var("APPDATA")?.join("VirtMus")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support/VirtMus")
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| Some(var("HOME")?.join(".config")))?
            .join("virtmus")
    };
    Some(dir.join("settings.txt"))
}

/// What was chosen in the Windows installer.
fn defaults() -> Option<PathBuf> {
    let program = std::env::current_exe().ok().filter(|_| cfg!(windows))?;
    Some(program.with_file_name("defaults.txt"))
}

impl Settings {
    pub fn load() -> Self {
        let read = |file: Option<PathBuf>| {
            file.and_then(|f| std::fs::read_to_string(f).ok())
                .unwrap_or_default()
        };
        Self::parse_all(&read(defaults()), &read(file()))
    }

    /// The user's own settings win.
    fn parse_all(defaults: &str, own: &str) -> Self {
        Self::parse(&format!("{defaults}\n{own}"))
    }

    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let num = value.parse::<i32>().ok();
            match name {
                "playlist_dir" => s.playlist_dir = value.into(),
                "song_dir" => s.song_dir = value.into(),
                "svg_editor" => s.svg_editor = value.into(),
                "live_display" => s.live_display = Target::from_setting(value),
                "rotation" => s.rotation = num.unwrap_or(0).rem_euclid(4),
                "scroll_percent" => {
                    s.scroll_percent = num.unwrap_or(100).clamp(0, 100);
                }
                "scroll_vertical" => s.scroll_vertical = value == "true",
                "scroll_replace" => s.scroll_replace = value == "true",
                "layout" => {
                    for (to, v) in s
                        .layout
                        .iter_mut()
                        .zip(value.split(' ').filter_map(|v| v.parse().ok()))
                    {
                        *to = v;
                    }
                }
                "open" => {
                    for (to, v) in s.open.iter_mut().zip(value.split(' ')) {
                        *to = v == "true";
                    }
                }
                "brushes" => {
                    for (to, v) in s.brushes.iter_mut().zip(value.split(' ')) {
                        let v: Vec<f32> = v
                            .split(',')
                            .filter_map(|v| v.parse().ok())
                            .collect();
                        if let [r, g, b, opacity, size] = v[..] {
                            let rgb = [r as u8, g as u8, b as u8];
                            *to = ToolBrush {
                                rgb,
                                opacity: opacity.clamp(1.0, 100.0),
                                size: size.clamp(1.0, 100.0),
                            };
                        }
                    }
                }
                "midi_device" => s.midi.device = Device::from_setting(value),
                "midi_channel" => {
                    let channel = value.parse().ok();
                    s.midi.channel = channel.filter(|c| (1..=16).contains(c));
                }
                "midi_forward" => s.midi.forward = value.parse().ok(),
                "midi_back" => s.midi.back = value.parse().ok(),
                "check_updates" => s.check_updates = value == "true",
                "update_url" => s.update_url = value.into(),
                "update_checked" => s.update_checked = num.unwrap_or(0),
                "skip_version" => s.skip_version = value.into(),
                "upload_stats" => {
                    s.upload = Upload::ALL
                        .into_iter()
                        .find(|u| u.name() == value)
                        .unwrap_or_default();
                }
                "stats_url" => s.stats_url = value.into(),
                "install_id" => s.install_id = value.parse().unwrap_or(0),
                "app_version" => s.app_version = value.into(),
                "prev_version" => s.prev_version = value.into(),
                "launches" => s.launches = num.unwrap_or(1),
                _ => {}
            }
        }
        s
    }

    fn to_text(&self) -> String {
        let join = |v: Vec<String>| v.join(" ");
        let brushes = self.brushes.iter().map(|b| {
            let [red, green, blue] = b.rgb;
            format!("{red},{green},{blue},{},{}", b.opacity, b.size)
        });
        format!(
            "playlist_dir={}\nsong_dir={}\nsvg_editor={}\n\
             live_display={}\nrotation={}\nscroll_percent={}\n\
             scroll_vertical={}\nscroll_replace={}\n\
             layout={}\nopen={}\nbrushes={}\nmidi_device={}\n\
             midi_channel={}\nmidi_forward={}\nmidi_back={}\n\
             check_updates={}\nupdate_url={}\nupdate_checked={}\n\
             skip_version={}\nupload_stats={}\nstats_url={}\ninstall_id={}\n\
             app_version={}\nprev_version={}\nlaunches={}\n",
            self.playlist_dir.display(),
            self.song_dir.display(),
            self.svg_editor.display(),
            self.live_display.to_setting(),
            self.rotation,
            self.scroll_percent,
            self.scroll_vertical,
            self.scroll_replace,
            join(self.layout.iter().map(f32::to_string).collect()),
            join(self.open.iter().map(bool::to_string).collect()),
            join(brushes.collect()),
            self.midi.device.to_setting(),
            self.midi.channel.unwrap_or(0),
            Signal::to_setting(self.midi.forward),
            Signal::to_setting(self.midi.back),
            self.check_updates,
            self.update_url,
            self.update_checked,
            self.skip_version,
            self.upload.name(),
            self.stats_url,
            self.install_id,
            self.app_version,
            self.prev_version,
            self.launches,
        )
    }

    pub fn save(&self) -> Result<()> {
        let path =
            file().ok_or("There is no folder to keep the options in")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        model::write_file(&path, self.to_text().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_settings_win() {
        let installer = "check_updates=false\r\nupload_stats=No\r\n";
        let s = Settings::parse_all(installer, "");
        assert!(!s.check_updates);
        assert_eq!(s.upload, Upload::No);
        let own = "check_updates=true\nupload_stats=Yes\n";
        let s = Settings::parse_all(installer, own);
        assert!(s.check_updates);
        assert_eq!(s.upload, Upload::Yes);
        assert_eq!(Settings::parse_all("", ""), Settings::default());
    }

    #[test]
    fn settings_survive_saving() {
        let s = Settings {
            song_dir: "/a=b/c d".into(),
            live_display: Target::Named("TV = 2".into()),
            rotation: 3,
            scroll_percent: 0,
            scroll_vertical: true,
            scroll_replace: true,
            layout: [1.5, 2.0, 0.25, 0.75],
            open: [true, false, true, false, true],
            midi: midi::Options {
                device: Device::Named("My = piano".into()),
                channel: Some(16),
                forward: Some(Signal::Controller(67)),
                back: None,
            },
            check_updates: false,
            update_checked: 20_000,
            skip_version: "5.1".into(),
            upload: Upload::Maybe,
            install_id: i64::MAX,
            launches: 7,
            brushes: [ToolBrush {
                rgb: [1, 2, 3],
                opacity: 50.0,
                size: 4.0,
            }; 5],
            ..Default::default()
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(Settings::parse("junk\nrotation=x\n"), Settings::default());
    }
}

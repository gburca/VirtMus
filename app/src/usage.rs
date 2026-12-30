//! Anonymous usage statistics, uploaded only if the user agrees.
//!
//! As in VirtMus 4, every start is sent right away, with what's left of
//! earlier runs. What happens after that is kept in a compressed log for the
//! next start. Logs and uploads have the format the server knows from VirtMus
//! 4: `java.util.logging` XML.

use crate::{settings, with_state, State};
use flate2::{write::GzEncoder, Compression};
use slint::winit_030::WinitWindowAccessor;
use slint::ComponentHandle;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use virtmus_core::engine::{PdfDoc, PdfEngine};
use virtmus_core::workspace::Kind;

const VERSION: &str = env!("VIRTMUS_VERSION");
const URL: &str = "https://ebixio.com/VirtMus/AnalyticsUpload";
/// Where every start is announced, next to `URL`.
const STARTS: &str = "CheckVersion";
/// Logs kept while they can't be uploaded.
const KEEP: usize = 100;

const QUESTION: &str = "\
Anonymous user statistics help us better understand user requirements and \
prioritize improvements in future releases.

They contain the version of VirtMus, the type of computer and screens, how \
many playlists, songs and pages there are, how often \
each command and drawing tool is used, and a random \
number for this installation. They don't contain any \
names, files or music. You can change your answer in \
Tools > Options.

If you accept, you will also be notified when new versions of VirtMus are \
released.

Will you help us improve VirtMus by participating?";

/// The answer to whether statistics may be uploaded.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Upload {
    /// Never asked, or not answered.
    #[default]
    Unknown,
    Yes,
    Maybe,
    No,
}

impl Upload {
    pub const ALL: [Self; 4] =
        [Self::Unknown, Self::Yes, Self::Maybe, Self::No];

    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Yes => "Yes",
            Self::Maybe => "Maybe",
            Self::No => "No",
        }
    }

    /// Whether to ask at this launch, counted from 1 for every version.
    fn ask(self, launch: i32) -> bool {
        match self {
            Self::Unknown => launch > 1,
            Self::Maybe => launch > 1 && launch % 10 == 0,
            Self::Yes | Self::No => false,
        }
    }
}

struct Record {
    time: Duration,
    message: &'static str,
    params: Vec<String>,
}

#[derive(Default)]
pub struct Usage {
    enabled: bool,
    started: bool,
    records: Vec<Record>,
    commands: BTreeMap<String, u32>,
    shapes: BTreeMap<&'static str, u32>,
    pub turns: u32,
    pub opened: Arc<AtomicUsize>,
}

impl Usage {
    /// Leave it off for benchmarks, and when the options are temporary.
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }

    fn log(&mut self, message: &'static str, params: Vec<String>) {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        self.records.push(Record {
            time,
            message,
            params,
        });
    }

    pub fn command(&mut self, name: &str) {
        *self.commands.entry(name.into()).or_default() += 1;
    }

    pub fn shape(&mut self, name: &'static str) {
        *self.shapes.entry(name).or_default() += 1;
    }
}

/// Counts the PDFs that are opened.
pub struct Counted {
    pub engine: Arc<dyn PdfEngine>,
    pub opened: Arc<AtomicUsize>,
}

impl PdfEngine for Counted {
    fn name(&self) -> &'static str {
        self.engine.name()
    }

    fn open(&self, path: &Path) -> virtmus_core::Result<Arc<dyn PdfDoc>> {
        self.opened.fetch_add(1, Ordering::Relaxed);
        self.engine.open(path)
    }
}

impl State {
    /// Call once, when the library has been loaded.
    pub fn usage_start(&mut self) {
        if !self.usage.enabled {
            return;
        }
        self.usage.started = true;
        let s = &mut self.settings;
        if s.install_id == 0 {
            s.install_id = random_id();
        }
        let id = s.install_id.to_string();
        if s.app_version != VERSION {
            s.prev_version =
                std::mem::replace(&mut s.app_version, VERSION.into());
            s.launches = 1;
            self.usage.log(
                "VIRTMUS_UPGRADE",
                vec![id.clone(), s.prev_version.clone(), VERSION.into()],
            );
        }
        let launch = s.launches;
        s.launches = launch.saturating_add(1);
        self.usage.log(
            "VirtMus Version",
            vec![VERSION.into(), s.prev_version.clone(), id],
        );
        self.save_settings();
        self.log_computer();
        self.log_library();

        // So that a start counts even if the run ends badly.
        self.keep_log();

        if self.settings.upload == Upload::Yes {
            self.announce_start();
            self.upload();
        } else if self.settings.upload.ask(launch)
            && self.answer.is_none()
            && self.live.is_none()
        {
            self.ask(
                "VirtMus Usage Statistics",
                QUESTION,
                "question",
                &["Yes", "Maybe Later", "Never"],
                |s, answer| {
                    match answer {
                        0 => {
                            s.settings.check_updates = true;
                            s.set_upload(Upload::Yes);
                            s.announce_start();
                        }
                        1 => s.set_upload(Upload::Maybe),
                        // As in version 4, that also means no questions about
                        // new versions.
                        2 => {
                            s.settings.check_updates = false;
                            s.set_upload(Upload::No);
                        }
                        _ => return,
                    }
                    s.save_settings();
                },
            );
        }
    }

    pub fn set_upload(&mut self, upload: Upload) {
        let old = std::mem::replace(&mut self.settings.upload, upload);
        if !self.usage.enabled || old == upload {
            return;
        }
        match upload {
            Upload::Yes => self.upload(),
            Upload::No => {
                for f in dir().map(|d| logs(&d)).unwrap_or_default() {
                    let _ = std::fs::remove_file(f);
                }
            }
            _ => {}
        }
    }

    fn log_computer(&mut self) {
        use sysinfo::{MemoryRefreshKind, System};
        let arch = std::env::consts::ARCH;
        // The name the server knows, rather than "Darwin".
        let mac = cfg!(target_os = "macos").then(|| "Mac OS X".into());
        let name = mac
            .or_else(|| System::name().ok())
            .unwrap_or("unknown name".into());
        let version = System::os_version().unwrap_or("unknown version".into());
        self.usage.log(
            "System Config",
            vec![format!("OS: {name}, {version}, {arch}")],
        );
        let cores = std::thread::available_parallelism()
            .map_or(0, std::num::NonZero::get);
        self.usage.log(
            "CPU Info",
            vec![format!("Cores: {cores}"), format!("Arch: {arch}")],
        );
        if let Ok(mut system) = System::new() {
            system.refresh_memory_specifics(
                MemoryRefreshKind::nothing().with_ram(),
            );
            self.usage
                .log("Memory", vec![system.total_memory().to_string()]);
        }
        let sizes = self.ui().window().with_winit_window(|w| {
            w.available_monitors()
                .map(|m| format!("{}x{}", m.size().width, m.size().height))
                .collect::<Vec<_>>()
        });
        let mut screens = sizes.unwrap_or_default();
        screens.insert(0, screens.len().to_string());
        self.usage.log("Screen Size", screens);
    }

    fn log_library(&mut self) {
        let mut songs = 0;
        let mut types = BTreeMap::<String, u32>::new();
        for id in self
            .ws
            .lists
            .iter()
            .filter(|l| l.kind == Kind::AllSongs)
            .flat_map(virtmus_core::workspace::List::song_ids)
        {
            songs += 1;
            for page in &self.ws.song(id).pages {
                *types
                    .entry(file_type(page.source.path.as_ref()))
                    .or_default() += 1;
            }
        }
        let mut params = vec![format!("Songs: {songs}")];
        params.extend(counts(&types));
        self.usage.log("VirtMus Songs", params);
        self.usage
            .log("VirtMus PlayLists", vec![self.ws.lists.len().to_string()]);
    }

    /// Keep this run's log, for the next start to send.
    pub fn usage_finish(&mut self) {
        if !self.usage.started || self.settings.upload == Upload::No {
            return;
        }
        let u = &mut self.usage;
        let shapes = counts(&std::mem::take(&mut u.shapes));
        if !shapes.is_empty() {
            u.log("Page Annotations", shapes);
        }
        let mut actions = counts(&std::mem::take(&mut u.commands));
        actions.push(format!("page-turns: {}", u.turns));
        u.log("Actions", actions);
        u.log(
            "PDF Renderers",
            vec![format!(
                "{}: {}",
                self.renderer.engine_name(),
                u.opened.load(Ordering::Relaxed)
            )],
        );
        self.keep_log();
    }

    /// Write down what hasn't been sent yet. Later calls replace the file,
    /// until it's sent.
    fn keep_log(&self) {
        if self.settings.upload == Upload::No || self.usage.records.is_empty()
        {
            return;
        }
        let Some(dir) = dir() else { return };
        if let Err(e) = write_log(&dir, &self.usage.records) {
            eprintln!("The usage statistics weren't saved: {e}");
        }
        trim(&dir);
    }

    fn stats_url(&self) -> String {
        if self.settings.stats_url.is_empty() {
            URL.into()
        } else {
            self.settings.stats_url.clone()
        }
    }

    /// Tell the server about this start, in the background.
    fn announce_start(&self) {
        let url = self.stats_url();
        let s = &self.settings;
        let (id, body) = (
            s.install_id,
            start_message(s.install_id, &s.prev_version, s.upload),
        );
        std::thread::spawn(move || {
            let Some((folder, _)) = url.rsplit_once('/') else {
                return;
            };
            // It isn't repeated if it fails: the logs have the same
            // information.
            let _ = agent(&url)
                .post(format!("{folder}/{STARTS}"))
                .header("X-VirtMus-ID", id.to_string())
                .header("Content-Type", "application/json; charset=UTF-8")
                .send(&body);
        });
    }

    /// Send this run's log so far and those of earlier runs, in the
    /// background.
    fn upload(&mut self) {
        let Some(dir) = dir() else { return };
        self.keep_log();
        // What follows goes into a log of its own.
        self.usage.records.clear();
        let id = self.settings.install_id;
        let url = self.stats_url();
        std::thread::spawn(move || {
            let files = logs(&dir);
            if files.is_empty() {
                return;
            }
            if let Err(e) = send(&url, id, &files).map_err(|e| e.to_string()) {
                // Most often there is just no network. Try again next time.
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| s.usage.log("HTTP Err", vec![url, e]));
                });
            }
        });
    }
}

fn dir() -> Option<PathBuf> {
    Some(settings::file()?.parent()?.join("statistics"))
}

fn random_id() -> i64 {
    use std::hash::{BuildHasher, Hasher};
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    ((random >> 1) as i64).max(1)
}

/// Only known types: whatever else follows a dot might be part of a name.
fn file_type(path: &Path) -> String {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    match ext.as_str() {
        "pdf" | "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff"
        | "webp" | "svg" => ext,
        _ => "other".into(),
    }
}

fn counts<K: std::fmt::Display>(of: &BTreeMap<K, u32>) -> Vec<String> {
    of.iter().map(|(name, n)| format!("{name}: {n}")).collect()
}

/// The logs waiting to be sent, oldest first.
fn logs(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path());
    let ours = |p: &PathBuf| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("VirtMus-") && name.ends_with(".gz")
    };
    let mut files: Vec<_> = entries.filter(ours).collect();
    files.sort();
    files
}

fn trim(dir: &Path) {
    let files = logs(dir);
    for f in &files[..files.len().saturating_sub(KEEP)] {
        let _ = std::fs::remove_file(f);
    }
}

fn write_log(dir: &Path, records: &[Record]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let time = records.first().map_or(0, |r| r.time.as_millis());
    let mut gz = GzEncoder::new(vec![], Compression::default());
    gz.write_all(to_xml(records).as_bytes())?;
    std::fs::write(dir.join(format!("VirtMus-{time}.gz")), gz.finish()?)
}

fn to_xml(records: &[Record]) -> String {
    let escape = |t: &str| {
        t.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\" \
         standalone=\"no\"?>\n<!DOCTYPE log SYSTEM \"logger.dtd\">\n<log>\n",
    );
    for (i, r) in records.iter().enumerate() {
        let _ = write!(
            out,
            "<record>\n  <date>{}</date>\n  <millis>{}</millis>\n  \
             <sequence>{i}</sequence>\n  \
             <logger>com.ebixio.virtmus.stats</logger>\n  \
             <level>INFO</level>\n  <thread>1</thread>\n  \
             <message>{}</message>\n",
            date(r.time.as_secs()),
            r.time.as_millis(),
            escape(r.message),
        );
        for p in &r.params {
            let _ = writeln!(out, "  <param>{}</param>", escape(p));
        }
        out += "</record>\n";
    }
    out + "</log>\n"
}

/// ISO 8601, in UTC.
pub fn date(secs: u64) -> String {
    // Count from 1 March 0000, so that leap days come last.
    let days = secs / 86400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let d = day - (153 * month + 2) / 5 + 1;
    let (m, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let y = year + era * 400 + next;
    let s = secs % 86400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// The installation number is a string because the server's numbers don't have
/// enough digits.
fn start_message(id: i64, prev_version: &str, upload: Upload) -> String {
    format!(
        "{{\"version\":{VERSION:?},\"installId\":\"{id}\",\
         \"prevVersion\":{prev_version:?},\"statsEnabled\":\"{}\"}}",
        upload.name()
    )
}

fn agent(url: &str) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .https_only(url.starts_with("https:"))
        .user_agent(format!("VirtMus-{VERSION}"))
        .build()
        .into()
}

/// Send the logs, and delete them once the server has them.
fn send(
    url: &str,
    id: i64,
    files: &[PathBuf],
) -> Result<(), Box<dyn std::error::Error>> {
    use ureq::ResponseExt;
    let agent = agent(url);
    // Find out where redirects lead first: a redirected POST would lose the
    // logs.
    let url = agent
        .head(url)
        .header("X-VirtMus-ID", id.to_string())
        .call()?
        .get_uri()
        .to_string();

    let boundary = format!("VirtMus{:016x}", random_id());
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; \
         name=\"InstallId\"\r\nContent-Type: text/plain\r\n\r\n{id}\r\n"
    )
    .into_bytes();
    for f in files {
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        write!(
            body,
            "--{boundary}\r\nContent-Disposition: form-data; \
             name=\"VirtMusStats\"; filename=\"{name}\"\r\nContent-Type: \
             x-application/gzip\r\n\r\n"
        )?;
        body.extend(std::fs::read(f)?);
        body.extend(b"\r\n");
    }
    write!(body, "--{boundary}--\r\n")?;

    let request = agent.post(&url).config().max_redirects(0).build();
    let response = request
        .header("X-VirtMus-ID", id.to_string())
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body[..])?;
    if response.status() != 200 {
        return Err(format!("Status: {}", response.status()).into());
    }
    for f in files {
        let _ = std::fs::remove_file(f);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01T00:00:00Z");
        assert_eq!(date(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(date(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(date(1_798_761_599), "2026-12-31T23:59:59Z");
        assert_eq!(date(1_798_761_600), "2027-01-01T00:00:00Z");
    }

    #[test]
    fn when_to_ask() {
        assert!(!Upload::Unknown.ask(1) && Upload::Unknown.ask(2));
        assert!(!Upload::Maybe.ask(9) && Upload::Maybe.ask(10));
        assert!((1..500).all(|n| !Upload::Yes.ask(n) && !Upload::No.ask(n)));
    }

    #[test]
    fn unknown_file_types_stay_private() {
        assert_eq!(file_type("/a/b.PDF".as_ref()), "pdf");
        assert_eq!(file_type("/a/My song. For Someone".as_ref()), "other");
    }

    #[test]
    fn starts_are_announced_as_in_version_4() {
        let expected = format!(
            "{{\"version\":\"{VERSION}\",\
             \"installId\":\"9223372036854775807\",\
             \"prevVersion\":\"0.00\",\"statsEnabled\":\"Yes\"}}"
        );
        assert_eq!(start_message(i64::MAX, "0.00", Upload::Yes), expected);
    }

    #[test]
    fn log_is_xml() {
        let r = Record {
            time: Duration::from_millis(1234),
            message: "Memory",
            params: vec!["a<b & c".into()],
        };
        let xml = to_xml(&[r]);
        assert!(
            xml.contains("<date>1970-01-01T00:00:01Z</date>")
                && xml.contains("<param>a&lt;b &amp; c</param>")
        );
    }
}

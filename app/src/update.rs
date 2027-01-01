//! Tells the user when a new version has been released.

use crate::{with_state, State};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("VIRTMUS_VERSION");
/// Leads to the page of the latest release, whose address ends in its tag,
/// such as `rel-5.02`.
const URL: &str = "https://github.com/gburca/VirtMus/releases/latest";

struct Release {
    version: String,
    page: String,
}

impl State {
    /// Look for a new version, at most once a day. Only says something if
    /// there is one.
    pub fn update_start(&mut self) {
        if self.settings.check_updates
            && self.settings.update_checked != today()
        {
            self.look_for_update(false);
        }
    }

    /// Look for a new version now, and tell the user what came out of it.
    pub fn check_for_update(&mut self) {
        self.status("Checking for a new version…");
        self.look_for_update(true);
    }

    fn look_for_update(&self, asked: bool) {
        let url = if self.settings.update_url.is_empty() {
            URL.into()
        } else {
            self.settings.update_url.clone()
        };
        std::thread::spawn(move || {
            let latest = latest(&url).map_err(|e| e.to_string());
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| s.update_found(latest, asked));
            });
        });
    }

    fn update_found(&mut self, latest: Result<Release, String>, asked: bool) {
        if asked {
            self.status("");
        }
        // Never get in the way of a performance or another question. There
        // will be another day.
        if self.live.is_some() || self.answer.is_some() {
            return;
        }
        let release = match latest {
            Ok(release) => release,
            // Most often there is just no network.
            Err(e) if asked => {
                return self.message(&format!(
                    "Can't find out whether there is a new version:\n\n{e}"
                ))
            }
            Err(_) => return,
        };
        self.settings.update_checked = today();
        self.save_settings();
        if !is_newer(&release.version, VERSION) {
            if asked {
                self.message(&format!(
                    "You have the latest version of VirtMus, {VERSION}."
                ));
            }
            return;
        }
        if !asked && self.settings.skip_version == release.version {
            return;
        }
        let text = format!(
            "VirtMus {} is available. You have version {VERSION}.",
            release.version
        );
        self.ask(
            "New Version",
            &text,
            "info",
            &["Download", "Later", "Skip This Version"],
            move |s, answer| match answer {
                0 => s.browse(&release.page),
                2 => {
                    s.settings.skip_version = release.version;
                    s.save_settings();
                }
                _ => {}
            },
        );
    }
}

/// Days since 1970.
fn today() -> i32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() / 86400) as i32)
}

fn latest(url: &str) -> Result<Release, Box<dyn std::error::Error>> {
    use ureq::ResponseExt;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .https_only(url.starts_with("https:"))
        .user_agent(format!("VirtMus-{VERSION}"))
        .build()
        .into();
    let page = agent.head(url).call()?.get_uri().to_string();
    let version = version_in(&page)
        .ok_or_else(|| format!("There is no version in {page}"))?;
    Ok(Release { version, page })
}

/// `5.1` for `https://…/releases/tag/rel-5.1`.
fn version_in(page: &str) -> Option<String> {
    let version = page.rsplit_once("/rel-")?.1;
    parts(version).map(|_| version.into())
}

/// The numbers of a version, and whether it's the finished one: `5.1-alpha.1`
/// comes before `5.1`.
fn parts(version: &str) -> Option<([u32; 3], bool)> {
    let (numbers, pre) = version
        .split_once('-')
        .map_or((version, false), |(n, _)| (n, true));
    let mut out = [0; 3];
    for (i, n) in numbers.split('.').enumerate() {
        *out.get_mut(i)? = n.parse().ok()?;
    }
    Some((out, !pre))
}

fn is_newer(version: &str, than: &str) -> bool {
    parts(version) > parts(than)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_versions() {
        for (new, old) in [
            ("5.1", "5.0"),
            ("5.02", "5.0"),
            ("5.02", "5.1"),
            ("5.10", "5.02"),
            ("5.10", "5.9"),
            ("6.0", "5.10"),
            ("5.1.1", "5.1"),
            ("5.1", "5.1-alpha.1"),
        ] {
            assert!(is_newer(new, old) && !is_newer(old, new), "{new} {old}");
        }
        assert!(
            !is_newer("5.0", "5.0")
                && !is_newer("5.0", "5.0.0")
                && !is_newer("4.20", "5.0")
        );
    }

    #[test]
    fn versions_of_pages() {
        let page = "https://github.com/gburca/VirtMus/releases/tag/rel-";
        assert_eq!(version_in(&format!("{page}5.1")).as_deref(), Some("5.1"));
        let found = version_in(&format!("{page}5.02"));
        assert_eq!(found.as_deref(), Some("5.02"));
        // No release at all, or something unexpected.
        assert_eq!(
            version_in("https://github.com/gburca/VirtMus/releases"),
            None
        );
        assert_eq!(version_in(&format!("{page}new")), None);
    }

    #[test]
    fn files_have_the_version_of_the_program() {
        let version = VERSION.split('-').next().unwrap();
        assert!(version.split_once('.').unwrap().1.len() >= 2);
        let song = virtmus_core::model::Song::default().to_xml();
        assert!(song.contains(&format!("<song version=\"{version}\">")));
    }
}

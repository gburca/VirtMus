//! *Tools > Repair Library*: shows what `virtmus_core::repair` would change,
//! and lets it.

use crate::{settings, usage, with_state, App, Dialog, State};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use virtmus_core::repair::Repair;

const TITLE: &str = "Repair Library";
/// More files with the same name than this don't fit as buttons.
const MAX_CHOICES: usize = 6;

impl State {
    pub fn repair(&mut self) {
        if self.loading {
            return self.message("The library is still being loaded.");
        }
        self.when_saved(
            "Save all changes before checking the library?",
            |s| {
                // What isn't saved now is given up, as the files are what gets
                // repaired.
                if s.ws.is_dirty() {
                    s.reload(super::State::scan_library);
                } else {
                    s.scan_library();
                }
            },
        );
    }

    fn scan_library(&mut self) {
        self.show_dialog(
            Dialog::Progress,
            TITLE,
            "Checking all songs and playlists",
            &[],
            "",
        );
        let (songs, playlists) = (
            self.settings.song_dir.clone(),
            self.settings.playlist_dir.clone(),
        );
        let renderer = self.renderer.clone();
        std::thread::spawn(move || {
            let repair =
                Repair::scan(&songs, &playlists, &renderer, show_progress);
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| s.choose_files(repair));
            });
        });
    }

    /// Ask about missing files that have several others of their name, one
    /// after the other.
    fn choose_files(&mut self, mut repair: Repair) {
        let Some(unsure) = repair.unsure.last() else {
            return self.show_repair(repair);
        };
        let shown = unsure.candidates.len().min(MAX_CHOICES);
        let mut text = format!(
            "This file is missing:\n{}\n\nWhich one is it?\n",
            unsure.path
        );
        for (i, file) in unsure.candidates[..shown].iter().enumerate() {
            let _ = write!(text, "\n{}:  {}", i + 1, file.display());
        }
        if unsure.candidates.len() > shown {
            let _ = write!(
                text,
                "\n\n{} more aren't shown.",
                unsure.candidates.len() - shown
            );
        }
        let mut buttons: Vec<String> =
            (1..=shown).map(|i| i.to_string()).collect();
        buttons.extend(["None".into(), "Cancel".into()]);
        let buttons: Vec<&str> = buttons.iter().map(String::as_str).collect();
        self.ask(TITLE, &text, "question", &buttons, move |s, answer| {
            let Ok(answer) = usize::try_from(answer) else {
                return;
            };
            if answer <= shown {
                repair.choose((answer < shown).then_some(answer));
                s.choose_files(repair);
            }
        });
    }

    fn show_repair(&mut self, repair: Repair) {
        let changes = repair.has_changes();
        let mut text = repair.summary();
        if changes {
            text += "\n\nNothing has been changed yet. The old files will be \
                     kept in a backup.";
        }
        let buttons: &[&str] = if changes {
            &["Repair", "Cancel"]
        } else {
            &["OK"]
        };
        self.show_report(
            &text,
            repair.details(),
            buttons,
            move |s, answer| {
                if changes && answer == 0 {
                    s.apply_repair(repair);
                }
            },
        );
    }

    fn show_report(
        &mut self,
        text: &str,
        lines: Vec<String>,
        buttons: &[&str],
        then: impl FnOnce(&mut State, i32) + 'static,
    ) {
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_dialog_lines_width(
            lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as i32,
        );
        let lines: Vec<SharedString> =
            lines.into_iter().map(Into::into).collect();
        g.set_dialog_lines(ModelRc::new(VecModel::from(lines)));
        self.show_dialog(Dialog::Report, TITLE, text, buttons, "");
        self.answer = Some(Box::new(then));
    }

    fn apply_repair(&mut self, repair: Repair) {
        let Some(backup) = backup_dir() else {
            return self.message(
                "There is no folder for the backup, so nothing was changed.",
            );
        };
        self.show_dialog(Dialog::Progress, TITLE, "Repairing", &[], "");
        std::thread::spawn(move || {
            let result = repair.apply(&backup, show_progress);
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.close_dialog();
                    let (text, problems) = match result {
                        Ok(done) => {
                            let mut text = format!(
                                "Repaired {} file(s). The old ones are \
                                 in:\n{}",
                                done.files,
                                backup.display()
                            );
                            if !done.problems.is_empty() {
                                text += "\n\nThese files weren't changed:";
                            }
                            (text, done.problems)
                        }
                        Err(e) => (e, vec![]),
                    };
                    s.reload(move |s| {
                        s.show_report(&text, problems, &["OK"], |_, _| {});
                    });
                });
            });
        });
    }
}

fn show_progress(done: f32) {
    let _ = slint::invoke_from_event_loop(move || {
        with_state(|s| s.ui().global::<App>().set_progress(done));
    });
}

/// A new folder for every repair, next to the settings.
fn backup_dir() -> Option<PathBuf> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let name = usage::date(now)
        .replace('T', " ")
        .replace(':', ".")
        .replace('Z', "");
    Some(settings::file()?.parent()?.join("backups").join(name))
}

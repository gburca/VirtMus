//! Playing along with a recording, which turns the pages, and recording when
//! they turn.

use crate::audio::{self, Audio, Speakers};
use crate::files::Pick;
use crate::layout::Mode;
use crate::{with_state, App, Dialog, Stage, State};
use slint::{ComponentHandle, Timer, TimerMode};
use std::path::PathBuf;
use std::time::Duration;
use virtmus_core::{
    model::Song,
    track::{self, Recorder, Track, Turn},
    workspace::SongId,
};

/// How long before a turn it's announced, in seconds.
const NOTICE: f32 = 4.0;
/// Length of the bar that announces it, as a part of the page.
const BAR: f32 = 0.2;
/// How often to look where the music is.
const TICK: Duration = Duration::from_millis(30);
const RECORD: &str = "Press any key or the pedal to start the music. \
                      Then turn the pages as usual.";

/// A song, and its place in the strip of pages.
struct Part {
    song: SongId,
    name: String,
    path: PathBuf,
    track: Option<Track>,
    start: usize,
    pages: usize,
}

pub struct Along {
    parts: Vec<Part>,
    current: usize,
    /// The turns are being recorded.
    recorder: Option<Recorder>,
    speakers: Option<Speakers>,
    /// The current song's recording, unless it has none or can't be played.
    audio: Option<Audio>,
    /// The last recording has ended.
    over: bool,
    _timer: Timer,
}

impl Along {
    pub fn new<'a>(
        songs: impl IntoIterator<Item = (SongId, &'a Song)>,
        record: bool,
    ) -> Self {
        let mut start = 0;
        let parts = songs.into_iter().filter(|(_, s)| !s.pages.is_empty());
        let parts = parts
            .map(|(song, s)| {
                let part = Part {
                    song,
                    name: s.display_name(),
                    path: s.path.clone(),
                    track: s.track.clone(),
                    start,
                    pages: s.pages.len(),
                };
                start += part.pages;
                part
            })
            .collect();
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, TICK, || {
            with_state(State::follow_music);
        });
        Self {
            parts,
            current: 0,
            recorder: record.then(Recorder::default),
            speakers: None,
            audio: None,
            over: false,
            _timer: timer,
        }
    }

    fn part(&self) -> &Part {
        &self.parts[self.current]
    }

    /// The musician turns the pages, because nothing else will.
    fn by_hand(&self) -> bool {
        let part = self.part();
        let turns = part.track.as_ref().is_some_and(|t| !t.turns.is_empty());
        self.recorder.is_some()
            || self.audio.is_none()
            || (!turns && part.pages > 1)
    }

    fn load(
        &mut self,
        file: &std::path::Path,
        from: f32,
    ) -> Result<(), String> {
        let speakers = match self.speakers.take() {
            Some(open) => open,
            None => Speakers::open()?,
        };
        let audio = speakers.load(file, from);
        self.speakers = Some(speakers);
        self.audio = Some(audio?);
        Ok(())
    }
}

impl State {
    pub fn hint(&self, text: &str) {
        let line = text.replace('\n', " - ");
        self.ui().global::<App>().set_live_hint(line.into());
        if let Some(live) = &self.live {
            live.window.global::<Stage>().set_hint(text.into());
        }
    }

    fn along(&mut self) -> Option<&mut Along> {
        self.live.as_mut()?.along.as_mut()
    }

    // ---- Performing

    /// The pages have been measured: get ready to start at one of them.
    pub fn start_along(&mut self, page: usize) {
        let Some(along) = self.along() else { return };
        let song = along.parts.iter().rposition(|p| p.start <= page);
        let song = song.unwrap_or(0);
        let page = page - along.parts[song].start;
        self.open_part(song, page, false);
    }

    /// Go to a song, at one of its pages.
    fn open_part(&mut self, song: usize, page: usize, play: bool) {
        let library = self.ws.library.clone();
        let Some(along) = self.along() else { return };
        along.current = song;
        along.over = false;
        along.audio = None;
        let recording = along.recorder.is_some();
        let part = &along.parts[song];
        let (start, name) = (part.start as f32, part.name.clone());
        let mut at = page as f32;
        let mut hint = String::new();
        if let Some(track) = &part.track {
            let from = track.time_of(page);
            if !track.turns.is_empty() && !recording {
                at = track.page_at(from);
            }
            let file = library.resolve(&track.file, &part.path);
            let missing = format!("Not found: {}", track.file.path);
            let loaded =
                file.ok_or(missing).and_then(|f| along.load(&f, from));
            match (loaded, &along.audio) {
                (Ok(()), Some(audio)) if play => audio.play(),
                (Ok(()), _) if recording => hint = RECORD.into(),
                (Ok(()), _) => {
                    hint = format!(
                        "{name}\nPress any key or the pedal to start the \
                         music."
                    );
                }
                (Err(e), _) if recording => {
                    self.leave_live();
                    return self.message(&e);
                }
                (Err(e), _) => {
                    hint = format!("{e}\nTurn the pages by hand.");
                }
            }
        }
        self.hint(&hint);
        let time = if play { self.automatic_turn() } else { 0 };
        let Some(live) = &self.live else { return };
        live.window.global::<Stage>().set_countdown(0.0);
        self.live_go_to(live.strip.clamp(start + at), time);
    }

    fn automatic_turn(&self) -> i64 {
        match &self.live {
            Some(live) if live.mode != Mode::Single => self.turn_time,
            _ => 0,
        }
    }

    /// A pedal, key or button was pressed. Returns whether it was meant for
    /// the music, not for the page.
    pub fn press_play(&mut self) -> bool {
        let Some(along) = self.along() else {
            return false;
        };
        if along.over {
            let song = along.current;
            self.open_part(song, 0, false);
            return true;
        }
        let by_hand = along.by_hand();
        let (used, hint) = match &along.audio {
            Some(audio) if audio.is_paused() => {
                audio.play();
                (true, "")
            }
            Some(audio) if !by_hand => {
                audio.pause();
                (true, "Paused")
            }
            _ => (false, ""),
        };
        self.hint(hint);
        used
    }

    /// Where a turn by hand to `pos` really goes, if anywhere.
    pub fn turned_by_hand(&mut self, pos: f32) -> Option<f32> {
        let live = self.live.as_mut()?;
        let Some(along) = &mut live.along else {
            return Some(pos);
        };
        let start = along.part().start as f32;
        if let (Some(r), Some(audio)) = (&mut along.recorder, &along.audio) {
            r.turn(audio.time(), pos - start);
            return Some(pos);
        }
        let next = along.current + 1;
        let end = start + along.part().pages as f32;
        if next < along.parts.len() && pos >= end - 1e-3 {
            if along.audio.is_none() {
                self.open_part(next, 0, false);
            }
            return None;
        }
        // The song before may have a recording, so don't go back into it.
        let pos = pos.max(start);
        (pos != live.pos).then_some(pos)
    }

    /// Back to the start of the song. Returns whether that's all there is to
    /// do.
    pub fn restart_part(&mut self) -> bool {
        let Some(along) = self.along() else {
            return false;
        };
        if along.recorder.is_none() {
            let song = along.current;
            self.open_part(song, 0, false);
            return true;
        }
        let playing = along.audio.as_ref().is_some_and(|a| !a.is_paused());
        if playing {
            self.turned_by_hand(0.0);
        }
        !playing
    }

    /// Show the page that belongs to what is heard now.
    fn follow_music(&mut self) {
        let time = self.automatic_turn();
        let Some(live) = &mut self.live else { return };
        let Some(along) = &mut live.along else { return };
        let Some(audio) = &along.audio else { return };
        let next_song = along.current + 1;
        let more = next_song < along.parts.len();
        if audio.is_over() {
            if along.recorder.is_some() {
                return self.stop_live();
            }
            if more {
                return self.open_part(next_song, 0, true);
            }
            along.audio = None;
            along.over = true;
            live.window.global::<Stage>().set_mark(-1.0);
            return self.hint("");
        }
        if along.recorder.is_some() {
            return;
        }
        let now = audio.time();
        let (old, by_hand) = (live.pos, along.by_hand());
        let strip = &live.strip;
        let mut pos = old;
        // When the music turns, and to where. The next song counts too.
        let mut next = more.then(|| {
            let start = along.parts[next_song].start as f32;
            (audio.length, strip.clamp(start))
        });
        if let (false, Some(track)) = (by_hand, &along.part().track) {
            let start = along.part().start as f32;
            pos = strip.clamp(start + track.page_at(now));
            // Some turns may do nothing on this screen.
            let turn = track
                .turns_after(now)
                .iter()
                .map(|t| (Some(t.time), strip.clamp(start + t.page)))
                .find(|(_, to)| *to != pos);
            next = turn.or(next);
        }
        let left = next.and_then(|(time, _)| Some((time? - now) / NOTICE));
        let way = next.and_then(|(_, to)| strip.mark(pos, to)).unwrap_or(0.0);
        let left = left.filter(|l| way > 0.0 && (0.0..=1.0).contains(l));
        let page = strip.pages.get(pos as usize);
        let length = page.map_or(0.0, |p| {
            if matches!(live.mode, Mode::Vertical | Mode::Replace) {
                p.h
            } else {
                p.w
            }
        });
        if pos != old {
            self.live_go_to(pos, time);
        }
        let Some(live) = &self.live else { return };
        let g = live.window.global::<Stage>();
        g.set_countdown(left.unwrap_or_default());
        g.set_countdown_length(length * BAR);
        g.set_countdown_way(way);
        if !by_hand {
            g.set_mark(if way > 0.0 { way } else { -1.0 });
        }
    }

    /// Leave the live window, and offer to keep what was recorded there.
    pub fn stop_live(&mut self) {
        let along = self.live.as_mut().and_then(|l| l.along.take());
        self.leave_live();
        if let Some(along) = along {
            let song = along.part().song;
            if let Some(recorder) = along.recorder {
                self.offer_turns(song, recorder.finish());
            }
        }
    }

    fn offer_turns(&mut self, song: SongId, turns: Vec<Turn>) {
        let Some(last) = turns.last() else {
            return self.status("No page turns were recorded");
        };
        let mut text = format!(
            "Recorded {} page turn(s), the last one at {}. Keep them?",
            turns.len(),
            track::clock(last.time)
        );
        let old = self.ws.song(song).track.as_ref();
        if old.is_some_and(|t| !t.turns.is_empty()) {
            text += "\n\nThey replace the ones recorded before.";
        }
        self.ask(
            "Page Turns",
            &text,
            "question",
            &["Keep", "Discard"],
            move |s, answer| match answer {
                0 => s.set_turns(song, turns),
                1 => {}
                // It's easy to press Esc once too often.
                _ => s.offer_turns(song, turns),
            },
        );
    }

    /// Change one time in the Properties window.
    pub fn set_turn(&mut self, song: SongId, page: f32, time: &str) {
        let Some(mut track) = self.ws.song(song).track.clone() else {
            return;
        };
        match track.set_time(page, time) {
            Ok(()) => self.set_turns(song, track.turns),
            Err(e) => self.message(&e),
        }
    }

    fn set_turns(&mut self, song: SongId, turns: Vec<Turn>) {
        self.ws.edit_song(song, |s| {
            if let Some(track) = &mut s.track {
                track.turns = turns;
            }
        });
        self.status("Save the song to keep the page turns");
        self.refresh();
    }

    // ---- Preparing

    pub fn choose_track(&mut self, song: SongId) {
        let s = self.ws.song(song);
        let old = s.track.as_ref();
        let old = old.and_then(|t| self.ws.library.resolve(&t.file, &s.path));
        let near = old.as_deref().unwrap_or(&s.path);
        let dir = near.parent().unwrap_or(near).to_path_buf();
        self.pick(
            "Music Track",
            Pick::Files,
            &dir,
            Some(("Recordings", audio::EXTENSIONS)),
            move |s, files| {
                let file = files[0].as_path();
                if let Err(e) = audio::read(file) {
                    return s.message(&e);
                }
                s.ws.edit_song(song, |s| match &mut s.track {
                    // Maybe the same recording from another place.
                    Some(track) => track.file = file.into(),
                    None => {
                        s.track = Some(Track {
                            file: file.into(),
                            turns: vec![],
                        });
                    }
                });
                s.status("Next, use Song > Record Page Turns");
                s.refresh();
            },
        );
    }

    pub fn remove_track(&mut self, song: SongId) {
        let turns = self.ws.song(song).track.as_ref().map(|t| t.turns.len());
        let remove = move |s: &mut State| {
            s.ws.edit_song(song, |s| s.track = None);
            s.refresh();
        };
        match turns {
            None => {}
            Some(0) => remove(self),
            Some(n) => self.ask(
                "Remove Music Track",
                &format!("This also removes its {n} page turn(s)."),
                "question",
                &["Remove", "Cancel"],
                move |s, answer| {
                    if answer == 0 {
                        remove(s);
                    }
                },
            ),
        }
    }

    pub fn record_turns(&mut self, song: SongId) {
        let s = self.ws.song(song).clone();
        if s.track.is_some() {
            let along = Along::new([(song, &s)], true);
            self.go_live(vec![s], None, Some(along));
        }
    }

    pub fn edit_turns(&mut self, song: SongId) {
        if let Some(track) = &self.ws.song(song).track {
            self.edit_turns_text(song, &track::to_text(&track.turns));
        }
    }

    fn edit_turns_text(&mut self, song: SongId, text: &str) {
        self.ui().global::<App>().set_dialog_input(text.into());
        self.show_dialog(
            Dialog::Turns,
            "Page Turns",
            "One line for each turn: the time in the recording, and the page \
             of the song that is at the edge of the screen from then on. 3.5 \
             is halfway through page 3.",
            &["OK", "Cancel"],
            "",
        );
        self.answer = Some(Box::new(move |s, answer| {
            if answer != 0 {
                return;
            }
            let text = s.ui().global::<App>().get_dialog_input();
            match track::from_text(&text, s.ws.song(song).pages.len()) {
                Ok(turns) => s.set_turns(song, turns),
                Err(e) => {
                    s.ask(
                        "Page Turns",
                        &e,
                        "warning",
                        &["OK"],
                        move |s, _| {
                            s.edit_turns_text(song, &text);
                        },
                    );
                }
            }
        }));
    }
}

//! Performing: the full-screen strip of pages.

use crate::layout::{Mode, Strip};
use crate::play::Along;
use crate::{stats, with_state, App, LiveWindow, PageView, Stage, State};
use slint::{
    ComponentHandle, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel,
};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use virtmus_core::{
    model::Song,
    queue::{Job, JobId, Purpose},
    render::{Layer, PageSource},
    Result,
};

/// Pages kept ready beyond the visible ones.
const AHEAD: usize = 4;
const BEHIND: usize = 2;

pub struct Live {
    /// Shows the music.
    pub window: LiveWindow,
    /// The song and page, for the main window.
    titles: Vec<String>,
    set: u64,
    /// Empty until the pages have been measured.
    sources: Vec<Arc<PageSource>>,
    pub strip: Strip,
    pub mode: Mode,
    step: f32,
    pub pos: f32,
    /// The pages that exist in the window, and where the first of them is in
    /// the strip.
    views: Rc<VecModel<PageView>>,
    first: usize,
    /// A recording turns the pages.
    pub along: Option<Along>,
    _awake: Option<keepawake::KeepAwake>,
}

impl State {
    /// Play some songs as one long strip, starting at the page with this id.
    pub fn go_live(
        &mut self,
        songs: Vec<Song>,
        start: Option<u64>,
        along: Option<Along>,
    ) {
        if self.live.is_some() || songs.iter().all(|s| s.pages.is_empty()) {
            return;
        }
        let window = match LiveWindow::new() {
            Ok(window) => window,
            Err(e) => return self.message(&e.to_string()),
        };
        let percent = self.settings.scroll_percent;
        let awake = keepawake::Builder::default()
            .display(true)
            .idle(true)
            .reason("Showing sheet music")
            .app_name("VirtMus")
            .app_reverse_domain("com.virtmus.VirtMus")
            .create();
        if let Err(e) = &awake {
            eprintln!("Can't keep the screen on: {e}");
        }
        let views = Rc::new(VecModel::default());
        self.next_set += 1;
        let set = self.next_set;
        let ui = self.ui();
        let g = window.global::<Stage>();
        g.set_pages(ModelRc::from(views.clone()));
        g.set_rotation(self.settings.rotation);
        g.set_message("Loading ...".into());
        g.set_turn_time(0);
        g.set_offset(0.0);
        g.set_mark(-1.0);
        ui.global::<App>().set_live_title("Loading ...".into());
        ui.global::<App>().set_live_hint("".into());
        ui.global::<App>().set_live(true);
        ui.invoke_focus_keys();
        let titles = songs.iter().flat_map(|s| {
            let (name, count) = (s.display_name(), s.pages.len());
            (1..=count).map(move |i| format!("{name}, page {i} of {count}"))
        });
        connect(&window);
        self.live = Some(Live {
            window,
            titles: titles.collect(),
            set,
            sources: vec![],
            // Decided when the pages are laid out.
            strip: Strip::new(&[], (1.0, 1.0), Mode::Single),
            mode: Mode::Single,
            step: if percent == 0 {
                1.0
            } else {
                percent as f32 / 100.0
            },
            pos: 0.0,
            views,
            first: 0,
            along,
            _awake: awake.ok(),
        });
        self.show_stage();
        self.update_midi();

        // Measuring reads every file, so do it in the background, several
        // songs at a time.
        let start = start
            .and_then(|uid| {
                songs
                    .iter()
                    .flat_map(|s| &s.pages)
                    .position(|p| p.uid == uid)
            })
            .unwrap_or(0);
        let (renderer, library) =
            (self.renderer.clone(), self.ws.library.clone());
        std::thread::spawn(move || {
            let next = std::sync::atomic::AtomicUsize::new(0);
            let threads = std::thread::available_parallelism()
                .map_or(2, std::num::NonZero::get)
                .min(8);
            let mut done: Vec<(usize, Vec<PageSource>)> =
                std::thread::scope(|s| {
                    let work = || {
                        let mut mine = vec![];
                        loop {
                            let i = next.fetch_add(
                                1,
                                std::sync::atomic::Ordering::Relaxed,
                            );
                            let Some(song) = songs.get(i) else {
                                return mine;
                            };
                            mine.push((i, renderer.prepare(song, &library)));
                        }
                    };
                    let handles: Vec<_> =
                        (0..threads).map(|_| s.spawn(work)).collect();
                    handles
                        .into_iter()
                        .flat_map(|h| h.join().unwrap_or_default())
                        .collect()
                });
            done.sort_by_key(|(i, _)| *i);
            let sources: Vec<_> = done
                .into_iter()
                .flat_map(|(_, s)| s)
                .map(Arc::new)
                .collect();
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|state| {
                    let Some(live) =
                        state.live.as_mut().filter(|l| l.set == set)
                    else {
                        return;
                    };
                    live.sources = sources;
                    live.pos = start as f32;
                    state.live_layout();
                    state.start_along(start);
                });
            });
        });
    }

    pub fn leave_live(&mut self) {
        let Some(live) = self.live.take() else {
            return;
        };
        self.update_midi();
        self.queue.set_wanted(Purpose::Live, vec![]);
        self.ui().global::<App>().set_live(false);
        self.close_stage(live.window);
    }

    fn live_mode(&self, (width, height): (f32, f32)) -> Mode {
        let s = &self.settings;
        match s.scroll_percent {
            0 => Mode::Single,
            _ if !s.scroll_vertical => Mode::Horizontal,
            1..=99 if s.scroll_replace && height > width => Mode::Replace,
            _ => Mode::Vertical,
        }
    }

    /// Lay the strip out again, for a new window size. Keeps the position.
    pub fn live_layout(&mut self) {
        self.next_set += 1;
        let Some(live) = &self.live else { return };
        let window = live.window.window();
        let size = window.size().to_logical(window.scale_factor());
        let (w, h) = (size.width, size.height);
        // The window doesn't exist yet. This is called again when it does.
        if w < 1.0 || h < 1.0 {
            return;
        }
        let space = if self.settings.rotation % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        };
        let mode = self.live_mode(space);
        let Some(live) = &mut self.live else { return };
        if live.sources.is_empty() {
            return;
        }
        let window = live.window.clone_strong();
        let g = window.global::<Stage>();
        live.set = self.next_set;
        live.mode = mode;
        g.set_vertical(matches!(mode, Mode::Vertical | Mode::Replace));
        g.set_single(mode == Mode::Single);
        g.set_replace(mode == Mode::Replace);
        let sizes: Vec<_> = live.sources.iter().map(|s| s.size()).collect();
        live.strip = Strip::new(&sizes, space, live.mode);
        live.pos = live.strip.clamp(live.pos);
        live.views.set_vec(vec![]);
        g.set_message("".into());
        g.set_turn_time(0);
        g.set_offset(live.strip.offset(live.pos));
        self.live_pages();
    }

    /// Keep the pages around the current position in the window, and ask for
    /// missing pictures.
    fn live_pages(&mut self) {
        let ui = self.ui();
        let Some(live) = &mut self.live else { return };
        let scale = live.window.window().scale_factor();
        let total = live.sources.len();
        let visible = live.strip.visible(live.pos);
        let wanted = visible.start.saturating_sub(BEHIND)
            ..(visible.end + AHEAD).min(total);
        let old = live.range();
        if old.end <= wanted.start || wanted.end <= old.start {
            live.views.set_vec(vec![]);
            live.first = wanted.start;
        }
        while live.first < wanted.start {
            live.views.remove(0);
            live.first += 1;
        }
        while live.first > wanted.start {
            live.first -= 1;
            live.views.insert(0, live.view(live.first));
        }
        while live.range().end > wanted.end {
            live.views.remove(live.views.row_count() - 1);
        }
        while live.range().end < wanted.end {
            live.views.push(live.view(live.range().end));
        }

        let order = visible
            .clone()
            .chain(visible.end..wanted.end)
            .chain((wanted.start..visible.start).rev());
        let jobs = order
            .filter_map(|i| {
                let v = live.views.row_data(i - live.first)?;
                (!v.ready && v.message.is_empty()).then(|| Job {
                    id: JobId {
                        purpose: Purpose::Live,
                        set: live.set,
                        layer: Layer::Finished,
                        page: i,
                        width: (v.width * scale).round() as u32,
                        height: (v.height * scale).round() as u32,
                    },
                    source: live.sources[i].clone(),
                })
            })
            .collect();
        self.queue.set_wanted(Purpose::Live, jobs);

        let mark = live.strip.turn(live.pos, live.step, true);
        let mark = mark.and_then(|next| live.strip.mark(live.pos, next));
        live.window.global::<Stage>().set_mark(mark.unwrap_or(-1.0));
        let title = live.titles.get((live.pos + 0.001) as usize);
        let title = title.cloned().unwrap_or_default();
        ui.global::<App>().set_live_title(title.into());
    }

    pub fn live_page_done(
        &mut self,
        id: JobId,
        result: Result<SharedPixelBuffer<Rgba8Pixel>>,
    ) {
        let Some(live) = &mut self.live else { return };
        if id.set != live.set || !live.range().contains(&id.page) {
            return;
        }
        let row = id.page - live.first;
        let mut view = live.views.row_data(row).expect("the page is in range");
        match result {
            Ok(pixels) => {
                view.image = slint::Image::from_rgba8_premultiplied(pixels);
                view.ready = true;
            }
            Err(e) => view.message = e.into(),
        }
        live.views.set_row_data(row, view);
    }

    pub fn turn(&mut self, forward: bool) {
        if self.press_play() {
            return;
        }
        self.hint("");
        let Some(live) = &self.live else { return };
        let next = live.strip.turn(live.pos, live.step, forward);
        if let Some(pos) = next.and_then(|pos| self.turned_by_hand(pos)) {
            let Some(live) = &self.live else { return };
            let time = if live.mode == Mode::Single {
                0
            } else {
                self.turn_time
            };
            self.usage.turns += 1;
            self.live_go_to(pos, time);
        }
    }

    pub fn first_page(&mut self) {
        if !self.restart_part() {
            self.live_go_to(0.0, 0);
        }
    }

    pub fn live_go_to(&mut self, pos: f32, time: i64) {
        let Some(live) = &mut self.live else { return };
        live.pos = pos;
        let g = live.window.global::<Stage>();
        g.set_turn_time(time);
        g.set_offset(live.strip.offset(pos));
        self.live_pages();
        stats::turned(time as u64);
    }

    /// Any key turns the page, because there are many kinds of pedals.
    pub fn live_key(&mut self, text: &str, repeat: bool) {
        use slint::platform::Key;
        let is = |k: Key| text == slint::SharedString::from(k).as_str();
        let ignored = [
            Key::Shift,
            Key::ShiftR,
            Key::Control,
            Key::ControlR,
            Key::Alt,
            Key::AltGr,
            Key::Meta,
            Key::MetaR,
            Key::CapsLock,
        ];
        // Holding the pedal down must not start and stop the music.
        let along = self.live.as_ref().is_some_and(|l| l.along.is_some());
        if repeat && along {
            return;
        }
        if is(Key::Escape) {
            self.stop_live();
        } else if text == "1" || is(Key::F5) || is(Key::Home) {
            self.first_page();
        } else if is(Key::PageUp) || is(Key::LeftArrow) || is(Key::UpArrow) {
            self.turn(false);
        } else if !ignored.into_iter().any(is) {
            self.turn(true);
        }
    }
}

fn connect(window: &LiveWindow) {
    let g = window.global::<Stage>();
    g.on_turn(|forward| with_state(|s| s.turn(forward)));
    g.on_leave(|| with_state(State::stop_live));
    g.on_exit(|| with_state(State::exit));
    window.on_key(|text, repeat| {
        with_state(|s| s.live_key(&text, repeat));
        true
    });
    window.on_resized(|| with_state(State::live_layout));
    window.window().on_close_requested(|| {
        with_state(State::stop_live);
        slint::CloseRequestResponse::KeepWindowShown
    });
}

impl Live {
    fn range(&self) -> Range<usize> {
        self.first..self.first + self.views.row_count()
    }

    fn view(&self, i: usize) -> PageView {
        let r = self.strip.pages[i];
        PageView {
            x: r.x,
            y: r.y,
            width: r.w,
            height: r.h,
            // It starts to cover the page before it when that is reached.
            start: if i == 0 {
                -self.strip.offset(1.0)
            } else {
                self.strip.offset(i as f32 - 1.0)
            },
            message: self.sources[i]
                .file
                .as_ref()
                .err()
                .map(Into::into)
                .unwrap_or_default(),
            ..Default::default()
        }
    }
}

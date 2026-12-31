//! VirtMus: a virtual music stand.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod commands;
mod display;
mod draw;
mod files;
mod layout;
mod live;
mod midi;
mod pages;
mod play;
mod repair;
mod samples;
mod settings;
mod stats;
mod tree;
mod update;
mod usage;

use samples::Removal;
use settings::Settings;
use slint::winit_030::{
    winit::event::WindowEvent, EventResult, WinitWindowAccessor,
};
use slint::{
    ModelRc, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use tree::{Context, Icons, Node, Tree};
use virtmus_core::{
    engine::{Hayro, PdfEngine},
    queue::{Purpose, RenderQueue},
    render::Renderer,
    workspace::{SongId, Workspace},
    Result,
};

slint::include_modules!();

const USAGE: &str = "\
Usage: virtmus [OPTIONS] [FILES...]

FILES may be songs, playlists, PDFs or images.

  --library DIR      music folder to use this time, instead of the ones
                     in the options
  --playlist NAME    playlist to select at startup
  --live             start performing right away
  --windowed         don't take over the screen when performing
  --turn-time MS     length of the page-turn animation (default 300)
  --engine NAME      hayro (default) or pdfium
  --pdfium-lib FILE  PDFium shared library to use (implies --engine pdfium)
  --has-samples      only tell if there is sample music that can be removed:
                     exit with 0 if there is, or else with 1
  --remove-samples   delete the sample music, but not what was changed or is
                     in use, and exit
  --bench            turn pages for a few seconds, print frame timing,
                     and exit

Options set in the program are kept in a file; VIRTMUS_SETTINGS can name
another one.";

thread_local! {
    /// The state lives on the UI thread; workers send their results there.
    static STATE: RefCell<Option<Rc<RefCell<State>>>> =
        const { RefCell::new(None) };
}

/// Run `f` on the state. Must be called on the UI thread, and not from inside
/// another `with_state`.
pub fn with_state(f: impl FnOnce(&mut State)) {
    if let Some(state) = STATE.with(|s| s.borrow().clone()) {
        f(&mut state.borrow_mut());
    }
}

#[expect(clippy::struct_excessive_bools, reason = "they are switches")]
struct Arguments {
    library: Option<PathBuf>,
    playlist: Option<String>,
    live: bool,
    windowed: bool,
    turn_time: i64,
    pdfium: bool,
    pdfium_lib: Option<PathBuf>,
    bench: bool,
    files: Vec<PathBuf>,
}

impl Arguments {
    fn parse() -> Result<Self> {
        let mut o = Self {
            library: None,
            playlist: None,
            live: false,
            windowed: false,
            turn_time: 300,
            pdfium: false,
            pdfium_lib: None,
            bench: false,
            files: vec![],
        };
        let mut args = std::env::args_os().skip(1);
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or(format!("{} needs a value", arg.to_string_lossy()))
            };
            match arg.to_str().unwrap_or_default() {
                "--library" => o.library = Some(value()?.into()),
                "--playlist" => {
                    o.playlist = Some(value()?.to_string_lossy().into());
                }
                "--live" => o.live = true,
                "--windowed" => o.windowed = true,
                "--turn-time" => {
                    let time = value()?.to_string_lossy().into_owned();
                    o.turn_time = time
                        .parse::<u16>()
                        .map_err(|_| format!("{time} isn't a valid time"))?
                        .into();
                }
                "--engine" => match value()?.to_str() {
                    Some("hayro") => o.pdfium = false,
                    Some("pdfium") => o.pdfium = true,
                    _ => return Err("--engine must be hayro or pdfium".into()),
                },
                "--pdfium-lib" => {
                    o.pdfium_lib = Some(value()?.into());
                    o.pdfium = true;
                }
                "--bench" => (o.bench, o.live) = (true, true),
                "-h" | "--help" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                "--has-samples" => {
                    let found = Removal::find(&Settings::load(), false);
                    std::process::exit(found.is_empty().into());
                }
                "--remove-samples" => {
                    let mut settings = Settings::load();
                    let found = Removal::find(&settings, false);
                    if !found.is_empty() {
                        let result = found.run(&mut settings);
                        settings.save()?;
                        result?;
                    }
                    std::process::exit(0);
                }
                s if s.starts_with("--") => {
                    return Err(format!("Unknown option {s}"))
                }
                _ => o.files.push(arg.into()),
            }
        }
        if o.library.as_ref().is_some_and(|l| !l.is_dir()) {
            return Err("--library must be a folder".into());
        }
        Ok(o)
    }

    fn engine(&self) -> Result<Arc<dyn PdfEngine>> {
        if !self.pdfium {
            return Ok(Arc::new(Hayro));
        }
        #[cfg(feature = "pdfium")]
        return Ok(Arc::new(virtmus_core::engine::Pdfium::load(
            self.pdfium_lib.as_deref(),
        )?));
        #[cfg(not(feature = "pdfium"))]
        return Err("This build doesn't include PDFium".into());
    }
}

type Answer = Box<dyn FnOnce(&mut State, i32)>;
type AfterLoad = Box<dyn FnOnce(&mut State)>;

pub struct State {
    ui: slint::Weak<MainWindow>,
    settings: Settings,
    /// The options come from the command line, so don't write them.
    temporary: bool,
    ws: Workspace,
    loading: bool,
    load: u64,
    after_load: Option<AfterLoad>,
    renderer: Arc<Renderer>,
    queue: RenderQueue,
    windowed: bool,
    displays: display::Displays,
    turn_time: i64,

    icons: Icons,
    /// Playlists and tags.
    trees: [Tree; 2],
    /// The tree the selection is in.
    tree: usize,
    selection: Vec<Node>,
    /// The item that was selected last: what single-item commands work on.
    current: Option<Node>,
    anchor: Option<Node>,
    clipboard: commands::Clipboard,
    drag: Option<commands::Drag>,
    search: Option<tree::Search>,
    properties: Vec<commands::Field>,
    typed: Option<(Node, commands::Field, String)>,

    shown: pages::Shown,
    editor: pages::Editor,
    live: Option<live::Live>,
    /// Source of numbers that tell current render results from old ones.
    next_set: u64,

    answer: Option<Answer>,
    dropped: Vec<PathBuf>,
    drop_timer: Timer,
    usage: usage::Usage,
    midi: midi::Midi,
}

impl State {
    pub fn ui(&self) -> MainWindow {
        self.ui
            .upgrade()
            .expect("the window outlives the event loop")
    }

    pub fn status(&self, text: impl Into<SharedString>) {
        self.ui().global::<App>().set_status(text.into());
    }

    // ---- Loading

    /// Read the playlists and songs again, in the background.
    pub fn reload(&mut self, then: impl FnOnce(&mut State) + 'static) {
        self.load += 1;
        self.loading = true;
        self.after_load = Some(Box::new(then));
        self.selection.clear();
        (self.current, self.anchor, self.typed, self.drag) =
            (None, None, None, None);
        self.clipboard = commands::Clipboard::default();
        self.ws = Workspace::default();
        self.end_search();
        self.forget_pages();
        self.status("Re-loading all PlayLists");
        self.refresh();
        let (load, playlists, songs) = (
            self.load,
            self.settings.playlist_dir.clone(),
            self.settings.song_dir.clone(),
        );
        std::thread::spawn(move || {
            let ws = Workspace::load(&playlists, &songs);
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    if load != s.load {
                        return;
                    }
                    s.ws = ws;
                    s.loading = false;
                    let count = s.ws.lists[1].items.len();
                    s.status(format!(
                        "Finished loading all PlayLists. {count} songs."
                    ));
                    s.refresh();
                    s.ui().invoke_focus_tree();
                    let problems = std::mem::take(&mut s.ws.problems);
                    if !problems.is_empty() {
                        s.message(&format!(
                            "Some files can't be read:\n\n{}",
                            problems.join("\n")
                        ));
                    }
                    if let Some(then) = s.after_load.take() {
                        then(s);
                    }
                });
            });
        });
    }

    // ---- Selection

    pub fn current_page(&self) -> Option<(SongId, u64)> {
        self.current.as_ref().and_then(Node::page)
    }

    /// Bring trees, commands and properties up to date after any change.
    pub fn refresh(&mut self) {
        let mut trees = std::mem::take(&mut self.trees);
        for (i, t) in trees.iter_mut().enumerate() {
            let selection: &[Node] =
                if self.tree == i { &self.selection } else { &[] };
            let c = Context {
                ws: &self.ws,
                icons: &self.icons,
                selection,
                loading: self.loading,
            };
            if i == 0 {
                t.show_playlists(&c);
            } else {
                t.show_tags(&c);
            }
        }
        self.trees = trees;
        self.refresh_commands();
        self.refresh_properties();
    }

    /// Select a node in the playlists, opening whatever it's in.
    pub fn select_one(&mut self, node: Node) {
        self.tree = 0;
        let mut up = node.parent();
        while let Some(p) = up {
            up = p.parent();
            self.trees[0].expanded.insert(p);
        }
        self.anchor = Some(node.clone());
        self.set_selection(vec![node.clone()], Some(node));
        self.reveal_current();
    }

    pub fn reveal_current(&self) {
        let row = self
            .current
            .as_ref()
            .and_then(|n| self.trees[self.tree].position(n));
        if let Some(row) = row {
            self.ui().invoke_reveal(self.tree as i32, row as i32);
        }
    }

    pub fn set_selection(&mut self, nodes: Vec<Node>, current: Option<Node>) {
        self.commit_property();
        self.selection = nodes;
        self.current = current;
        let status = match &self.current {
            Some(Node::Song { song, .. } | Node::Page { song, .. }) => {
                format!("Song: {}", self.ws.song(*song).path.display())
            }
            Some(Node::List { list, .. }) => match self.ws.list(*list) {
                Some(l) if l.file.path.as_os_str().is_empty() => {
                    "PlayList: no file".into()
                }
                Some(l) => format!("PlayList: {}", l.file.path.display()),
                None => String::new(),
            },
            Some(Node::Missing { list, entry, .. }) => {
                let list = self.ws.list(*list);
                let item = list
                    .and_then(|l| Some(&l.items[l.position(*entry)?].item));
                match item {
                    Some(virtmus_core::workspace::Item::Missing(raw)) => {
                        format!("File not found: {}", raw.path)
                    }
                    _ => String::new(),
                }
            }
            _ => String::new(),
        };
        self.status(status);
        let song = self.current.as_ref().and_then(Node::song);
        if song.is_some() && song == self.shown.song {
            self.mark_thumbs();
            self.show_page(self.current_page());
        } else {
            self.show_song(song);
        }
        self.refresh();
    }

    // ---- Dialogs

    pub fn show_dialog(
        &mut self,
        kind: Dialog,
        title: &str,
        text: &str,
        buttons: &[&str],
        icon: &str,
    ) {
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_dialog_title(title.into());
        g.set_dialog_text(text.into());
        let buttons: Vec<SharedString> =
            buttons.iter().map(|b| (*b).into()).collect();
        g.set_dialog_buttons(ModelRc::new(VecModel::from(buttons)));
        g.set_dialog_icon(icon.into());
        g.set_progress(0.0);
        g.set_dialog(kind);
        g.set_dialog_serial(g.get_dialog_serial() + 1);
        self.update_midi();
    }

    pub fn close_dialog(&mut self) {
        let ui = self.ui();
        ui.global::<App>().set_dialog(Dialog::None);
        ui.invoke_focus_tree();
        self.update_midi();
    }

    /// Ask something. The answer is the number of the button, or -1 if the
    /// dialog was closed.
    pub fn ask(
        &mut self,
        title: &str,
        text: &str,
        icon: &str,
        buttons: &[&str],
        then: impl FnOnce(&mut State, i32) + 'static,
    ) {
        self.show_dialog(Dialog::Message, title, text, buttons, icon);
        self.answer = Some(Box::new(then));
    }

    pub fn message(&mut self, text: &str) {
        self.ask("VirtMus", text, "info", &["OK"], |_, _| {});
    }

    pub fn input(
        &mut self,
        title: &str,
        text: &str,
        value: &str,
        then: impl FnOnce(&mut State, Option<String>) + 'static,
    ) {
        self.ui().global::<App>().set_dialog_input(value.into());
        self.show_dialog(Dialog::Input, title, text, &["OK", "Cancel"], "");
        self.answer = Some(Box::new(move |s, answer| {
            let text = s.ui().global::<App>().get_dialog_input();
            then(s, (answer == 0).then(|| text.into()));
        }));
    }

    fn answered(&mut self, answer: i32) {
        self.close_dialog();
        if let Some(then) = self.answer.take() {
            then(self, answer);
        }
    }

    /// Offer to save, then go on unless that's cancelled or fails.
    pub fn when_saved(
        &mut self,
        question: &str,
        then: impl FnOnce(&mut State) + 'static,
    ) {
        self.commit_property();
        if !self.ws.is_dirty() {
            return then(self);
        }
        let text = format!("You have unsaved changes. {question}");
        self.ask(
            "Unsaved changes",
            &text,
            "question",
            &["Yes", "No", "Cancel"],
            |s, answer| {
                if answer == 1 || (answer == 0 && s.save_all()) {
                    then(s);
                }
            },
        );
    }

    // ---- Leaving

    pub fn exit(&mut self) {
        self.leave_live();
        if self.displays.closing() {
            // Give macOS time to put the desktop back, or it keeps an empty
            // one.
            return Timer::single_shot(Duration::from_millis(100), || {
                with_state(State::exit);
            });
        }
        self.when_saved("Save all changes before leaving?", |s| {
            let ui = s.ui();
            s.settings.layout = [
                ui.get_left_width(),
                ui.get_right_width(),
                ui.get_left_split(),
                ui.get_right_split(),
            ];
            s.settings.open = [
                ui.get_show_playlists(),
                ui.get_show_tags(),
                ui.get_show_annotations(),
                ui.get_show_thumbs(),
                ui.get_show_properties(),
            ];
            s.keep_brush();
            s.save_settings();
            s.usage_finish();
            let _ = slint::quit_event_loop();
        });
    }

    pub fn save_settings(&mut self) {
        if !self.temporary {
            if let Err(e) = self.settings.save() {
                eprintln!("The options weren't saved: {e}");
            }
        }
    }

    /// Dropped files arrive one event at a time. Collect them, then open them
    /// together.
    fn file_dropped(&mut self, path: PathBuf) {
        self.dropped.push(path);
        self.drop_timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(150),
            || {
                with_state(|s| {
                    let files = std::mem::take(&mut s.dropped);
                    if s.live.is_none() && s.answer.is_none() {
                        s.open_files(files);
                    }
                });
            },
        );
    }
}

fn connect(ui: &MainWindow) {
    let g = ui.global::<App>();
    g.on_command(|c| with_state(|s| s.command(&c)));
    g.on_answer(|a| with_state(|s| s.answered(a)));
    g.on_turn(|forward| with_state(|s| s.turn(forward)));
    g.on_tree_press(|t, row, right, toggle, range| {
        with_state(|s| s.tree_press(t, row, right, toggle, range));
    });
    g.on_tree_click(|t, row, toggle, range| {
        with_state(|s| s.tree_click(t, row, toggle, range));
    });
    g.on_tree_expand(|t, row| with_state(|s| s.tree_expand(t, row)));
    g.on_tree_double_click(|t, row| with_state(|s| s.tree_expand(t, row)));
    g.on_end_search(|| with_state(State::end_search));
    g.on_tree_key(|t, key, typing| {
        let mut used = false;
        with_state(|s| used = s.tree_key(t, &key, typing));
        used
    });
    g.on_tree_drag(|position, copy| {
        with_state(|s| s.tree_drag(position, copy));
    });
    g.on_tree_drop(|| with_state(State::tree_drop));
    g.on_tree_drag_cancel(|| with_state(State::end_drag));
    g.on_thumb_open(|i| with_state(|s| s.thumb_open(i as usize)));
    g.on_thumb_click(|i| with_state(|s| s.thumb_open(i as usize)));
    g.on_thumb_move(|from, before| {
        with_state(|s| s.thumb_move(from as usize, before as usize));
    });
    g.on_property_edited(|i, text| {
        with_state(|s| s.property_edited(i as usize, text.into()));
    });
    g.on_property_commit(|| with_state(State::commit_property));
    g.on_property_cancel(|| with_state(|s| s.typed = None));
    g.on_canvas_resized(|w, h| with_state(|s| s.canvas_resized(w, h)));
    g.on_set_zoom(|z| with_state(|s| s.set_zoom(z)));
    g.on_draw(|kind, x, y, shift| with_state(|s| s.draw(kind, x, y, shift)));
    g.on_set_tool(|t| with_state(|s| s.set_tool(t)));
    g.on_pick_color(|c| with_state(|s| s.pick_color(c)));
    g.on_brush_resized(|| with_state(State::brush_resized));
    g.on_brush_faded(|| with_state(State::brush_faded));
    g.on_deselect(|| with_state(State::deselect));
    g.on_text_edited(|| with_state(|s| s.preview_text()));
    g.on_type_sign(|sign, selected| {
        let mut new = selected.clone();
        with_state(|s| new = s.type_sign(&sign, &selected));
        new
    });
    g.on_end_text(|keep| with_state(|s| s.end_text(keep)));
    g.on_midi_learn(|forward| with_state(|s| s.learn_midi(forward)));
    g.on_midi_clear(|forward| with_state(|s| s.clear_midi(forward)));
    g.on_midi_choose(|device, channel| {
        with_state(|s| s.choose_midi(device as usize, channel as usize));
    });
    g.on_set_scroll_amount(|p| with_state(|s| s.set_scroll_amount(p)));
    ui.on_key(|text, repeat| {
        let mut used = false;
        with_state(|s| {
            used = s.live.is_some();
            if used {
                s.live_key(&text, repeat);
            }
        });
        used
    });
    ui.window().on_close_requested(|| {
        with_state(State::exit);
        slint::CloseRequestResponse::KeepWindowShown
    });
    // Slint only supports drags within the app, so take desktop drops from
    // winit directly. winit 0.30 reports them on Windows, macOS and X11, but
    // not on Wayland.
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        if let Some(ui) = weak.upgrade() {
            let g = ui.global::<App>();
            match event {
                WindowEvent::HoveredFile(_) => g.set_drop_hover(true),
                WindowEvent::HoveredFileCancelled => g.set_drop_hover(false),
                WindowEvent::DroppedFile(path) => {
                    g.set_drop_hover(false);
                    with_state(|s| s.file_dropped(path.clone()));
                }
                _ => {}
            }
        }
        EventResult::Propagate
    });
}

fn run() -> Result<()> {
    let args = Arguments::parse()?;
    let engine = args.engine()?;
    let mut settings = Settings::load();
    let temporary = args.library.is_some();
    if let Some(dir) = &args.library {
        settings.playlist_dir.clone_from(dir);
        settings.song_dir.clone_from(dir);
    }
    let ui = MainWindow::new().map_err(|e| e.to_string())?;

    let usage = usage::Usage::new(!temporary && !args.bench);
    let engine = Arc::new(usage::Counted {
        engine,
        opened: usage.opened.clone(),
    });
    let renderer = Arc::new(Renderer::new(engine));
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get() / 2)
        .clamp(1, 6);
    let queue = RenderQueue::new(threads, renderer.clone(), |id, result| {
        // Copy the pixels here, on the worker, to keep the UI thread free for
        // animation.
        let pixels = result.map(|b| {
            SharedPixelBuffer::clone_from_slice(&b.rgba, b.width, b.height)
        });
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| match id.purpose {
                Purpose::Live => s.live_page_done(id, pixels),
                Purpose::Editor => s.editor_done(id, pixels),
                Purpose::Thumbs => s.thumb_done(id, pixels),
            });
        });
    });

    let g = ui.global::<App>();
    g.set_version(env!("VIRTMUS_VERSION").into());
    g.set_scroll_amount(settings.scroll_percent);
    let [left, right, left_split, right_split] = settings.layout;
    ui.set_left_width(left);
    ui.set_right_width(right);
    ui.set_left_split(left_split);
    ui.set_right_split(right_split);
    let [playlists, tags, annotations, thumbs, properties] = settings.open;
    ui.set_show_playlists(playlists);
    ui.set_show_tags(tags);
    ui.set_show_annotations(annotations);
    ui.set_show_thumbs(thumbs);
    ui.set_show_properties(properties);

    let state = State {
        ui: ui.as_weak(),
        settings,
        temporary,
        ws: Workspace::default(),
        loading: false,
        load: 0,
        after_load: None,
        renderer,
        queue,
        windowed: args.windowed,
        displays: display::Displays::default(),
        turn_time: args.turn_time,
        icons: Icons::new(&g),
        trees: Default::default(),
        tree: 0,
        selection: vec![],
        current: None,
        anchor: None,
        clipboard: commands::Clipboard::default(),
        drag: None,
        search: None,
        properties: vec![],
        typed: None,
        shown: pages::Shown::default(),
        editor: pages::Editor::default(),
        live: None,
        next_set: 0,
        answer: None,
        dropped: vec![],
        drop_timer: Timer::default(),
        usage,
        midi: midi::Midi::default(),
    };
    g.set_playlist_rows(ModelRc::from(state.trees[0].rows.clone()));
    g.set_tag_rows(ModelRc::from(state.trees[1].rows.clone()));
    state.connect_thumbs();
    STATE.with(|s| *s.borrow_mut() = Some(Rc::new(RefCell::new(state))));
    connect(&ui);
    ui.show().map_err(|e| e.to_string())?;

    let Arguments {
        playlist,
        live,
        bench,
        files,
        ..
    } = args;
    let bench_timer: Rc<RefCell<Option<Timer>>> = Rc::default();
    let bench_started = bench_timer.clone();
    with_state(|s| {
        s.reload(move |s| {
            if let Some(name) = playlist {
                match s
                    .ws
                    .lists
                    .iter()
                    .find(|l| l.name().eq_ignore_ascii_case(&name))
                    .map(|l| l.id)
                {
                    Some(list) => s.select_one(Node::List { tag: None, list }),
                    None => {
                        s.message(&format!("No playlist is called {name}"));
                    }
                }
            }
            if !files.is_empty() {
                s.open_arguments(files);
            } else if s.settings.song_dir.as_os_str().is_empty() {
                s.welcome();
            }
            if live {
                s.command("go-live");
            }
            s.usage_start();
            if !s.temporary && !bench {
                s.update_start();
            }
            if bench {
                *bench_started.borrow_mut() = Some(stats::start(s));
            }
        });
    });
    ui.run().map_err(|e| e.to_string())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("virtmus: {e}");
        std::process::exit(1);
    }
}

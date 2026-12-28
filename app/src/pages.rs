//! The thumbnails of the selected song, and drawing annotations on the selected page.

use crate::{with_state, App, State, Thumb, Tool};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use virtmus_core::{
    annot::{self, Annotation, Brush, Shape},
    queue::{Job, JobId, Purpose},
    render::{Layer, PageSource},
    workspace::SongId,
    Result,
};

const THUMB: (f32, f32) = (130.0, 180.0);
/// Keeps pictures within what every graphics card can show.
const MAX_PIXELS: f32 = 8192.0;

type Pixels = Result<SharedPixelBuffer<Rgba8Pixel>>;

#[derive(Default)]
pub struct Shown {
    pub song: Option<SongId>,
    /// Bumped to recognise measurements that arrive late.
    load: u64,
    set: u64,
    pages: Vec<(u64, Arc<PageSource>)>,
    thumbs: Rc<VecModel<Thumb>>,
}

#[derive(Default)]
pub struct Editor {
    pub page: Option<(SongId, u64)>,
    source: Option<Arc<PageSource>>,
    canvas: (f32, f32),
    zoom: f32,
    /// The zoom was chosen by hand: keep it when the window changes.
    zoomed: bool,
    view: (f32, f32),
    page_set: u64,
    page_ready: bool,
    annotation_set: u64,
    /// In canvas units.
    stroke: Vec<(f32, f32)>,
    /// Annotations as they were before each change.
    undo: Vec<(SongId, u64, Option<Annotation>)>,
}

impl State {
    pub fn connect_thumbs(&self) {
        self.ui().global::<App>().set_thumbs(ModelRc::from(self.shown.thumbs.clone()));
    }

    /// Show a song's pages, or bring them up to date.
    pub fn show_song(&mut self, song: Option<SongId>) {
        if song != self.shown.song {
            self.shown.song = song;
            self.shown.pages.clear();
            self.shown.thumbs.set_vec(vec![]);
            self.queue.set_wanted(Purpose::Thumbs, vec![]);
        }
        self.shown.load += 1;
        let Some(id) = song else { return self.show_page(None) };
        let (song, library) = (self.ws.song(id).clone(), self.ws.library.clone());
        let (renderer, load) = (self.renderer.clone(), self.shown.load);
        std::thread::spawn(move || {
            let sources = renderer.prepare(&song, &library);
            let pages = song.pages.iter().map(|p| p.uid).zip(sources).collect();
            let _ = slint::invoke_from_event_loop(move || with_state(|s| s.song_ready(load, pages)));
        });
    }

    fn song_ready(&mut self, load: u64, pages: Vec<(u64, PageSource)>) {
        let (true, Some(song)) = (load == self.shown.load, self.shown.song) else { return };
        let old: Vec<_> = std::mem::take(&mut self.shown.pages).into_iter().zip(self.shown.thumbs.iter()).collect();
        let mut thumbs = vec![];
        for (uid, source) in pages {
            let (w, h) = source.size();
            let scale = (THUMB.0 / w).min(THUMB.1 / h);
            let name = self.ws.page(song, uid).map(|(_, p)| p.display_name()).unwrap_or_default();
            let mut thumb = Thumb {
                label: shorten(&name).into(),
                name: name.into(),
                width: w * scale,
                height: h * scale,
                message: source.file.as_ref().err().map(Into::into).unwrap_or_default(),
                ..Default::default()
            };
            // Keep the pictures that are still right.
            if let Some((_, t)) = old.iter().find(|((u, s), t)| *u == uid && t.ready && same_picture(s, &source)) {
                (thumb.image, thumb.ready) = (t.image.clone(), true);
            }
            thumbs.push(thumb);
            self.shown.pages.push((uid, Arc::new(source)));
        }
        self.shown.thumbs.set_vec(thumbs);
        self.mark_thumbs();
        self.request_thumbs();
        self.show_page(self.current_page());
    }

    fn request_thumbs(&mut self) {
        self.next_set += 1;
        self.shown.set = self.next_set;
        let scale = self.ui().window().scale_factor();
        let jobs = self.shown.pages.iter().zip(self.shown.thumbs.iter()).enumerate();
        let jobs = jobs
            .filter(|(_, (_, t))| !t.ready && t.message.is_empty())
            .map(|(i, ((_, source), t))| Job {
                id: JobId {
                    purpose: Purpose::Thumbs,
                    set: self.shown.set,
                    layer: Layer::Finished,
                    page: i,
                    width: (t.width * scale).round() as u32,
                    height: (t.height * scale).round() as u32,
                },
                source: source.clone(),
            })
            .collect();
        self.queue.set_wanted(Purpose::Thumbs, jobs);
    }

    pub fn thumb_done(&mut self, id: JobId, result: Pixels) {
        if id.set != self.shown.set {
            return;
        }
        let Some(mut t) = self.shown.thumbs.row_data(id.page) else { return };
        match result {
            Ok(p) => (t.image, t.ready) = (Image::from_rgba8_premultiplied(p), true),
            Err(e) => t.message = e.into(),
        }
        self.shown.thumbs.set_row_data(id.page, t);
    }

    /// Highlight the thumbnail of the selected page.
    pub fn mark_thumbs(&self) {
        let uid = self.current_page().map(|p| p.1);
        for (i, ((u, _), mut t)) in self.shown.pages.iter().zip(self.shown.thumbs.iter()).enumerate() {
            let selected = uid == Some(*u);
            if t.selected != selected {
                t.selected = selected;
                self.shown.thumbs.set_row_data(i, t);
                if selected {
                    self.ui().invoke_reveal_thumb(i as i32);
                }
            }
        }
    }

    pub fn thumb_uid(&self, i: usize) -> Option<u64> {
        self.shown.pages.get(i).map(|p| p.0)
    }

    // ---- The Annotations window

    pub fn show_page(&mut self, page: Option<(SongId, u64)>) {
        let source = page.and_then(|(song, uid)| {
            let pages = self.shown.pages.iter().filter(|_| self.shown.song == Some(song));
            pages.into_iter().find(|(u, _)| *u == uid).map(|(_, s)| s.clone())
        });
        let ui = self.ui();
        let g = ui.global::<App>();
        let e = &mut self.editor;
        let same_page = e.page == page;
        let old = std::mem::replace(&mut e.source, source.clone());
        e.page = page;
        g.set_has_page(source.is_some());
        let Some(source) = source else {
            g.set_page_image(Default::default());
            g.set_annotation_image(Default::default());
            return self.queue.set_wanted(Purpose::Editor, vec![]);
        };
        let same = same_page && old.as_ref().is_some_and(|o| same_picture(o, &source));
        if same {
            return;
        }
        g.set_page_error(source.file.as_ref().err().map(Into::into).unwrap_or_default());
        e.canvas = source.canvas();
        g.set_canvas_width(e.canvas.0);
        g.set_canvas_height(e.canvas.1);
        self.hide_stroke();
        let only_annotation = same_page && old.is_some_and(|o| o.file == source.file && o.page_num == source.page_num);
        if !only_annotation {
            g.set_page_image(Default::default());
            g.set_annotation_image(Default::default());
            self.editor.zoomed &= same_page;
            self.fit();
        }
        self.request_editor(!only_annotation);
    }

    fn fit(&mut self) {
        let ui = self.ui();
        let e = &mut self.editor;
        if !e.zoomed && e.canvas.0 > 0.0 {
            e.zoom = (e.view.0 / e.canvas.0).min(e.view.1 / e.canvas.1).clamp(0.1, 1.0);
            ui.global::<App>().set_zoom(e.zoom);
        }
    }

    pub fn canvas_resized(&mut self, w: f32, h: f32) {
        self.editor.view = (w, h);
        let before = self.editor.zoom;
        self.fit();
        if self.editor.zoom != before && self.editor.source.is_some() {
            self.request_editor(true);
        }
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.editor.zoom = zoom.clamp(0.1, 1.0);
        self.editor.zoomed = true;
        self.ui().global::<App>().set_zoom(self.editor.zoom);
        self.request_editor(true);
    }

    fn request_editor(&mut self, page_too: bool) {
        self.next_set += 1;
        let ui = self.ui();
        let e = &mut self.editor;
        let Some(source) = &e.source else { return };
        if source.file.is_err() {
            return;
        }
        let scale = e.zoom * ui.window().scale_factor();
        let scale = scale.min(MAX_PIXELS / e.canvas.0.max(e.canvas.1));
        e.annotation_set = self.next_set;
        if page_too {
            (e.page_set, e.page_ready) = (self.next_set, false);
        }
        let job = |layer, set| Job {
            id: JobId {
                purpose: Purpose::Editor,
                set,
                layer,
                page: 0,
                width: (e.canvas.0 * scale).round() as u32,
                height: (e.canvas.1 * scale).round() as u32,
            },
            source: source.clone(),
        };
        let mut jobs = vec![];
        if !e.page_ready {
            jobs.push(job(Layer::Page, e.page_set));
        }
        if source.annotation.is_some() {
            jobs.push(job(Layer::Annotation, e.annotation_set));
        } else {
            ui.global::<App>().set_annotation_image(Default::default());
        }
        self.queue.set_wanted(Purpose::Editor, jobs);
    }

    pub fn editor_done(&mut self, id: JobId, result: Pixels) {
        let ui = self.ui();
        let g = ui.global::<App>();
        match (id.layer, result) {
            (Layer::Page, result) if id.set == self.editor.page_set => {
                self.editor.page_ready = true;
                match result {
                    Ok(p) => g.set_page_image(Image::from_rgba8_premultiplied(p)),
                    Err(e) => g.set_page_error(e.into()),
                }
            }
            (Layer::Annotation, Ok(p)) if id.set == self.editor.annotation_set => {
                g.set_annotation_image(Image::from_rgba8_premultiplied(p));
                if self.editor.stroke.is_empty() {
                    // The shape just drawn is part of the picture now.
                    self.hide_stroke();
                }
            }
            _ => {}
        }
    }

    fn hide_stroke(&self) {
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_stroke_visible(false);
        g.set_rect_visible(false);
    }

    /// Mouse on the page: 0 pressed, 1 moved, 2 released, 3 cancelled.
    pub fn draw(&mut self, kind: i32, x: f32, y: f32) {
        let ui = self.ui();
        let g = ui.global::<App>();
        let (tool, size) = (g.get_tool(), g.get_brush_size());
        let e = &mut self.editor;
        let round = |v: f32| (v * 10.0).round() / 10.0;
        let at = (
            round((x / e.zoom).clamp(0.0, e.canvas.0)),
            round((y / e.zoom).clamp(0.0, e.canvas.1)),
        );
        match kind {
            0 => e.stroke = vec![at],
            3 => {
                e.stroke.clear();
                return self.hide_stroke();
            }
            _ if e.stroke.is_empty() => return,
            _ => {
                if tool != Tool::Freehand {
                    e.stroke.truncate(1);
                }
                if e.stroke.last() != Some(&at) {
                    e.stroke.push(at);
                }
            }
        }
        // Show it at once, at screen size.
        let on_screen = |(x, y): (f32, f32)| (x * e.zoom, y * e.zoom);
        let (first, last) = (on_screen(e.stroke[0]), on_screen(*e.stroke.last().expect("not empty")));
        let dot = tool == Tool::Freehand && e.stroke.len() == 1;
        if tool == Tool::Rectangle || dot {
            let grow = if dot { size / 2.0 } else { 0.0 };
            g.set_rect_x(first.0.min(last.0) - grow);
            g.set_rect_y(first.1.min(last.1) - grow);
            g.set_rect_width((first.0 - last.0).abs() + 2.0 * grow);
            g.set_rect_height((first.1 - last.1).abs() + 2.0 * grow);
        } else {
            let mut path = String::new();
            for (i, p) in e.stroke.iter().enumerate() {
                let (x, y) = on_screen(*p);
                let _ = write!(path, "{} {x} {y} ", if i == 0 { "M" } else { "L" });
            }
            g.set_stroke_path(path.into());
        }
        g.set_rect_visible(tool == Tool::Rectangle || dot);
        g.set_stroke_visible(tool != Tool::Rectangle && !dot);

        if kind == 2 {
            let points = std::mem::take(&mut e.stroke);
            let shape = match tool {
                Tool::Freehand => Shape::Line(points),
                _ if points.len() < 2 => return self.hide_stroke(),
                Tool::Line => Shape::Line(points),
                Tool::Rectangle => Shape::Rect { from: points[0], to: points[1] },
            };
            let color = g.get_brush();
            let brush = Brush {
                rgb: [color.red(), color.green(), color.blue()],
                opacity: g.get_brush_opacity().round() / 100.0,
                size: round(size / e.zoom),
            };
            let (Some((song, uid)), Some(source)) = (e.page, &e.source) else { return };
            match annot::add_shape(source.annotation.as_ref(), e.canvas, &shape, &brush) {
                Ok(a) => {
                    self.usage.shape(match &shape {
                        Shape::Rect { .. } => "ShapeRect",
                        Shape::Line(points) if points.len() == 1 => "ShapePoint",
                        Shape::Line(_) => "ShapeLine",
                    });
                    self.annotate(song, uid, Some(a))
                }
                Err(e) => {
                    self.hide_stroke();
                    self.message(&e);
                }
            }
        }
    }

    /// Replace a page's annotations.
    pub fn annotate(&mut self, song: SongId, uid: u64, new: Option<Annotation>) {
        let Some((_, page)) = self.ws.page(song, uid) else { return };
        let old = page.annotation.clone();
        if old == new {
            return;
        }
        self.editor.undo.push((song, uid, old));
        self.set_annotation(song, uid, new);
    }

    fn set_annotation(&mut self, song: SongId, uid: u64, new: Option<Annotation>) {
        self.ws.edit_page(song, uid, |p| p.annotation = new.clone());
        if self.shown.song == Some(song) {
            if let Some(i) = self.shown.pages.iter().position(|p| p.0 == uid) {
                // The file hasn't changed, so there's no need to measure it again.
                let mut source = (*self.shown.pages[i].1).clone();
                source.annotation = new;
                self.shown.pages[i].1 = Arc::new(source);
                if let Some(mut t) = self.shown.thumbs.row_data(i) {
                    t.ready = false;
                    self.shown.thumbs.set_row_data(i, t);
                }
                self.request_thumbs();
            }
        }
        self.show_page(self.editor.page);
        self.refresh();
    }

    pub fn can_undo(&self) -> bool {
        self.editor.undo.iter().any(|(s, u, _)| self.editor.page == Some((*s, *u)))
    }

    pub fn undo(&mut self) {
        let Some(i) = self.editor.undo.iter().rposition(|(s, u, _)| self.editor.page == Some((*s, *u))) else {
            return;
        };
        let (song, uid, old) = self.editor.undo.remove(i);
        self.set_annotation(song, uid, old);
    }

    pub fn forget_pages(&mut self) {
        self.editor.undo.clear();
        self.show_song(None);
    }

    pub fn editor_source(&self) -> Option<Arc<PageSource>> {
        self.editor.source.clone()
    }
}

/// Leave out the middle, because the end of a name tells the pages apart.
fn shorten(name: &str) -> String {
    const FITS: usize = 18;
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= FITS {
        return name.into();
    }
    let keep = (FITS - 3) / 2;
    let part = |c: &[char]| c.iter().collect::<String>();
    format!("{}...{}", part(&chars[..keep]), part(&chars[chars.len() - keep - 1..]))
}

fn same_picture(a: &PageSource, b: &PageSource) -> bool {
    a.file == b.file
        && a.page_num == b.page_num
        && a.rotation == b.rotation
        && a.native == b.native
        && a.annotation == b.annotation
}

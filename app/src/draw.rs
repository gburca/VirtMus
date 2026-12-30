//! What the mouse does on the page in the Annotations window: drawing,
//! picking, erasing, typing.

use crate::{settings::ToolBrush, App, State, TextRange, Tool};
use slint::{Color, ComponentHandle, Image, SharedPixelBuffer};
use std::rc::Rc;
use virtmus_core::{
    annot::{self, Annotation, Brush, Shape},
    marks::{Area, Change, Kind, Look, Marks},
    notation::{self, Level, Parts},
};

type Point = (f32, f32);

/// How close to a mark is close enough, on screen.
const REACH: f32 = 6.0;
/// Below this a press is a click and not a drag.
const DRAG: f32 = 3.0;

/// An annotation that isn't kept yet. It's `None` if nothing is left of it.
pub struct Draft(pub Option<Annotation>);

#[derive(Default)]
pub struct Drawing {
    /// In canvas units.
    pub stroke: Vec<Point>,
    /// What to show instead of the page's annotation while something is going
    /// on.
    pub draft: Option<Draft>,
    /// The marks of what's shown, once they were needed.
    marks: Option<(Annotation, Rc<Marks>)>,
    selected: Option<usize>,
    pub drag: Option<Drag>,
    typing: Option<Typing>,
}

pub struct Drag {
    marks: Rc<Marks>,
    mark: usize,
    from: Point,
    stretch: bool,
    moved: Option<Change>,
}

struct Typing {
    at: Point,
    /// The text that is being changed, and how it looked.
    old: Option<(Rc<Marks>, usize)>,
    look: ([u8; 3], f32, f32),
}

/// Where the brush of a tool is in the settings.
fn slot(tool: Tool) -> Option<usize> {
    match tool {
        Tool::Pen => Some(0),
        Tool::Highlighter => Some(1),
        Tool::Line => Some(2),
        Tool::Rectangle => Some(3),
        Tool::Text => Some(4),
        Tool::Select | Tool::Eraser => None,
    }
}

fn distance(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn round(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

/// The nearest point that makes the line level, upright or diagonal.
fn straighten(from: Point, to: Point) -> Point {
    let step = std::f32::consts::FRAC_PI_4;
    let angle = ((to.1 - from.1).atan2(to.0 - from.0) / step).round() * step;
    let along = (to.0 - from.0) * angle.cos() + (to.1 - from.1) * angle.sin();
    (
        round(from.0 + along * angle.cos()),
        round(from.1 + along * angle.sin()),
    )
}

impl State {
    // ---- Tools and brushes

    pub fn set_tool(&mut self, tool: Tool) {
        self.commit_text();
        self.keep_brush();
        self.deselect();
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_tool(tool);
        let kind = match tool {
            Tool::Rectangle => Kind::Rect,
            Tool::Text => Kind::Text,
            _ => Kind::Stroke,
        };
        self.show_size(kind, tool == Tool::Highlighter);
        g.set_brush_used(slot(tool).is_some());
        if let Some(b) = slot(tool).map(|i| self.settings.brushes[i]) {
            self.show_brush(b);
        }
    }

    /// Remember the colour and sizes for the tool they were chosen for.
    pub fn keep_brush(&mut self) {
        let tool = self.ui().global::<App>().get_tool();
        if let Some(i) = slot(tool) {
            let (rgb, opacity, size) = self.brush();
            self.settings.brushes[i] = ToolBrush { rgb, opacity, size };
        }
    }

    /// Colour, opacity in percent, and size on screen.
    fn brush(&self) -> ([u8; 3], f32, f32) {
        let ui = self.ui();
        let g = ui.global::<App>();
        let c = g.get_brush();
        (
            [c.red(), c.green(), c.blue()],
            g.get_brush_opacity().round(),
            g.get_brush_size().round(),
        )
    }

    fn show_brush(&self, b: ToolBrush) {
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_brush(Color::from_rgb_u8(b.rgb[0], b.rgb[1], b.rgb[2]));
        g.set_brush_opacity(b.opacity);
        g.set_brush_size(b.size.round().clamp(1.0, g.get_size_max()));
    }

    fn show_size(&self, kind: Kind, wide: bool) {
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_size_label(
            if kind == Kind::Rect {
                "Corners"
            } else {
                "Size"
            }
            .into(),
        );
        g.set_size_max(if kind == Kind::Text {
            72.0
        } else if wide {
            40.0
        } else {
            24.0
        });
    }

    pub fn pick_color(&mut self, color: Color) {
        self.ui().global::<App>().set_brush(color);
        self.change_selected(Change::Color([
            color.red(),
            color.green(),
            color.blue(),
        ]));
        self.preview_text();
    }

    pub fn brush_resized(&mut self) {
        self.change_selected(Change::Size(self.brush().2 / self.editor.zoom));
        self.preview_text();
    }

    pub fn brush_faded(&mut self) {
        self.change_selected(Change::Opacity(self.brush().1 / 100.0));
        self.preview_text();
    }

    // ---- Marks

    fn reach(&self) -> f32 {
        REACH / self.editor.zoom
    }

    fn marks(&mut self) -> Option<Rc<Marks>> {
        let e = &mut self.editor;
        let shown = match &e.drawing.draft {
            Some(Draft(draft)) => draft.clone(),
            None => e.source.as_ref()?.annotation.clone(),
        }?;
        if let Some((of, marks)) = &e.drawing.marks {
            if *of == shown {
                return Some(marks.clone());
            }
        }
        match Marks::new(&shown) {
            Ok(m) => {
                let m = Rc::new(m);
                e.drawing.marks = Some((shown, m.clone()));
                Some(m)
            }
            Err(e) => {
                self.status(e);
                None
            }
        }
    }

    fn select_mark(&mut self, marks: &Marks, i: usize) {
        self.editor.drawing.selected = Some(i);
        self.show_selection(marks.area(i));
        let Look {
            kind,
            rgb,
            opacity,
            size,
        } = marks.look(i);
        let size = size * self.editor.zoom;
        self.show_size(kind, size > 24.0);
        self.show_brush(ToolBrush {
            rgb,
            opacity: (opacity * 100.0).round(),
            size,
        });
        self.ui().global::<App>().set_brush_used(true);
    }

    fn show_selection(&self, (x, y, w, h): Area) {
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_mark_x(x);
        g.set_mark_y(y);
        g.set_mark_width(w);
        g.set_mark_height(h);
        g.set_mark_selected(true);
    }

    pub fn deselect(&mut self) {
        let d = &mut self.editor.drawing;
        if d.selected.take().is_some() {
            let ui = self.ui();
            let g = ui.global::<App>();
            g.set_mark_selected(false);
            g.set_brush_used(slot(g.get_tool()).is_some());
        }
    }

    pub fn delete_mark(&mut self) {
        let Some((marks, i)) = self.marks().zip(self.editor.drawing.selected)
        else {
            return;
        };
        self.deselect();
        self.annotate_page(marks.without(i));
    }

    fn change_selected(&mut self, change: Change) {
        let Some((marks, i)) = self.marks().zip(self.editor.drawing.selected)
        else {
            return;
        };
        self.replace_mark(&marks, i, &change);
    }

    fn replace_mark(&mut self, marks: &Marks, i: usize, change: &Change) {
        match marks.changed(i, change) {
            Ok(a) => self.annotate_page(Some(a)),
            Err(e) => self.message(&e),
        }
        // Changing a mark can move its edges.
        if let Some(marks) = self
            .marks()
            .filter(|m| i < m.len() && self.editor.drawing.selected == Some(i))
        {
            self.show_selection(marks.area(i));
        }
    }

    fn annotate_page(&mut self, new: Option<Annotation>) {
        self.editor.drawing.draft = None;
        if let Some((song, uid)) = self.editor.page {
            self.annotate(song, uid, new);
        }
    }

    /// Show something else than the page's annotation for now.
    fn show_draft(&mut self, draft: Option<Draft>) {
        self.editor.drawing.draft = draft;
        self.request_editor(false);
    }

    /// Another page is shown: whatever was going on is over.
    pub fn stop_drawing(&mut self) {
        self.deselect();
        self.editor.drawing = Drawing::default();
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_typing(false);
        g.set_preview_visible(false);
        self.hide_stroke();
    }

    // ---- The mouse

    /// Mouse on the page: 0 pressed, 1 moved, 2 released, 3 cancelled.
    pub fn draw(&mut self, kind: i32, x: f32, y: f32, shift: bool) {
        let tool = self.ui().global::<App>().get_tool();
        let was_typing = self.editor.drawing.typing.is_some();
        if kind == 0 {
            self.commit_text();
        }
        let e = &self.editor;
        if e.source.is_none() || e.zoom <= 0.0 {
            return;
        }
        let at = (
            round((x / e.zoom).clamp(0.0, e.canvas.0)),
            round((y / e.zoom).clamp(0.0, e.canvas.1)),
        );
        match tool {
            Tool::Select => self.pick_mark(kind, at),
            Tool::Eraser => self.erase(kind, at),
            Tool::Text => match kind {
                // A click next to a text only finishes that one.
                0 if !was_typing => self.editor.drawing.stroke = vec![at],
                2 if !std::mem::take(&mut self.editor.drawing.stroke)
                    .is_empty() =>
                {
                    self.type_at(at);
                }
                _ => {}
            },
            _ => self.stroke(tool, kind, at, shift),
        }
    }

    fn stroke(&mut self, tool: Tool, kind: i32, at: Point, shift: bool) {
        let ui = self.ui();
        let g = ui.global::<App>();
        let size = g.get_brush_size().round();
        let free = matches!(tool, Tool::Pen | Tool::Highlighter);
        let e = &mut self.editor;
        let points = &mut e.drawing.stroke;
        match kind {
            0 => *points = vec![at],
            3 => {
                points.clear();
                return self.hide_stroke();
            }
            _ if points.is_empty() => return,
            _ if free => {
                // Leave out the smallest steps: they are the shaking of the
                // hand.
                let last = points[points.len() - 1];
                if distance(last, at) * e.zoom
                    >= if kind == 2 { 0.5 } else { 2.0 }
                {
                    points.push(at);
                }
            }
            _ => {
                points.truncate(1);
                let at = if shift && tool == Tool::Line {
                    straighten(points[0], at)
                } else {
                    at
                };
                if distance(points[0], at) * e.zoom >= DRAG {
                    points.push(at);
                }
            }
        }
        // Show it at once, at screen size.
        let on_screen: Vec<Point> = points
            .iter()
            .map(|(x, y)| (x * e.zoom, y * e.zoom))
            .collect();
        let (first, last) = (on_screen[0], on_screen[on_screen.len() - 1]);
        let dot = free && points.len() == 1;
        if tool == Tool::Rectangle || dot {
            let grow = if dot { size / 2.0 } else { 0.0 };
            g.set_rect_x(first.0.min(last.0) - grow);
            g.set_rect_y(first.1.min(last.1) - grow);
            g.set_rect_width((first.0 - last.0).abs() + 2.0 * grow);
            g.set_rect_height((first.1 - last.1).abs() + 2.0 * grow);
        } else {
            g.set_stroke_path(annot::curve(&on_screen).into());
        }
        g.set_rect_visible(tool == Tool::Rectangle || dot);
        g.set_stroke_visible(tool != Tool::Rectangle && !dot);

        if kind == 2 {
            let points = std::mem::take(points);
            let (shape, name) = match tool {
                _ if free && points.len() == 1 => {
                    (Shape::Line(points), "ShapePoint")
                }
                _ if points.len() < 2 => return self.hide_stroke(),
                Tool::Rectangle => (
                    Shape::Rect {
                        from: points[0],
                        to: points[1],
                    },
                    "ShapeRect",
                ),
                _ => (Shape::Line(points), "ShapeLine"),
            };
            self.add(&shape, name);
        }
    }

    fn add(&mut self, shape: &Shape, name: &'static str) {
        let (rgb, opacity, size) = self.brush();
        let e = &self.editor;
        let brush = Brush {
            rgb,
            opacity: opacity / 100.0,
            size: round(size / e.zoom),
        };
        let Some(source) = &e.source else { return };
        match annot::add_shape(
            source.annotation.as_ref(),
            e.canvas,
            shape,
            &brush,
        ) {
            Ok(a) => {
                self.usage.shape(name);
                self.annotate_page(Some(a));
            }
            Err(e) => {
                self.hide_stroke();
                self.message(&e);
            }
        }
    }

    fn pick_mark(&mut self, kind: i32, at: Point) {
        match kind {
            0 => {
                let Some(marks) = self.marks() else {
                    return self.deselect();
                };
                let handle = self.editor.drawing.selected.filter(|i| {
                    let (x, y, w, h) = marks.area(*i);
                    distance(at, (x + w, y + h)) <= self.reach() * 1.5
                });
                let Some(mark) = handle.or_else(|| marks.at(at, self.reach()))
                else {
                    return self.deselect();
                };
                if handle.is_none() {
                    self.select_mark(&marks, mark);
                }
                self.editor.drawing.drag = Some(Drag {
                    marks,
                    mark,
                    from: at,
                    stretch: handle.is_some(),
                    moved: None,
                });
            }
            1 => self.drag_mark(at),
            _ => {
                let Some(Drag {
                    marks,
                    mark,
                    moved: Some(change),
                    ..
                }) = self.editor.drawing.drag.take()
                else {
                    return;
                };
                if kind == 2 {
                    self.replace_mark(&marks, mark, &change);
                } else {
                    self.show_selection(marks.area(mark));
                    self.show_draft(None);
                }
            }
        }
    }

    fn drag_mark(&mut self, at: Point) {
        let (zoom, scale) =
            (self.editor.zoom, self.ui().window().scale_factor());
        let Some(d) = &mut self.editor.drawing.drag else {
            return;
        };
        let (dx, dy) = (at.0 - d.from.0, at.1 - d.from.1);
        if d.moved.is_none() && dx.hypot(dy) * zoom < DRAG {
            return;
        }
        let first = d.moved.is_none();
        let (x, y, w, h) = d.marks.area(d.mark);
        let area = if d.stretch {
            let (sx, sy) = if d.marks.look(d.mark).kind == Kind::Rect {
                ((w + dx) / w, (h + dy) / h)
            } else {
                let both = ((w + dx) * w + (h + dy) * h) / (w * w + h * h);
                (both, both)
            };
            // Keep it large enough to be picked again.
            let least = |size: f32| (4.0 / zoom / size).min(1.0);
            let (sx, sy) = (sx.max(least(w)), sy.max(least(h)));
            d.moved = Some(Change::Stretch(sx, sy));
            (x, y, w * sx, h * sy)
        } else {
            d.moved = Some(Change::Move(dx, dy));
            (x + dx, y + dy, w, h)
        };
        if first {
            // Lift the mark off the rest of the drawing.
            let picture = d
                .marks
                .picture(d.mark, (zoom * scale).min(8192.0 / w.max(h)));
            let rest = d.marks.without(d.mark);
            if let Some(b) = picture {
                let pixels = SharedPixelBuffer::clone_from_slice(
                    &b.rgba, b.width, b.height,
                );
                let ui = self.ui();
                let g = ui.global::<App>();
                g.set_mark_image(Image::from_rgba8_premultiplied(pixels));
                g.set_mark_lifted(true);
            }
            self.show_draft(Some(Draft(rest)));
        }
        self.show_selection(area);
    }

    fn erase(&mut self, kind: i32, at: Point) {
        if kind == 0 {
            self.editor.drawing.stroke = vec![at];
        }
        let Some(&last) = self.editor.drawing.stroke.last() else {
            return;
        };
        if kind == 3 {
            self.editor.drawing.stroke.clear();
            return self.show_draft(None);
        }
        // A fast hand skips over marks, so look at the way in between too.
        let steps =
            (distance(last, at) / self.reach()).ceil().max(1.0) as usize;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let p =
                (last.0 + (at.0 - last.0) * t, last.1 + (at.1 - last.1) * t);
            let Some(marks) = self.marks() else { break };
            if let Some(i) = marks.at(p, self.reach()) {
                self.show_draft(Some(Draft(marks.without(i))));
            }
        }
        self.editor.drawing.stroke = vec![at];
        if kind == 2 {
            self.editor.drawing.stroke.clear();
            if let Some(Draft(new)) = self.editor.drawing.draft.take() {
                self.annotate_page(new);
            }
        }
    }

    // ---- Text

    /// Start a new text, or change the one that was clicked.
    fn type_at(&mut self, at: Point) {
        let reach = self.reach();
        let old = self.marks().and_then(|m| {
            let i = m.at(at, reach)?;
            Some((m.text(i)?, m, i))
        });
        let ui = self.ui();
        let g = ui.global::<App>();
        let (text, at, old) = match old {
            Some((text, marks, i)) => {
                let Look {
                    rgb, opacity, size, ..
                } = marks.look(i);
                self.show_brush(ToolBrush {
                    rgb,
                    opacity: (opacity * 100.0).round(),
                    size: size * self.editor.zoom,
                });
                let (x, y, _, h) = marks.area(i);
                self.show_draft(Some(Draft(marks.without(i))));
                let at = (x, y + h / 2.0 - size * 0.6);
                (text.typed(), at, Some((marks, i)))
            }
            // The middle of the letters goes where the mouse is.
            None => (
                String::new(),
                (at.0, at.1 - self.brush().2 * 0.6 / self.editor.zoom),
                None,
            ),
        };
        self.editor.drawing.typing = Some(Typing {
            at,
            old,
            look: self.brush(),
        });
        g.set_typed(text.into());
        g.set_mark_x(at.0);
        g.set_mark_y(at.1);
        g.set_typing(true);
        self.preview_text();
    }

    /// Show how a text with raised or lowered parts will look.
    pub fn preview_text(&self) {
        let ui = self.ui();
        let g = ui.global::<App>();
        let picture = self
            .editor
            .drawing
            .typing
            .as_ref()
            .and_then(|_| self.picture_of(Parts::parse(&g.get_typed())));
        g.set_preview_visible(picture.is_some());
        if let Some((image, w, h)) = picture {
            g.set_preview(image);
            g.set_preview_width(w);
            g.set_preview_height(h);
        }
    }

    /// The text as it will be on the page, and its size on screen.
    fn picture_of(&self, text: Parts) -> Option<(Image, f32, f32)> {
        if text.is_plain() || text.is_blank() {
            return None;
        }
        let (rgb, opacity, size) = self.brush();
        let brush = Brush {
            rgb,
            opacity: opacity / 100.0,
            size,
        };
        let shape = Shape::Text {
            at: (0.0, 0.0),
            text,
        };
        let canvas = (100.0, 100.0);
        let a = annot::add_shape(None, canvas, &shape, &brush).ok()?;
        let marks = Marks::new(&a).ok().filter(|m| !m.is_empty())?;
        let (_, _, w, h) = marks.area(0);
        let scale = self.ui().window().scale_factor();
        let b = marks.picture(0, scale.min(8192.0 / w.max(h)))?;
        let pixels =
            SharedPixelBuffer::clone_from_slice(&b.rgba, b.width, b.height);
        Some((Image::from_rgba8_premultiplied(pixels), w, h))
    }

    /// One of the buttons for signs. Returns what's selected after it.
    pub fn type_sign(&self, sign: &str, selected: &TextRange) -> TextRange {
        let ui = self.ui();
        let g = ui.global::<App>();
        let typed = g.get_typed();
        let (from, to) = (selected.from as usize, selected.to as usize);
        if typed.get(from..to).is_none() {
            return selected.clone();
        }
        let level = match sign {
            "^" => Some(Level::Raised),
            "_" => Some(Level::Lowered),
            _ => None,
        };
        let (typed, (from, to)) = if let Some(level) = level {
            notation::shift(&typed, (from, to), level)
        } else {
            let at = from + sign.len();
            (
                format!("{}{sign}{}", &typed[..from], &typed[to..]),
                (at, at),
            )
        };
        g.set_typed(typed.into());
        self.preview_text();
        TextRange {
            from: from as i32,
            to: to as i32,
        }
    }

    pub fn commit_text(&mut self) {
        self.end_text(true);
    }

    pub fn end_text(&mut self, keep: bool) {
        let Some(Typing { at, old, look }) = self.editor.drawing.typing.take()
        else {
            return;
        };
        let ui = self.ui();
        let g = ui.global::<App>();
        g.set_typing(false);
        g.set_preview_visible(false);
        let text = Parts::parse(&g.get_typed());
        let (rgb, opacity, size) = self.brush();
        match old {
            _ if !keep => self.show_draft(None),
            None if text.is_blank() => {}
            None => self.add(&Shape::Text { at, text }, "ShapeText"),
            Some((marks, i)) if text.is_blank() => {
                self.annotate_page(marks.without(i));
            }
            Some((marks, i)) => {
                let mut changes = vec![];
                if marks.text(i).is_none_or(|t| t != text) {
                    changes.push(Change::Text(text));
                }
                if look.0 != rgb {
                    changes.push(Change::Color(rgb));
                }
                if look.1 != opacity {
                    changes.push(Change::Opacity(opacity / 100.0));
                }
                if look.2 != size {
                    changes.push(Change::Size(size / self.editor.zoom));
                }
                if changes.is_empty() {
                    return self.show_draft(None);
                }
                // One step to undo, however much was changed.
                let mut new = marks.changed(i, &changes[0]);
                for c in &changes[1..] {
                    new = new.and_then(|a| Marks::new(&a)?.changed(i, c));
                }
                match new {
                    Ok(a) => self.annotate_page(Some(a)),
                    Err(e) => {
                        self.show_draft(None);
                        self.message(&e);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_can_be_straightened() {
        assert_eq!(straighten((10.0, 10.0), (110.0, 14.0)), (110.0, 10.0));
        assert_eq!(straighten((10.0, 10.0), (12.0, -90.0)), (10.0, -90.0));
        assert_eq!(straighten((0.0, 0.0), (90.0, 110.0)), (100.0, 100.0));
    }
}

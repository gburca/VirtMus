//! The single marks an annotation is made of: finding, moving, changing and
//! removing them.
//!
//! A mark is any element that draws something, whether it was made here or in
//! an SVG editor. Everything is done on the text of the SVG, so all the rest
//! of it stays as it was.

use crate::annot::{Annotation, BACKGROUND_ID, DRAWN};
use crate::notation::{escape, Parts, SMALL};
use crate::render::{parse_svg, Bitmap};
use crate::Result;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Group, Node as Drawn, Paint, Tree};
use roxmltree::{Document, Node, NodeId, ParsingOptions};
use std::sync::Arc;

/// Where in the SVG things are, in canvas units: x, y, width, height.
pub type Area = (f32, f32, f32, f32);

struct Mark {
    /// In the document of `Marks::svg`.
    node: NodeId,
    /// The drawing with nothing but this mark.
    tree: Tree,
    area: Area,
}

/// The marks of one annotation, from bottom to top.
pub struct Marks {
    old: Annotation,
    marks: Vec<Mark>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Lines, freehand and dots: the size is the thickness.
    Stroke,
    /// The size rounds the corners.
    Rect,
    /// The size is that of the letters.
    Text,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub kind: Kind,
    pub rgb: [u8; 3],
    /// 0 to 1.
    pub opacity: f32,
    pub size: f32,
}

#[derive(Clone, Debug)]
pub enum Change {
    Move(f32, f32),
    /// Stretch, keeping the top left corner in place.
    Stretch(f32, f32),
    Color([u8; 3]),
    Opacity(f32),
    Size(f32),
    Text(Parts),
}

fn parse(svg: &str) -> Result<Document<'_>> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    Document::parse_with_options(svg, options)
        .map_err(|e| format!("The annotation can't be read: {e}"))
}

fn is_mark(n: &Node) -> bool {
    const NOT_SHOWN: [&str; 8] = [
        "defs", "clipPath", "mask", "pattern", "marker", "symbol", "text",
        "metadata",
    ];
    DRAWN.contains(&n.tag_name().name())
        && n.attribute("id") != Some(BACKGROUND_ID)
        && !n
            .ancestors()
            .skip(1)
            .any(|a| NOT_SHOWN.contains(&a.tag_name().name()))
}

/// The document with only one mark, but all the groups it's in and the
/// definitions it may need.
fn alone(svg: &str, mark: Node) -> String {
    let root = mark.document().root_element();
    let mut groups: Vec<Node> =
        mark.ancestors().skip(1).filter(Node::is_element).collect();
    groups.reverse();
    let mut out = svg[..root.range().start].to_string();
    let mut end = String::new();
    for g in groups {
        let start = g.range().start;
        let inside = g.first_child().map_or(start, |c| c.range().start);
        out += &svg[start..inside];
        end.insert_str(0, &format!("</{}>", tag(svg, g)));
        if g == root {
            for d in root
                .descendants()
                .filter(|n| matches!(n.tag_name().name(), "defs" | "style"))
            {
                if !d
                    .ancestors()
                    .skip(1)
                    .any(|a| a.tag_name().name() == "defs")
                {
                    out += &svg[d.range()];
                }
            }
        }
    }
    out + &svg[mark.range()] + &end
}

/// The name of an element as written, with its prefix.
fn tag<'a>(svg: &'a str, n: Node) -> &'a str {
    let text = &svg[n.range().start + 1..];
    &text[..text
        .find(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))
        .unwrap_or(text.len())]
}

/// The first thing drawn, and the opacity of the groups around it.
fn leaf(group: &Group, opacity: f32) -> Option<(&Drawn, f32)> {
    let opacity = opacity * group.opacity().get();
    group.children().iter().find_map(|n| match n {
        Drawn::Group(g) => leaf(g, opacity),
        n => Some((n, opacity)),
    })
}

fn set_attribute(svg: &str, n: Node, name: &str, value: &str) -> String {
    let value = escape(value);
    if let Some(a) = n.attribute_node(name) {
        let r = a.range_value();
        format!("{}{value}{}", &svg[..r.start], &svg[r.end..])
    } else {
        let at = n.range().start + 1 + tag(svg, n).len();
        format!("{} {name}=\"{value}\"{}", &svg[..at], &svg[at..])
    }
}

/// Styles win over attributes, so this works however the colours were written.
fn set_style(old: &str, new: &[(&str, String)]) -> String {
    let mut all: Vec<(String, String)> = old
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect();
    for (name, value) in new {
        all.retain(|(n, _)| n != name);
        all.push((name.to_string(), value.clone()));
    }
    all.iter()
        .map(|(n, v)| format!("{n}:{v};"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn as_matrix(t: Transform) -> String {
    let v = [t.sx, t.ky, t.kx, t.sy, t.tx, t.ty]
        .map(|v| ((v * 1e5).round() / 1e5).to_string());
    format!("matrix({})", v.join(" "))
}

/// Reads what `as_matrix` wrote, so that moving something often doesn't pile
/// up transforms.
fn from_matrix(text: &str) -> Option<Transform> {
    let inner = text.trim().strip_prefix("matrix(")?.strip_suffix(')')?;
    let v: Vec<f32> = inner
        .split([' ', ','])
        .filter(|n| !n.is_empty())
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    (v.len() == 6)
        .then(|| Transform::from_row(v[0], v[1], v[2], v[3], v[4], v[5]))
}

impl Marks {
    pub fn new(annotation: &Annotation) -> Result<Self> {
        let svg = &*annotation.svg;
        let doc = parse(svg)?;
        let marks = doc.descendants().filter(is_mark).filter_map(|n| {
            let tree = parse_svg(&alone(svg, n)).ok()?;
            let b = tree.root().abs_layer_bounding_box()?;
            Some(Mark {
                node: n.id(),
                area: (b.x(), b.y(), b.width(), b.height()),
                tree,
            })
        });
        Ok(Self {
            marks: marks.collect(),
            old: annotation.clone(),
        })
    }

    pub fn len(&self) -> usize {
        self.marks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    pub fn area(&self, i: usize) -> Area {
        self.marks[i].area
    }

    /// The topmost mark within `reach` of a point.
    pub fn at(&self, (x, y): (f32, f32), reach: f32) -> Option<usize> {
        const R: f32 = 8.0;
        let near = |m: &Mark| {
            let (left, top, w, h) = m.area;
            if x < left - reach
                || y < top - reach
                || x > left + w + reach
                || y > top + h + reach
            {
                return false;
            }
            if matches!(
                leaf(m.tree.root(), 1.0),
                Some((Drawn::Text(_) | Drawn::Image(_), _))
            ) {
                return true;
            }
            // Look at what is really drawn there.
            let mut around =
                Pixmap::new(2 * R as u32, 2 * R as u32).expect("not empty");
            let scale = R / reach.max(0.01);
            let t = Transform::from_row(
                scale,
                0.0,
                0.0,
                scale,
                R - x * scale,
                R - y * scale,
            );
            resvg::render(&m.tree, t, &mut around.as_mut());
            around.pixels().iter().enumerate().any(|(i, p)| {
                let (px, py) = (
                    (i % (2 * R as usize)) as f32 + 0.5 - R,
                    (i / (2 * R as usize)) as f32 + 0.5 - R,
                );
                p.alpha() > 0 && px * px + py * py <= R * R
            })
        };
        self.marks.iter().rposition(near)
    }

    pub fn look(&self, i: usize) -> Look {
        let unknown = Look {
            kind: Kind::Other,
            rgb: [0; 3],
            opacity: 1.0,
            size: 1.0,
        };
        let Some((node, group)) = leaf(self.marks[i].tree.root(), 1.0) else {
            return unknown;
        };
        let rgb = |p: &Paint| {
            if let Paint::Color(c) = p {
                [c.red, c.green, c.blue]
            } else {
                [0; 3]
            }
        };
        let scale = size_of(node.abs_transform());
        match node {
            Drawn::Path(p) => match (p.stroke(), p.fill()) {
                (Some(s), _) => Look {
                    kind: Kind::Stroke,
                    rgb: rgb(s.paint()),
                    opacity: group * s.opacity().get(),
                    size: s.width().get() * scale,
                },
                (None, Some(f)) => {
                    let doc = parse(&self.old.svg).expect("was read before");
                    let n = doc
                        .get_node(self.marks[i].node)
                        .expect("is from this document");
                    let number = |name| {
                        n.attribute(name)
                            .and_then(|v| v.parse::<f32>().ok())
                            .unwrap_or(0.0)
                    };
                    let (kind, size) = match n.tag_name().name() {
                        "rect" => (Kind::Rect, number("rx") * 2.0 * scale),
                        "circle" => (Kind::Stroke, number("r") * 2.0 * scale),
                        _ => (Kind::Other, 1.0),
                    };
                    Look {
                        kind,
                        rgb: rgb(f.paint()),
                        opacity: group * f.opacity().get(),
                        size,
                    }
                }
                _ => unknown,
            },
            Drawn::Text(t) => {
                let Some(span) =
                    t.chunks().first().and_then(|c| c.spans().first())
                else {
                    return unknown;
                };
                let (color, opacity) =
                    span.fill().map_or(([0; 3], 1.0), |f| {
                        (rgb(f.paint()), f.opacity().get())
                    });
                // The size is that of the letters on the line, even if there
                // are none.
                let small = if self.text(i).is_some_and(|t| t.starts_small()) {
                    SMALL
                } else {
                    1.0
                };
                Look {
                    kind: Kind::Text,
                    rgb: color,
                    opacity: group * opacity,
                    size: span.font_size().get() / small * scale,
                }
            }
            _ => unknown,
        }
    }

    /// What a text says, if it's simple enough to be typed again.
    pub fn text(&self, i: usize) -> Option<Parts> {
        let doc = parse(&self.old.svg).ok()?;
        let n = doc.get_node(self.marks[i].node)?;
        Parts::read(n).filter(|_| n.tag_name().name() == "text")
    }

    /// A picture of one mark (premultiplied), for showing it while it's moved.
    pub fn picture(&self, i: usize, scale: f32) -> Option<Bitmap> {
        let (x, y, w, h) = self.marks[i].area;
        let (width, height) = (
            (w * scale).ceil().max(1.0) as u32,
            (h * scale).ceil().max(1.0) as u32,
        );
        let mut map = Pixmap::new(width, height)?;
        // Fill the bitmap exactly, because it will be shown at exactly this
        // area.
        let (sx, sy) = (width as f32 / w, height as f32 / h);
        let t = Transform::from_row(sx, 0.0, 0.0, sy, -x * sx, -y * sy);
        resvg::render(&self.marks[i].tree, t, &mut map.as_mut());
        Some(Bitmap {
            width,
            height,
            rgba: map.take(),
        })
    }

    /// The annotation without this mark. `None` if that leaves nothing.
    pub fn without(&self, i: usize) -> Option<Annotation> {
        if self.marks.len() == 1 {
            return None;
        }
        let doc = parse(&self.old.svg).ok()?;
        let r = doc.get_node(self.marks[i].node)?.range();
        Some(self.with(format!(
            "{}{}",
            &self.old.svg[..r.start],
            &self.old.svg[r.end..]
        )))
    }

    /// The annotation with this mark changed. The marks keep their numbers.
    pub fn changed(&self, i: usize, change: &Change) -> Result<Annotation> {
        let svg = &*self.old.svg;
        let mark = &self.marks[i];
        let doc = parse(svg)?;
        let n = doc.get_node(mark.node).ok_or("The mark is gone")?;
        let leaf = leaf(mark.tree.root(), 1.0).map(|l| l.0);
        let total = leaf
            .map_or(Transform::identity(), resvg::usvg::Node::abs_transform);
        let look = self.look(i);
        let style = n.attribute("style").unwrap_or_default();
        let new = match change {
            Change::Move(..) | Change::Stretch(..) => {
                let on_page = match *change {
                    Change::Stretch(sx, sy) => {
                        let (x, y, ..) = mark.area;
                        Transform::from_row(
                            sx,
                            0.0,
                            0.0,
                            sy,
                            x - x * sx,
                            y - y * sy,
                        )
                    }
                    Change::Move(x, y) => Transform::from_translate(x, y),
                    _ => unreachable!(),
                };
                // The same thing, but as seen from inside all the transforms
                // that apply already.
                let back = total.invert().ok_or("This mark can't be moved")?;
                let inside = back.pre_concat(on_page).pre_concat(total);
                let old = n.attribute("transform").unwrap_or_default().trim();
                let value = match from_matrix(old) {
                    Some(old) => as_matrix(old.pre_concat(inside)),
                    None => format!("{old} {}", as_matrix(inside))
                        .trim()
                        .to_string(),
                };
                set_attribute(svg, n, "transform", &value)
            }
            Change::Color([r, g, b]) => {
                let color = format!("rgb({r},{g},{b})");
                let (filled, stroked) = match leaf {
                    Some(Drawn::Path(p)) => {
                        (p.fill().is_some(), p.stroke().is_some())
                    }
                    _ => (false, false),
                };
                let mut new = vec![];
                if stroked {
                    new.push(("stroke", color.clone()));
                }
                if filled || !stroked {
                    new.push(("fill", color));
                }
                set_attribute(svg, n, "style", &set_style(style, &new))
            }
            Change::Opacity(o) => {
                let new = ["fill-opacity", "stroke-opacity"]
                    .map(|name| (name, "1".to_string()));
                let set = |name: &str| {
                    style.contains(name) || n.attribute(name).is_some()
                };
                let mut new: Vec<_> =
                    new.into_iter().filter(|(name, _)| set(name)).collect();
                new.push(("opacity", o.to_string()));
                set_attribute(svg, n, "style", &set_style(style, &new))
            }
            Change::Size(size) => {
                let inner = size / size_of(total);
                let outlined = !matches!(
                    leaf,
                    Some(Drawn::Path(p)) if p.stroke().is_none()
                );
                match (look.kind, n.tag_name().name()) {
                    (Kind::Text, _) => set_attribute(
                        svg,
                        n,
                        "style",
                        &set_style(
                            style,
                            &[("font-size", format!("{inner}px"))],
                        ),
                    ),
                    (Kind::Rect, _) => {
                        let svg = set_attribute(
                            svg,
                            n,
                            "rx",
                            &(inner / 2.0).to_string(),
                        );
                        let doc = parse(&svg)?;
                        let n = doc
                            .get_node(mark.node)
                            .ok_or("The mark is gone")?;
                        set_attribute(
                            &svg,
                            n,
                            "ry",
                            &(inner / 2.0).to_string(),
                        )
                    }
                    (Kind::Stroke, "circle") if !outlined => {
                        set_attribute(svg, n, "r", &(inner / 2.0).to_string())
                    }
                    (Kind::Stroke, _) => set_attribute(
                        svg,
                        n,
                        "style",
                        &set_style(
                            style,
                            &[("stroke-width", inner.to_string())],
                        ),
                    ),
                    (Kind::Other, _) => svg.to_string(),
                }
            }
            Change::Text(text) => {
                let r = n.first_child().ok_or("The text is empty")?.range();
                let end =
                    n.last_child().ok_or("The text is empty")?.range().end;
                let tag = tag(svg, n);
                let prefix = &tag[..tag.len() - "text".len()];
                format!(
                    "{}{}{}",
                    &svg[..r.start],
                    text.svg(prefix),
                    &svg[end..]
                )
            }
        };
        Ok(self.with(new))
    }

    fn with(&self, svg: String) -> Annotation {
        Annotation {
            svg: Arc::from(svg),
            saved_size: self.old.saved_size,
        }
    }
}

/// How much larger a transform makes things.
fn size_of(t: Transform) -> f32 {
    (t.sx * t.sy - t.kx * t.ky).abs().sqrt().max(1e-6)
}

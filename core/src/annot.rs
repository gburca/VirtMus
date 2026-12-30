//! SVG annotations and the coordinates they are drawn in.
//!
//! On images these are the image's pixels. A PDF page has a canvas that
//! depends only on the shape of the page. Its size is always written to the
//! `<svg>` element.
//!
//! Older files can have two sizes for a PDF page, from the Java version. Its
//! canvas depended on the PDF and, for vector PDFs, on the largest screen
//! attached at the time. It wrote the size to the `<svg>` element when the
//! first shape was drawn, and to `<annotationSVG>` at every save. The second
//! one follows the computer that saved last, so the first one describes the
//! coordinates.

use crate::Result;
use roxmltree::{Document, Node};
use std::fmt::Write as _;
use std::sync::Arc;

/// The `id` of the page image in files handed to an external editor.
pub(crate) const BACKGROUND_ID: &str = "VirtMusBackground";
/// Elements that show something.
pub(crate) const DRAWN: [&str; 10] = [
    "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
    "text", "image", "use",
];
/// Length of the short side of a new canvas on a PDF page.
const PDF_CANVAS: f32 = 1920.0;

/// How far the line that letters stand on is below their top, for a size of 1.
const ASCENT: f32 = 0.95;

pub type Size = (f32, f32);

#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub svg: Arc<str>,
    /// The size stored on `<annotationSVG>`.
    pub saved_size: Option<Size>,
}

/// Something drawn with one of the tools. Coordinates and sizes are in canvas
/// units.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Filled, with corners rounded by the brush size.
    Rect { from: (f32, f32), to: (f32, f32) },
    /// One point makes a dot, two a line, more a freehand curve.
    Line(Vec<(f32, f32)>),
    /// Letters as high as the brush size, below and to the right of a point.
    Text { at: (f32, f32), text: String },
}

/// The path through some points, rounded off where they change direction.
pub fn curve(points: &[(f32, f32)]) -> String {
    let mut d = String::new();
    let Some(((x, y), last)) = points.first().zip(points.last()) else {
        return d;
    };
    let _ = write!(d, "M{x} {y}");
    let round = |v: f32| (v * 100.0).round() / 100.0;
    for p in points.windows(2).skip(1) {
        let middle = (
            round(f32::midpoint(p[0].0, p[1].0)),
            round(f32::midpoint(p[0].1, p[1].1)),
        );
        let _ = write!(d, " Q{} {} {} {}", p[0].0, p[0].1, middle.0, middle.1);
    }
    let _ = write!(d, " L{} {}", last.0, last.1);
    d
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub rgb: [u8; 3],
    /// 0 to 1.
    pub opacity: f32,
    pub size: f32,
}

/// The coordinate space of a page's annotations. `native` is the size of the
/// unrotated page.
pub fn canvas(
    annotation: Option<&Annotation>,
    native: Size,
    is_pdf: bool,
) -> Size {
    if !is_pdf {
        return native;
    }
    let from_svg = annotation.and_then(|a| svg_size(&a.svg).or(a.saved_size));
    from_svg.unwrap_or_else(|| {
        let scale = PDF_CANVAS / native.0.min(native.1);
        ((native.0 * scale).round(), (native.1 * scale).round())
    })
}

/// The size of the SVG's own coordinate system, if it gives one.
fn svg_size(svg: &str) -> Option<Size> {
    let doc = Document::parse(svg).ok()?;
    let root = doc.root_element();
    if let Some(vb) = root.attribute("viewBox") {
        let v: Vec<f32> = vb
            .split([' ', ','])
            .filter_map(|n| n.parse().ok())
            .collect();
        // Drawings are placed by the outer size, so a viewBox only matters
        // without one.
        if root.attribute("width").is_none()
            && v.len() == 4
            && v[2] > 1.0
            && v[3] > 1.0
        {
            return Some((v[2], v[3]));
        }
    }
    Some((
        length(root.attribute("width")?)?,
        length(root.attribute("height")?)?,
    ))
}

/// An SVG length in pixels.
fn length(s: &str) -> Option<f32> {
    let s = s.trim();
    let split = s
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(s.len());
    let per_unit = match &s[split..] {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "mm" => 96.0 / 25.4,
        "cm" => 96.0 / 2.54,
        "in" => 96.0,
        _ => return None,
    };
    s[..split]
        .trim()
        .parse::<f32>()
        .ok()
        .map(|v| v * per_unit)
        .filter(|v| *v > 1.0)
}

fn shape_svg(shape: &Shape, brush: &Brush, prefix: &str) -> String {
    let [r, g, b] = brush.rgb;
    let (color, opacity, size) =
        (format!("rgb({r},{g},{b})"), brush.opacity, brush.size);
    match shape {
        Shape::Rect { from, to } => {
            let (x, y) = (from.0.min(to.0), from.1.min(to.1));
            let (w, h) = ((from.0 - to.0).abs(), (from.1 - to.1).abs());
            let radius = size / 2.0;
            format!(
                "<{prefix}rect x=\"{x}\" y=\"{y}\" width=\"{w}\" \
                 height=\"{h}\" rx=\"{radius}\" ry=\"{radius}\" \
                 style=\"fill:{color}; stroke:none; opacity:{opacity};\"/>"
            )
        }
        Shape::Line(points) if points.len() == 1 => {
            let ((x, y), radius) = (points[0], size / 2.0);
            format!(
                "<{prefix}circle cx=\"{x}\" cy=\"{y}\" r=\"{radius}\" \
                 style=\"fill:{color}; stroke:none; opacity:{opacity};\"/>"
            )
        }
        Shape::Line(points) => {
            let d = curve(points);
            format!(
                "<{prefix}path d=\"{d}\" style=\"fill:none; stroke:{color}; \
                 stroke-width:{size}; stroke-linecap:round; \
                 stroke-linejoin:round; opacity:{opacity};\"/>"
            )
        }
        Shape::Text { at: (x, y), text } => {
            let text = text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            format!(
                "<{prefix}text x=\"{x}\" y=\"{}\" \
                 style=\"font-family:sans-serif; font-size:{size}px; \
                 fill:{color}; stroke:none; \
                 opacity:{opacity};\">{text}</{prefix}text>",
                y + size * ASCENT
            )
        }
    }
}

/// Add a shape on top of whatever is there already.
pub fn add_shape(
    old: Option<&Annotation>,
    canvas: Size,
    shape: &Shape,
    brush: &Brush,
) -> Result<Annotation> {
    let (w, h) = canvas;
    let empty;
    let svg: &str = if let Some(a) = old {
        &a.svg
    } else {
        empty = empty_svg(canvas);
        &empty
    };
    let doc = Document::parse(svg)
        .map_err(|e| format!("The existing annotation can't be read: {e}"))?;
    let root = doc.root_element();
    let prefix = tag_prefix(svg, root);
    let svg =
        insert_into_root(svg, root, &shape_svg(shape, brush, &prefix), false);
    Ok(Annotation {
        svg: with_size(&svg, canvas)?.into(),
        saved_size: Some((w, h)),
    })
}

fn empty_svg((w, h): Size) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         version=\"1.1\" width=\"{w}\" height=\"{h}\">\n</svg>"
    )
}

/// The namespace prefix used for SVG elements, including the colon. Usually
/// empty.
fn tag_prefix(svg: &str, root: Node) -> String {
    let tag: String = svg[root.range().start + 1..]
        .chars()
        .take_while(|c| !c.is_whitespace() && !matches!(c, '>' | '/'))
        .collect();
    tag.split_once(':')
        .map_or(String::new(), |(p, _)| format!("{p}:"))
}

fn insert_into_root(
    svg: &str,
    root: Node,
    what: &str,
    at_start: bool,
) -> String {
    let range = root.range();
    let text = &svg[range.clone()];
    if text.ends_with("/>") {
        // <svg .../>: open it up.
        let name = format!("{}svg", tag_prefix(svg, root));
        return format!(
            "{}>\n{what}\n</{name}>{}",
            &svg[..range.end - 2],
            &svg[range.end..]
        );
    }
    let at = match root.first_child() {
        Some(first) if at_start => first.range().start,
        _ => {
            range.start
                + text
                    .rfind("</")
                    .expect("an element that isn't empty has an end tag")
        }
    };
    format!("{}{what}\n{}", &svg[..at], &svg[at..])
}

/// Make sure the SVG says how large it is.
fn with_size(svg: &str, (w, h): Size) -> Result<String> {
    let doc = Document::parse(svg).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let mut add = String::new();
    for (name, value) in [("width", w), ("height", h)] {
        if root.attribute(name).is_none() {
            let _ = write!(add, " {name}=\"{value}\"");
        }
    }
    let at =
        root.range().start + 1 + tag_prefix(svg, root).len() + "svg".len();
    Ok(format!("{}{add}{}", &svg[..at], &svg[at..]))
}

/// The annotation with `canvas` as its size everywhere, or `None` if it's like
/// that already.
pub fn with_true_size(
    old: &Annotation,
    canvas: Size,
) -> Result<Option<Annotation>> {
    let near = |(w, h): Size| {
        (w - canvas.0).abs() < 1.0 && (h - canvas.1).abs() < 1.0
    };
    let doc = Document::parse(&old.svg).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let written = |name| root.attribute(name).and_then(length);
    let says_so = written("width").zip(written("height")).is_some_and(near);
    if says_so && old.saved_size.is_some_and(near) {
        return Ok(None);
    }
    let mut svg = old.svg.to_string();
    if !says_so {
        let mut wrong: Vec<_> = ["width", "height"]
            .iter()
            .filter_map(|n| Some(root.attribute_node(*n)?.range()))
            .collect();
        wrong.sort_by_key(|r| std::cmp::Reverse(r.start));
        for r in wrong {
            svg.replace_range(r, "");
        }
        svg = with_size(&svg, canvas)?;
    }
    Ok(Some(Annotation {
        svg: svg.into(),
        saved_size: Some(canvas),
    }))
}

/// An SVG for an external editor: the annotations over a picture of the page.
pub fn with_background(
    old: Option<&Annotation>,
    canvas: Size,
    image: &str,
) -> Result<String> {
    let svg = old.map_or_else(|| empty_svg(canvas), |a| a.svg.to_string());
    let svg = with_size(&svg, canvas)?;
    let doc = Document::parse(&svg).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let href = image
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;");
    let element = format!(
        "<{}image xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         id=\"{BACKGROUND_ID}\" x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" \
         preserveAspectRatio=\"none\" xlink:href=\"{href}\"/>",
        tag_prefix(&svg, root),
        canvas.0,
        canvas.1
    );
    Ok(insert_into_root(&svg, root, &element, true))
}

/// Read back what an external editor saved. `None` if nothing is left but the
/// page picture.
pub fn from_editor(svg: &str, canvas: Size) -> Result<Option<Annotation>> {
    let doc = Document::parse(svg)
        .map_err(|e| format!("The edited file isn't valid SVG: {e}"))?;
    if doc.root_element().tag_name().name() != "svg" {
        return Err("The edited file isn't an SVG".into());
    }
    let mut cuts: Vec<_> = doc
        .descendants()
        .filter(|n| {
            n.tag_name().name() == "image"
                && n.attribute("id") == Some(BACKGROUND_ID)
        })
        .map(|n| n.range())
        .collect();
    cuts.sort_by_key(|r| std::cmp::Reverse(r.start));
    let mut out = svg.to_string();
    for r in cuts {
        out.replace_range(r, "");
    }
    let doc = Document::parse(&out).map_err(|e| e.to_string())?;
    if !doc
        .descendants()
        .any(|n| DRAWN.contains(&n.tag_name().name()))
    {
        return Ok(None);
    }
    Ok(Some(Annotation {
        svg: with_size(&out, canvas)?.into(),
        saved_size: Some(canvas),
    }))
}

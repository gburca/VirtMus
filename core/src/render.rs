//! Turns one song page (PDF page or image, plus annotations and rotation) into
//! pixels.

use crate::annot::{self, Annotation};
use crate::engine::{PdfDoc, PdfEngine};
use crate::library::Library;
use crate::model::{Page, Rotation, Song};
use crate::Result;
use fast_image_resize::{images::Image, PixelType, Resizer};
use image::RgbaImage;
use resvg::usvg::{fontdb, FontData, FontKey, FontResolver, FontdbResolver};
use resvg::{tiny_skia, usvg};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// Opaque RGBA pixels.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct PageSource {
    /// `Err` explains why the page can't be shown.
    pub file: Result<PathBuf>,
    pub page_num: usize,
    pub rotation: Rotation,
    pub annotation: Option<Annotation>,
    /// Size before rotation: pixels for images, points for PDFs.
    pub native: (f32, f32),
    pub is_pdf: bool,
}

impl PageSource {
    /// Displayed size, in arbitrary units: only the aspect ratio matters.
    pub fn size(&self) -> (f32, f32) {
        if self.rotation.swaps_axes() {
            (self.native.1, self.native.0)
        } else {
            self.native
        }
    }

    /// The coordinate space annotations are drawn in.
    pub fn canvas(&self) -> (f32, f32) {
        annot::canvas(self.annotation.as_ref(), self.native, self.is_pdf)
    }
}

/// What to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    /// The page with its annotations, rotated for display.
    Finished,
    /// Just the page, not rotated.
    Page,
    /// Just the annotations on a transparent background (premultiplied), not
    /// rotated.
    Annotation,
}

pub struct Renderer {
    engine: Arc<dyn PdfEngine>,
    /// Recently used documents, newest last.
    docs: Mutex<Vec<(PathBuf, Arc<dyn PdfDoc>)>>,
}

const MAX_OPEN_DOCS: usize = 6;
const LETTER: (f32, f32) = (612.0, 792.0);

pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

impl Renderer {
    pub fn new(engine: Arc<dyn PdfEngine>) -> Self {
        Self {
            engine,
            docs: Mutex::default(),
        }
    }

    pub fn engine_name(&self) -> &'static str {
        self.engine.name()
    }

    fn doc(&self, path: &Path) -> Result<Arc<dyn PdfDoc>> {
        let mut docs = self.docs.lock().unwrap();
        if let Some(i) = docs.iter().position(|(p, _)| p == path) {
            let hit = docs.remove(i);
            docs.push(hit.clone());
            return Ok(hit.1);
        }
        // Opened under the lock so that several workers don't load the same
        // large file at once.
        let doc = self.engine.open(path)?;
        if docs.len() >= MAX_OPEN_DOCS {
            docs.remove(0);
        }
        docs.push((path.to_path_buf(), doc.clone()));
        Ok(doc)
    }

    pub fn pdf_page_count(&self, path: &Path) -> Result<usize> {
        guard(|| Ok(self.doc(path)?.page_count()))
    }

    /// Resolve and measure every page of a song. Reads files, so keep it off
    /// the UI thread.
    pub fn prepare(&self, song: &Song, library: &Library) -> Vec<PageSource> {
        song.pages
            .iter()
            .map(|p| self.prepare_page(p, &song.path, library))
            .collect()
    }

    pub fn prepare_page(
        &self,
        page: &Page,
        song: &Path,
        library: &Library,
    ) -> PageSource {
        let measured = library
            .resolve(&page.source, song)
            .ok_or_else(|| format!("File not found:\n{}", page.source.path))
            .and_then(|path| {
                Ok((self.native_size(&path, page.page_num)?, path))
            });
        let (native, file) = match measured {
            Ok((size, path)) => (size, Ok(path)),
            Err(e) => (LETTER, Err(e)),
        };
        PageSource {
            is_pdf: file.as_deref().is_ok_and(is_pdf),
            file,
            page_num: page.page_num,
            rotation: page.rotation,
            annotation: page.annotation.clone(),
            native,
        }
    }

    fn native_size(&self, path: &Path, page: usize) -> Result<(f32, f32)> {
        let (w, h) = guard(|| {
            if is_pdf(path) {
                self.doc(path)?.page_size(page)
            } else {
                // EXIF orientation is ignored: annotations are drawn
                // in the coordinates of the unrotated image.
                image_size(path)
            }
        })?;
        if w >= 1.0 && h >= 1.0 {
            Ok((w, h))
        } else {
            Err("The page has no size".into())
        }
    }

    /// Render to `width` x `height` pixels (for `Finished`, measured after
    /// rotation).
    pub fn render(
        &self,
        page: &PageSource,
        layer: Layer,
        width: u32,
        height: u32,
    ) -> Result<Bitmap> {
        let path = page.file.as_ref().map_err(Clone::clone)?;
        let (width, height) = (width.max(1), height.max(1));
        let turned = layer == Layer::Finished && page.rotation.swaps_axes();
        let (w, h) = if turned {
            (height, width)
        } else {
            (width, height)
        };
        guard(|| {
            let mut bitmap = if layer == Layer::Annotation {
                Bitmap {
                    width: w,
                    height: h,
                    rgba: vec![0; w as usize * h as usize * 4],
                }
            } else if is_pdf(path) {
                self.doc(path)?.render(page.page_num, w, h)?
            } else {
                render_image(path, w, h)?
            };
            if let (Some(a), true) = (&page.annotation, layer != Layer::Page) {
                // A bad annotation shouldn't hide the music.
                if let Err(e) =
                    draw_annotation(&mut bitmap, &a.svg, page.canvas())
                {
                    eprintln!("{}: annotation skipped: {e}", path.display());
                }
            }
            Ok(if layer == Layer::Finished {
                rotate(bitmap, page.rotation)
            } else {
                bitmap
            })
        })
    }
}

/// Save as a JPEG file.
pub fn write_jpg(bitmap: Bitmap, path: &Path) -> Result<()> {
    let (w, h) = (bitmap.width, bitmap.height);
    let rgb: Vec<u8> = bitmap
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
        .encode(&rgb, w, h, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    crate::model::write_file(path, &out)
}

/// The size of a picture in pixels, without reading all of it.
pub fn image_size(path: &Path) -> Result<(f32, f32)> {
    let (w, h) = image::image_dimensions(path).map_err(|e| e.to_string())?;
    Ok((w as f32, h as f32))
}

/// PDF and image decoders can panic on malformed files. Report that instead of
/// losing a worker.
fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err("The decoder crashed on this file".into()))
}

fn render_image(path: &Path, w: u32, h: u32) -> Result<Bitmap> {
    let mut src = image::open(path).map_err(|e| e.to_string())?.into_rgba8();
    for p in src.pixels_mut().filter(|p| p[3] != 255) {
        let a = u32::from(p[3]);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * a + 255 * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
    let src = Image::from_vec_u8(
        src.width(),
        src.height(),
        src.into_raw(),
        PixelType::U8x4,
    )
    .map_err(|e| e.to_string())?;
    let mut dst = Image::new(w, h, PixelType::U8x4);
    Resizer::new()
        .resize(&src, &mut dst, None)
        .map_err(|e| e.to_string())?;
    Ok(Bitmap {
        width: w,
        height: h,
        rgba: dst.into_vec(),
    })
}

pub(crate) fn parse_svg(svg: &str) -> Result<usvg::Tree> {
    // Loads the system fonts the first time an annotation contains text.
    static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
        Fonts(FontdbResolver::new(|| {
            let mut fonts = fontdb::Database::new();
            fonts.load_system_fonts();
            use_installed_fonts(&mut fonts);
            fonts
        }))
    });
    let opt = usvg::Options {
        font_family: "sans-serif".into(),
        ..Default::default()
    };
    let resolvers = usvg::Resolvers {
        font: &*FONTS,
        ..Default::default()
    };
    usvg::Tree::from_str(svg, &opt, &resolvers).map_err(|e| e.to_string())
}

/// The installed fonts, and our own for sharps, flats and naturals.
///
/// Many fonts don't have these signs. The renderer then looks for a font that
/// does, and uses it for the letters around them too if it can. Ours has no
/// letters, so they stay as they are.
struct Fonts(FontdbResolver);

impl Fonts {
    const SIGNS: FontKey = FontKey(u64::MAX);
}

impl FontResolver for Fonts {
    fn select_font(&self, font: &usvg::Font) -> Option<FontKey> {
        self.0.select_font(font)
    }

    fn select_fallback(
        &self,
        c: char,
        font: &usvg::Font,
        used: &[FontKey],
    ) -> Option<FontKey> {
        if matches!(c, '♭' | '♮' | '♯') && !used.contains(&Self::SIGNS) {
            return Some(Self::SIGNS);
        }
        self.0.select_fallback(c, font, used)
    }

    fn load(&self, key: FontKey) -> Option<FontData> {
        if key == Self::SIGNS {
            let font: &[u8] = include_bytes!("../fonts/signs.ttf");
            return Some(FontData::new(font, 0));
        }
        self.0.load(key)
    }
}

/// Text without a font isn't drawn at all, and on Linux the standard names can
/// lead to fonts that aren't installed. Let those names stand for a font that
/// is.
fn use_installed_fonts(fonts: &mut fontdb::Database) {
    use fontdb::{Database, Family, Query, Style};
    let has = |fonts: &Database, f: Family| {
        fonts
            .query(&Query {
                families: &[f],
                ..Default::default()
            })
            .is_some()
    };
    let usual = [
        "Arial",
        "Liberation Sans",
        "DejaVu Sans",
        "Noto Sans",
        "Open Sans",
        "Roboto",
        "Ubuntu",
        "Cantarell",
        "FreeSans",
    ];
    let known = usual
        .into_iter()
        .find(|name| has(fonts, Family::Name(name)))
        .map(String::from);
    let any = || {
        let plain = fonts
            .faces()
            .find(|f| f.style == Style::Normal && !f.monospaced);
        plain
            .or_else(|| fonts.faces().next())
            .and_then(|f| Some(f.families.first()?.0.clone()))
    };
    let Some(name) = known.or_else(any) else {
        return;
    };
    if !has(fonts, Family::SansSerif) {
        fonts.set_sans_serif_family(name.clone());
    }
    // Also used for every font that a drawing names and that isn't installed.
    if !has(fonts, Family::Serif) {
        fonts.set_serif_family(name);
    }
}

/// Draw an annotation over the unrotated page. `canvas` is the area the page
/// covers in the SVG.
fn draw_annotation(
    bitmap: &mut Bitmap,
    svg: &str,
    canvas: (f32, f32),
) -> Result<()> {
    let tree = parse_svg(svg)?;
    let size = tiny_skia::IntSize::from_wh(bitmap.width, bitmap.height)
        .ok_or("Empty page")?;
    let mut pixmap =
        tiny_skia::Pixmap::from_vec(std::mem::take(&mut bitmap.rgba), size)
            .ok_or("Bad pixel buffer")?;
    let scale = tiny_skia::Transform::from_scale(
        bitmap.width as f32 / canvas.0,
        bitmap.height as f32 / canvas.1,
    );
    resvg::render(&tree, scale, &mut pixmap.as_mut());
    bitmap.rgba = pixmap.take();
    Ok(())
}

fn rotate(b: Bitmap, rotation: Rotation) -> Bitmap {
    if rotation == Rotation::R0 {
        return b;
    }
    let img = RgbaImage::from_raw(b.width, b.height, b.rgba)
        .expect("buffer matches its size");
    let img = match rotation {
        Rotation::R90 => image::imageops::rotate90(&img),
        Rotation::R180 => image::imageops::rotate180(&img),
        _ => image::imageops::rotate270(&img),
    };
    Bitmap {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fontdb::{Family, Query};

    #[test]
    fn standard_names_lead_to_installed_fonts() {
        let mut fonts = fontdb::Database::new();
        use_installed_fonts(&mut fonts); // no fonts at all
        fonts.load_system_fonts();
        fonts.set_sans_serif_family("Not installed");
        fonts.set_serif_family("Not installed");
        let found = |fonts: &fontdb::Database, f| {
            fonts
                .query(&Query {
                    families: &[f],
                    ..Default::default()
                })
                .is_some()
        };
        assert!(!found(&fonts, Family::SansSerif));
        use_installed_fonts(&mut fonts);
        assert!(
            found(&fonts, Family::SansSerif) && found(&fonts, Family::Serif)
        );
    }

    #[test]
    fn letters_next_to_a_flat_keep_their_font() {
        let draw = |text: &str| {
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" \
                 height=\"60\"><text y=\"40\" font-size=\"40\" \
                 font-family=\"sans-serif\">{text}</text></svg>"
            );
            let tree = parse_svg(&svg).unwrap();
            let mut map = tiny_skia::Pixmap::new(200, 60).unwrap();
            let same = tiny_skia::Transform::identity();
            resvg::render(&tree, same, &mut map.as_mut());
            map
        };
        let (letter, chord) = (draw("m"), draw("m♭"));
        // As wide as the letter alone.
        let used =
            |x| (0..60).any(|y| letter.pixel(x, y).unwrap().alpha() > 0);
        let width = (0..200).rfind(|x| used(*x)).unwrap() + 1;
        for (x, y) in (0..width).flat_map(|x| (0..60).map(move |y| (x, y))) {
            assert_eq!(letter.pixel(x, y), chord.pixel(x, y), "{x} {y}");
        }
        assert_ne!(letter.data(), chord.data());
    }
}

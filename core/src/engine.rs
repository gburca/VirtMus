//! Swappable PDF engines.

use crate::render::Bitmap;
use crate::Result;
use std::path::Path;
use std::sync::Arc;

pub trait PdfEngine: Send + Sync {
    fn name(&self) -> &'static str;
    fn open(&self, path: &Path) -> Result<Arc<dyn PdfDoc>>;
}

pub trait PdfDoc: Send + Sync {
    fn page_count(&self) -> usize;
    /// Size in points, after the PDF's own rotation and crop box.
    fn page_size(&self, page: usize) -> Result<(f32, f32)>;
    fn render(&self, page: usize, width: u32, height: u32) -> Result<Bitmap>;
}

/// Pure-Rust engine. Nothing to install, and it builds for every target Rust
/// does.
pub struct Hayro;

struct HayroDoc(hayro::hayro_syntax::Pdf);

impl PdfEngine for Hayro {
    fn name(&self) -> &'static str {
        "hayro"
    }

    fn open(&self, path: &Path) -> Result<Arc<dyn PdfDoc>> {
        let data = std::fs::read(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let pdf = hayro::hayro_syntax::Pdf::new(data)
            .map_err(|e| format!("{}: {e:?}", path.display()))?;
        Ok(Arc::new(HayroDoc(pdf)))
    }
}

impl PdfDoc for HayroDoc {
    fn page_count(&self) -> usize {
        self.0.pages().len()
    }

    fn page_size(&self, page: usize) -> Result<(f32, f32)> {
        let page =
            self.0.pages().get(page).ok_or("No such page in the PDF")?;
        Ok(page.render_dimensions())
    }

    fn render(&self, page: usize, width: u32, height: u32) -> Result<Bitmap> {
        use hayro::vello_cpu::color::palette::css::WHITE;
        let page =
            self.0.pages().get(page).ok_or("No such page in the PDF")?;
        let (w, h) = page.render_dimensions();
        let pixmap = hayro::render(
            page,
            &hayro::RenderCache::new(),
            &hayro::hayro_interpret::InterpreterSettings::default(),
            &hayro::RenderSettings::default(),
            &hayro::PixmapSettings {
                x_scale: width as f32 / w,
                y_scale: height as f32 / h,
                bg_color: WHITE,
            },
        );
        // The background is opaque, so premultiplied and straight alpha are
        // the same.
        Ok(Bitmap {
            width: pixmap.width().into(),
            height: pixmap.height().into(),
            rgba: pixmap.data_as_u8_slice().to_vec(),
        })
    }
}

#[cfg(feature = "pdfium")]
pub use with_pdfium::Pdfium;

#[cfg(feature = "pdfium")]
mod with_pdfium {
    use super::{Arc, Bitmap, Path, PdfDoc, PdfEngine, Result};
    use pdfium_render::prelude as p;
    use std::path::PathBuf;

    type PdfiumResult<T> = std::result::Result<T, p::PdfiumError>;

    /// Chrome's engine, loaded at run time from a shared library.
    pub struct Pdfium(Arc<p::Pdfium>);

    /// Only the path is kept: PDFium documents borrow the library, and it
    /// opens files lazily, so reopening per render is cheap and avoids
    /// self-referential types.
    struct PdfiumDoc {
        lib: Arc<p::Pdfium>,
        path: PathBuf,
        pages: usize,
    }

    impl Pdfium {
        /// `library`: path to the PDFium shared library, or `None` for the
        /// system's.
        pub fn load(library: Option<&Path>) -> Result<Self> {
            let bindings = match library {
                Some(path) => p::Pdfium::bind_to_library(path),
                None => p::Pdfium::bind_to_system_library(),
            }
            .map_err(|e| format!("Can't load PDFium: {e:?}"))?;
            Ok(Self(Arc::new(p::Pdfium::new(bindings))))
        }
    }

    impl PdfEngine for Pdfium {
        fn name(&self) -> &'static str {
            "pdfium"
        }

        fn open(&self, path: &Path) -> Result<Arc<dyn PdfDoc>> {
            let pages = self
                .0
                .load_pdf_from_file(path, None)
                .map_err(|e| format!("{}: {e:?}", path.display()))?
                .pages()
                .len() as usize;
            Ok(Arc::new(PdfiumDoc {
                lib: self.0.clone(),
                path: path.to_path_buf(),
                pages,
            }))
        }
    }

    impl PdfiumDoc {
        fn with_page<T>(
            &self,
            page: usize,
            f: impl FnOnce(&p::PdfPage) -> PdfiumResult<T>,
        ) -> Result<T> {
            let doc = self
                .lib
                .load_pdf_from_file(&self.path, None)
                .map_err(|e| format!("{e:?}"))?;
            let page =
                doc.pages().get(page as _).map_err(|e| format!("{e:?}"))?;
            f(&page).map_err(|e| format!("{e:?}"))
        }
    }

    impl PdfDoc for PdfiumDoc {
        fn page_count(&self) -> usize {
            self.pages
        }

        fn page_size(&self, page: usize) -> Result<(f32, f32)> {
            self.with_page(page, |p| Ok((p.width().value, p.height().value)))
        }

        fn render(
            &self,
            page: usize,
            width: u32,
            height: u32,
        ) -> Result<Bitmap> {
            let config = p::PdfRenderConfig::new()
                .set_fixed_size(width as _, height as _);
            self.with_page(page, |p| {
                let bitmap = p.render_with_config(&config)?;
                Ok(Bitmap {
                    width: bitmap.width() as u32,
                    height: bitmap.height() as u32,
                    rgba: bitmap.as_rgba_bytes(),
                })
            })
        }
    }
}

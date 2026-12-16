//! PDF files (PNL-07), read and drawn by `hayro`, which is Rust without
//! `unsafe`. Each open file has a thread of its own: a damaged file can at
//! worst end it, and the window only sees a page that cannot be shown.
use super::*;
use bc_engine::{
    FileView,
    pdf::{Area, Letter, MAX_PDF_BYTES, PageImage, PageSize, PageText, PdfDocument, PdfOpen},
};
use futures::{channel::oneshot, future::BoxFuture};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::{
        BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
        InterpreterCache, InterpreterSettings, SoftMask, TransformExt as _,
        font::{Glyph, GlyphRun},
        hayro_cmap::BfString,
        interpret_page,
    },
    hayro_syntax::{DecryptionError, LoadPdfError, Pdf, page::Page},
    kurbo::{BezPath, Point, Rect},
    vello_cpu::color::palette::css::WHITE,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, mpsc},
};

/// Nested content needs more than a thread usually gets.
const STACK: usize = 16 * 1024 * 1024;
/// Of one drawn page. A larger one is drawn smaller.
const PIXELS: f32 = 16_000_000.;
const SIDE: f32 = 8192.;
/// Pages drawn before the fonts and images kept for them are forgotten.
const KEPT: usize = 16;

enum Job {
    Draw(usize, f32, oneshot::Sender<Option<PageImage>>),
    Text(usize, oneshot::Sender<Option<PageText>>),
}

struct Opened {
    pages: Vec<PageSize>,
    /// The thread ends when this is dropped.
    jobs: mpsc::Sender<Job>,
}

impl PdfDocument for Opened {
    fn pages(&self) -> &[PageSize] {
        &self.pages
    }

    fn draw(&self, page: usize, scale: f32) -> BoxFuture<'static, Option<PageImage>> {
        let (reply, image) = oneshot::channel();
        let _ = self.jobs.send(Job::Draw(page, scale, reply));
        Box::pin(async move { image.await.ok().flatten() })
    }

    fn text(&self, page: usize) -> BoxFuture<'static, Option<PageText>> {
        let (reply, text) = oneshot::channel();
        let _ = self.jobs.send(Job::Text(page, reply));
        Box::pin(async move { text.await.ok().flatten() })
    }
}

/// `None` for a file that is something else.
pub(super) fn sniff(service: &DocumentService, path: &Path) -> io::Result<Option<FileView>> {
    let (file, stamp) = service.open_file(path)?;
    let mut head = Vec::new();
    file.take(1024).read_to_end(&mut head)?;
    let named = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    // Some programs write a few bytes before the header.
    let pdf = head.starts_with(b"%PDF-") || named && head.windows(5).any(|w| w == b"%PDF-");
    Ok(pdf.then(|| FileView::Pdf {
        bytes: stamp.len,
        modified: stamp.modified.map(|m| m.into_std()),
    }))
}

pub(super) fn open(
    service: &DocumentService,
    path: &Path,
    password: Option<String>,
) -> anyhow::Result<PdfOpen> {
    let Some((bytes, _)) = service.read_limited(&workspace_relative(path)?, MAX_PDF_BYTES)? else {
        return Ok(PdfOpen::TooLarge);
    };
    let (jobs, work) = mpsc::channel();
    let (ready, opened) = mpsc::channel();
    std::thread::Builder::new()
        .name("pdf".into())
        .stack_size(STACK)
        .spawn(move || {
            let pdf = match Pdf::new_with_password(bytes, password.as_deref().unwrap_or_default()) {
                Ok(pdf) => pdf,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            drop(password);
            let pages = pdf.pages().iter().map(|page| size(page)).collect();
            if ready.send(Ok(pages)).is_ok() {
                drop(ready);
                carry_out(&pdf, &work);
            }
        })?;
    Ok(match opened.recv() {
        Ok(Ok(pages)) => PdfOpen::Ready(Arc::new(Opened { pages, jobs })),
        Ok(Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected))) => PdfOpen::Password,
        // The thread has panicked when there is no answer.
        Ok(Err(_)) | Err(_) => PdfOpen::Invalid,
    })
}

fn size(page: &Page<'_>) -> PageSize {
    let (width, height) = page.render_dimensions();
    let usual = |side: f32, normal: f32| match side.is_finite() && side >= 1. {
        true => side.min(100_000.),
        false => normal,
    };
    PageSize {
        width: usual(width, 595.),
        height: usual(height, 842.),
    }
}

fn carry_out(pdf: &Pdf, work: &mpsc::Receiver<Job>) {
    let settings = InterpreterSettings::default();
    let mut cache = RenderCache::new();
    let mut drawn = 0;
    while let Ok(job) = work.recv() {
        match job {
            Job::Draw(number, scale, reply) => {
                // The page has left the window in the meantime.
                if reply.is_canceled() {
                    continue;
                }
                let image = pdf.pages().get(number).and_then(|page| {
                    let drawing = AssertUnwindSafe(|| draw(page, scale, &cache, &settings));
                    catch_unwind(drawing).ok().flatten()
                });
                drawn += 1;
                if image.is_none() || drawn % KEPT == 0 {
                    cache = RenderCache::new();
                }
                let _ = reply.send(image);
            }
            Job::Text(number, reply) => {
                if reply.is_canceled() {
                    continue;
                }
                let text = pdf.pages().get(number).and_then(|page| {
                    catch_unwind(AssertUnwindSafe(|| text(pdf, page, &settings))).ok()
                });
                let _ = reply.send(text);
            }
        }
    }
}

fn draw<'a>(
    page: &'a Page<'a>,
    scale: f32,
    cache: &RenderCache<'a>,
    settings: &InterpreterSettings,
) -> Option<PageImage> {
    let PageSize { width, height } = size(page);
    let scale = scale
        .min((PIXELS / (width * height)).sqrt())
        .min(SIDE / width.max(height));
    if page.render_dimensions() != (width, height) || width * scale < 1. || height * scale < 1. {
        return None;
    }
    let pixmap = hayro::render(
        page,
        cache,
        settings,
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    // Nothing shines through the white page, so alpha changes no color.
    let mut bgra = pixmap.data_as_u8_slice().to_vec();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(PageImage {
        width: pixmap.width().into(),
        height: pixmap.height().into(),
        bgra,
    })
}

fn text(pdf: &Pdf, page: &Page<'_>, settings: &InterpreterSettings) -> PageText {
    let cache = InterpreterCache::new();
    let start = page.initial_transform(true).to_kurbo();
    let PageSize { width, height } = size(page);
    let area = Rect::new(0., 0., width.into(), height.into());
    let mut context = Context::new(start, area, &cache, pdf.xref(), settings.clone());
    let mut reader = Reader {
        page: area,
        ..Default::default()
    };
    interpret_page(page, &mut context, &mut reader);
    reader.found
}

/// Takes the letters a page draws, also the invisible ones a scanner adds.
#[derive(Default)]
struct Reader {
    page: Rect,
    found: PageText,
    last: Option<Stroke>,
}

/// One letter as it is written.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    from: Point,
    /// Where the next one is expected.
    to: Point,
    size: f64,
}

/// What the file leaves out between two letters.
fn gap(last: &Stroke, next: &Stroke) -> &'static str {
    let along = last.to - last.from;
    let length = along.hypot();
    let size = last.size.max(next.size);
    if length <= 0. || size <= 0. {
        return " ";
    }
    let way = next.from - last.to;
    let ahead = way.dot(along) / length / size;
    let aside = way.cross(along).abs() / length / size;
    if aside > 0.5 || ahead < -0.5 {
        "\n"
    } else if ahead > 0.15 {
        " "
    } else {
        ""
    }
}

impl Reader {
    fn add(&mut self, letter: &str, stroke: Stroke, area: Rect) {
        let text = &mut self.found.text;
        if let Some(last) = &self.last {
            // Bold made by writing twice.
            let moved = (stroke.from - last.from).hypot();
            if moved < stroke.size * 0.1 && text.ends_with(letter) {
                return;
            }
            if !text.is_empty() && !text.ends_with(char::is_whitespace) {
                text.push_str(gap(last, &stroke));
            } else if text.ends_with(' ') && gap(last, &stroke) == "\n" {
                text.pop();
                // The space may have had a place on the page.
                let end = text.len();
                self.found.letters.retain(|l| l.at < end);
                text.push('\n');
            }
        }
        self.last = Some(stroke);
        if letter.trim().is_empty() {
            if text.is_empty() || text.ends_with(char::is_whitespace) {
                return;
            }
            text.push(' ');
            let at = text.len() - 1;
            self.keep(at, area);
            return;
        }
        let at = text.len();
        for c in letter.chars() {
            match c {
                '\u{fb00}' => text.push_str("ff"),
                '\u{fb01}' => text.push_str("fi"),
                '\u{fb02}' => text.push_str("fl"),
                '\u{fb03}' => text.push_str("ffi"),
                '\u{fb04}' => text.push_str("ffl"),
                '\u{fb05}' | '\u{fb06}' => text.push_str("st"),
                c if c.is_control() => {}
                c => text.push(c),
            }
        }
        if text.len() > at {
            self.keep(at, area);
        }
    }

    fn keep(&mut self, at: usize, area: Rect) {
        self.found.letters.push(Letter {
            at,
            area: Area {
                left: area.x0 as f32,
                top: area.y0 as f32,
                right: area.x1 as f32,
                bottom: area.y1 as f32,
            },
        });
    }
}

impl Device<'_> for Reader {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let letter = match glyph.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => continue,
            };
            let width = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width(),
                Glyph::Type3(type3) => type3.advance_width(),
            };
            // Letters are drawn in a square of 1000 units.
            let width = width.map_or(500., f64::from);
            let transform = props.transform * glyph.transform();
            let up = transform * Point::new(0., 1000.) - transform * Point::ZERO;
            let stroke = Stroke {
                from: transform * Point::ZERO,
                to: transform * Point::new(width, 0.),
                size: up.hypot(),
            };
            let area = transform.transform_rect_bbox(Rect::new(0., -220., width, 780.));
            let seen = area.is_finite() && self.page.contains(area.center());
            if seen {
                self.add(&letter, stroke, area);
            }
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'_>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

#[cfg(test)]
#[path = "pdf_tests.rs"]
mod tests;

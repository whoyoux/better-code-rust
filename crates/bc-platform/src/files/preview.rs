//! Content dispatch and bounded, offline decoding on the file service worker.
use super::*;
use bc_engine::{FileView, PreviewFrame, PreviewImage};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use resvg::{tiny_skia, usvg};
use std::io::Cursor;

const BYTES: u64 = 32 * 1024 * 1024;
const PIXELS: u64 = 24_000_000;
const SIDE: u32 = 8192;

impl DocumentService {
    pub(super) fn preview(&self, path: &Path) -> io::Result<FileView> {
        let path = workspace_relative(path)?;
        if let Some(pdf) = pdf::sniff(self, &path)? {
            return Ok(pdf);
        }
        let Some((bytes, stamp)) = self.read_limited(&path, BYTES)? else {
            return Ok(FileView::ImageLimit);
        };
        let length = stamp.len;
        let modified = stamp.modified.map(|m| m.into_std());
        if let Ok(format) = image::guess_format(&bytes) {
            return Ok(raster(&bytes, format).map_or_else(
                |e| e,
                |mut i| {
                    i.modified = modified;
                    FileView::Image(Box::new(i))
                },
            ));
        }
        let image_name = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "png"
                        | "jpg"
                        | "jpeg"
                        | "bmp"
                        | "gif"
                        | "webp"
                        | "ico"
                        | "tif"
                        | "tiff"
                        | "svg"
                        | "heic"
                )
            });
        if length > MAX_DOCUMENT_BYTES && !image_name {
            return Ok(FileView::TooLarge);
        }
        if length > MAX_DOCUMENT_BYTES {
            return Ok(FileView::ImageLimit);
        }
        let DocumentRead::Text(document) = self.text_document(path.clone(), bytes, stamp)? else {
            return Ok(if image_name {
                FileView::InvalidImage
            } else {
                FileView::Binary
            });
        };
        let source = project::text(document);
        let text = source.text.trim_start();
        if text.starts_with('<') && text.contains("<svg") {
            match svg(text, length) {
                Ok(mut data) => {
                    data.modified = modified;
                    data.source = Some(source);
                    return Ok(FileView::Image(Box::new(data)));
                }
                Err(FileView::Binary) => {}
                Err(error) => return Ok(error),
            }
        }
        if image_name {
            return Ok(FileView::InvalidImage);
        }
        Ok(FileView::Text(source))
    }
}

fn check(w: u32, h: u32, count: usize) -> Result<(), FileView> {
    if w == 0
        || h == 0
        || w > SIDE
        || h > SIDE
        || count > 300
        || u64::from(w) * u64::from(h) * count as u64 > PIXELS
    {
        return Err(FileView::ImageLimit);
    }
    Ok(())
}
fn frame(mut bgra: Vec<u8>, delay_ms: u32) -> PreviewFrame {
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    PreviewFrame { bgra, delay_ms }
}
fn raster(bytes: &[u8], format: ImageFormat) -> Result<PreviewImage, FileView> {
    let invalid = |_: image::ImageError| FileView::InvalidImage;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(160 * 1024 * 1024);
    let mut frames = Vec::new();
    let (width, height) = if format == ImageFormat::Gif {
        let mut decoder =
            image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(invalid)?;
        let (w, h) = decoder.dimensions();
        check(w, h, 1)?;
        decoder.set_limits(limits).map_err(invalid)?;
        for next in decoder.into_frames() {
            check(w, h, frames.len() + 1)?;
            let f = next.map_err(invalid)?;
            let (n, d) = f.delay().numer_denom_ms();
            frames.push(frame(f.into_buffer().into_raw(), (n / d).max(20)));
        }
        if frames.is_empty() {
            return Err(FileView::InvalidImage);
        }
        (w, h)
    } else {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(invalid)?;
        let (w, h) = decoder.dimensions();
        check(w, h, 1)?;
        if decoder.total_bytes() > 160 * 1024 * 1024 {
            return Err(FileView::ImageLimit);
        }
        let orientation = decoder.orientation().map_err(invalid)?;
        let mut image = DynamicImage::from_decoder(decoder).map_err(invalid)?;
        image.apply_orientation(orientation);
        let rgba = image.into_rgba8();
        let size = rgba.dimensions();
        frames.push(frame(rgba.into_raw(), 0));
        size
    };
    Ok(PreviewImage {
        width,
        height,
        bytes: bytes.len() as u64,
        frames,
        source: None,
        modified: None,
    })
}

fn svg(text: &str, bytes: u64) -> Result<PreviewImage, FileView> {
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 50_000,
            ..Default::default()
        },
    )
    .map_err(|_| FileView::Binary)?;
    if doc.root_element().tag_name().name() != "svg" {
        return Err(FileView::Binary);
    }
    let mut options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        font_family: "Inter".into(),
        ..Default::default()
    };
    options
        .fontdb_mut()
        .load_font_data(include_bytes!("../../../bc-ui/fonts/Inter-Regular.ttf").to_vec());
    options.fontdb_mut().set_sans_serif_family("Inter");
    let tree = usvg::Tree::from_xmltree(&doc, &options).map_err(|_| FileView::InvalidImage)?;
    let size = tree.size().to_int_size();
    let (width, height) = (size.width(), size.height());
    check(width, height, 1)?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or(FileView::ImageLimit)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    Ok(PreviewImage {
        width,
        height,
        bytes,
        frames: vec![frame(pixmap.take_demultiplied(), 0)],
        source: None,
        modified: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Frame, RgbaImage, codecs::gif::GifEncoder};
    #[test]
    fn signatures_win_over_extensions_and_frames_are_bounded() -> anyhow::Result<()> {
        use ImageFormat::*;
        let folder = tempfile::tempdir()?;
        let service = DocumentService::open(folder.path())?;
        let path = Path::new("not-an-image.txt");
        let read = |data: &[u8]| -> io::Result<FileView> {
            std::fs::write(folder.path().join(path), data)?;
            service.preview(path)
        };
        for format in [Png, Jpeg, WebP, Bmp, Tiff, Ico] {
            let mut out = Cursor::new(Vec::new());
            if format == Ico {
                DynamicImage::new_rgba8(8, 6)
            } else {
                DynamicImage::new_rgb8(8, 6)
            }
            .write_to(&mut out, format)?;
            let FileView::Image(image) = read(out.get_ref())? else {
                panic!("{format:?}")
            };
            assert_eq!((image.width, image.height), (8, 6));
            assert_eq!(image.frames[0].bgra.len(), 8 * 6 * 4);
        }
        let mut bytes = Vec::new();
        GifEncoder::new(&mut bytes).encode_frames([
            Frame::new(RgbaImage::new(8, 6)),
            Frame::new(RgbaImage::new(8, 6)),
        ])?;
        let FileView::Image(image) = read(&bytes)? else {
            panic!()
        };
        assert_eq!(image.frames.len(), 2);
        assert!(image.frames[0].delay_ms > 0);
        assert_eq!(read(b"GIF89a")?, FileView::InvalidImage);
        assert!(check(4000, 3000, 3).is_err());
        assert!(check(1, 1, 301).is_err());
        let file = std::fs::File::create(folder.path().join(path))?;
        file.set_len(BYTES + 1)?;
        assert_eq!(service.preview(path)?, FileView::ImageLimit);
        Ok(())
    }
    #[test]
    fn svg_is_offline_and_includes_source() -> anyhow::Result<()> {
        let folder = tempfile::tempdir()?;
        let service = DocumentService::open(folder.path())?;
        let path = Path::new("drawing");
        let xml = r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1"><rect width="1" height="1" fill="red"/><image href="https://invalid.invalid/p.png" width="2" height="1"/><image href="file:///not-allowed" width="2" height="1"/></svg>"#;
        std::fs::write(folder.path().join(path), xml)?;
        let FileView::Image(data) = service.preview(path)? else {
            panic!()
        };
        assert_eq!(data.frames[0].bgra, [0, 0, 255, 255, 0, 0, 0, 0]);
        assert_eq!(data.source.unwrap().text, xml);
        assert_eq!(
            svg(&xml.replace("width=\"2\"", "width=\"90000\""), 100),
            Err(FileView::ImageLimit)
        );
        Ok(())
    }
}

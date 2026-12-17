//! Attached files and the application's copies of images and long texts, named by SHA-256
//! under `data/attachments`.
use anyhow::{Context, Result, anyhow, bail, ensure};
use bc_engine::{
    Attachment, Attachments, Content, ImageKind, Source,
    attachments::{MAX_FILE_BYTES, MAX_IMAGE_BYTES},
};
use bc_i18n::platform as t;
use futures::future::BoxFuture;
use image::{DynamicImage, ImageDecoder as _, ImageReader};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::File,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

/// A pasted bitmap is not compressed; as a PNG it still has to fit the limit.
const MAX_PASTED_BYTES: usize = 256 * 1024 * 1024;
/// Longer side, enough for a dense screen.
const THUMBNAIL: u32 = 320;

pub struct LocalAttachments {
    dir: PathBuf,
}

impl LocalAttachments {
    pub fn new(data: &Path) -> Self {
        Self {
            dir: data.join("attachments"),
        }
    }

    /// Deletes the copies no message refers to, such as those of a discarded
    /// draft. Only for the instance that owns the database, before its window.
    pub fn retain(&self, used: &HashSet<String>) -> std::io::Result<()> {
        let entries = match std::fs::read_dir(&self.dir) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let hash = name.split('.').next().unwrap_or_default();
            // Nothing but our own names, and what a stopped write left.
            let ours = name.ends_with(".tmp") || hash.len() == 64;
            if ours && !used.contains(hash) && entry.file_type()?.is_file() {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    fn file(&self, sha256: &str, kind: ImageKind) -> PathBuf {
        self.dir.join(format!("{sha256}.{}", kind.name()))
    }

    fn small(&self, sha256: &str) -> PathBuf {
        self.dir.join(format!("{sha256}.thumb.png"))
    }

    fn keep(
        &self,
        name: String,
        kind: ImageKind,
        bytes: &[u8],
        image: &DynamicImage,
    ) -> Result<Attachment> {
        let sha256 = hash(bytes);
        let small = if image.width().max(image.height()) > THUMBNAIL {
            png(&image.thumbnail(THUMBNAIL, THUMBNAIL))?
        } else {
            png(image)?
        };
        save(&self.file(&sha256, kind), bytes)
            .and_then(|()| save(&self.small(&sha256), &small))
            .with_context(|| t::image_not_saved(&name))?;
        Ok(Attachment {
            name,
            size: bytes.len() as u64,
            source: Source::Image { sha256, kind },
        })
    }
}

fn hash(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Opens a regular file. Checked before opening, which could block on a pipe.
fn open(path: &Path) -> Result<(File, u64)> {
    // The user reads these in the composer: no path and no system error text.
    let missing = || t::attachment_missing(name_of(path));
    let metadata = std::fs::metadata(path).map_err(|_| anyhow!(missing()))?;
    ensure!(!metadata.is_dir(), t::attachment_folder(name_of(path)));
    ensure!(metadata.is_file(), missing());
    let file = File::open(path).map_err(|_| anyhow!(t::file_not_read(name_of(path))))?;
    ensure!(
        metadata.len() <= MAX_FILE_BYTES,
        t::attachment_too_large(name_of(path), MAX_FILE_BYTES / (1024 * 1024 * 1024))
    );
    Ok((file, metadata.len()))
}

fn save(target: &Path, bytes: &[u8]) -> Result<()> {
    let dir = target.parent().context("attachment folder")?;
    std::fs::create_dir_all(dir)?;
    // A copy with this name already holds these bytes, unless it is damaged.
    if std::fs::read(target).is_ok_and(|saved| saved == bytes) {
        return Ok(());
    }
    let partial = target.with_extension(format!("{}.tmp", uuid::Uuid::now_v7().simple()));
    let written = File::create_new(&partial)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&partial, target));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    Ok(written?)
}

/// Decodes an image, upright. The limits of `image` stop one that would need
/// far more memory than its file.
fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    let read = || -> Result<DynamicImage> {
        let mut decoder = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()?
            .into_decoder()?;
        let orientation = decoder.orientation()?;
        let mut image = DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        Ok(image)
    };
    // What cannot be shown here would only be refused by the provider.
    read().map_err(|_| anyhow!(t::image_not_supported()))
}

fn png(image: &DynamicImage) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    image.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)?;
    Ok(bytes)
}

fn ensure_image_fits(name: &str, size: u64) -> Result<()> {
    ensure!(
        size <= MAX_IMAGE_BYTES,
        t::image_too_large(name, MAX_IMAGE_BYTES / (1024 * 1024))
    );
    Ok(())
}

impl Attachments for LocalAttachments {
    fn add_file(&self, path: PathBuf) -> BoxFuture<'static, Result<Attachment>> {
        let store = Self {
            dir: self.dir.clone(),
        };
        blocking(move || {
            let path = std::path::absolute(&path)?;
            // Stored as text, and the agent must get the same path back.
            ensure!(
                path.to_str().is_some(),
                t::attachment_missing(name_of(&path))
            );
            let (mut file, size) = open(&path)?;
            let name = name_of(&path);
            let unread = |_| anyhow!(t::file_not_read(name_of(&path)));
            let mut bytes = Vec::new();
            (&mut file)
                .take(16)
                .read_to_end(&mut bytes)
                .map_err(unread)?;
            let Some(kind) = ImageKind::of(&bytes) else {
                return Ok(Attachment {
                    name,
                    size,
                    source: Source::File(path),
                });
            };
            ensure_image_fits(&name, size)?;
            // Keep the bound even if the file grows meanwhile.
            file.take(MAX_IMAGE_BYTES)
                .read_to_end(&mut bytes)
                .map_err(unread)?;
            ensure_image_fits(&name, bytes.len() as u64)?;
            store.keep(name, kind, &bytes, &decode(&bytes)?)
        })
    }

    fn add_image(&self, bytes: Vec<u8>) -> BoxFuture<'static, Result<Attachment>> {
        let store = Self {
            dir: self.dir.clone(),
        };
        blocking(move || {
            let name = t::pasted_image();
            ensure!(bytes.len() <= MAX_PASTED_BYTES, t::image_not_supported());
            let image = decode(&bytes)?;
            let (kind, bytes) = match ImageKind::of(&bytes) {
                Some(kind) => (kind, bytes),
                // Windows gives screenshots as BMP, macOS some images as TIFF.
                None => (ImageKind::Png, png(&image)?),
            };
            ensure_image_fits(name, bytes.len() as u64)?;
            store.keep(format!("{name}.{}", kind.name()), kind, &bytes, &image)
        })
    }

    fn add_text(&self, text: String) -> BoxFuture<'static, Result<Attachment>> {
        let dir = self.dir.clone();
        blocking(move || {
            let name = format!("{}.txt", t::pasted_text());
            // The agent opens it by this path, like any other file.
            let path = std::path::absolute(dir.join(format!("{}.txt", hash(text.as_bytes()))))?;
            save(&path, text.as_bytes()).with_context(t::text_not_saved)?;
            Ok(Attachment {
                name,
                size: text.len() as u64,
                source: Source::File(path),
            })
        })
    }

    fn thumbnail(&self, sha256: &str) -> PathBuf {
        self.small(sha256)
    }

    fn load(&self, attachment: Attachment) -> BoxFuture<'static, Result<Content>> {
        let store = Self {
            dir: self.dir.clone(),
        };
        blocking(move || match attachment.source {
            Source::File(path) => {
                let (_, size) = open(&path)?;
                Ok(Content::File {
                    name: attachment.name,
                    path,
                    size,
                })
            }
            Source::Image { sha256, kind } => {
                let copy = store.file(&sha256, kind);
                let mut bytes = Vec::new();
                let read = File::open(copy)
                    .and_then(|file| file.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes));
                if read.is_err() || hash(&bytes) != sha256 {
                    bail!(t::image_copy_lost(&attachment.name));
                }
                Ok(Content::Image { kind, bytes })
            }
        })
    }
}

/// Filesystem work and image decoding never run on the async threads.
fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> BoxFuture<'static, Result<T>> {
    Box::pin(async move {
        tokio::task::spawn_blocking(work)
            .await
            .context(t::files_interrupted())?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(width: u32, format: image::ImageFormat) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::new_rgb8(width, 30)
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    fn setup() -> (tempfile::TempDir, LocalAttachments) {
        let dir = tempfile::tempdir().unwrap();
        let store = LocalAttachments::new(&dir.path().join("data"));
        (dir, store)
    }

    #[tokio::test]
    async fn a_file_is_a_link_to_the_original_checked_again_before_sending() {
        let (dir, store) = setup();
        let path = dir.path().join("zażółć notes.txt");
        std::fs::write(&path, "one").unwrap();
        let added = store.add_file(path.clone()).await.unwrap();
        assert_eq!(added.name, "zażółć notes.txt");
        assert_eq!(added.source, Source::File(path.clone()));
        assert!(!dir.path().join("data").exists(), "nothing is copied");
        std::fs::write(&path, "longer").unwrap();
        let Content::File { size, .. } = store.load(added.clone()).await.unwrap() else {
            panic!("expected a file");
        };
        assert_eq!(size, 6);
        std::fs::remove_file(&path).unwrap();
        let error = store.load(added).await.err().unwrap();
        assert_eq!(
            format!("{error:#}"),
            t::attachment_missing("zażółć notes.txt")
        );
        assert!(
            store.add_file(dir.path().to_owned()).await.is_err(),
            "a folder"
        );
    }

    #[tokio::test]
    async fn an_image_is_copied_once_and_survives_the_original() {
        let (dir, store) = setup();
        let picture = sample(1000, image::ImageFormat::Png);
        // Recognized by content, whatever the name says.
        let path = dir.path().join("shot.txt");
        std::fs::write(&path, &picture).unwrap();
        let added = store.add_file(path.clone()).await.unwrap();
        let again = store.add_image(picture.clone()).await.unwrap();
        assert_eq!(added.source, again.source);
        std::fs::remove_file(&path).unwrap();
        let loaded = store.load(added.clone()).await.unwrap();
        assert!(
            matches!(loaded, Content::Image { kind: ImageKind::Png, bytes } if bytes == picture)
        );
        let Source::Image { sha256, kind } = &added.source else {
            panic!("expected an image");
        };
        let small = image::open(store.thumbnail(sha256)).unwrap();
        assert_eq!((small.width(), small.height()), (320, 10));
        // A damaged copy is never sent, and adding the image repairs it.
        std::fs::write(store.file(sha256, *kind), b"other").unwrap();
        assert!(store.load(added.clone()).await.is_err());
        store.add_image(picture).await.unwrap();
        assert!(store.load(added.clone()).await.is_ok());
    }

    #[tokio::test]
    async fn a_pasted_bitmap_becomes_png_and_other_bytes_are_refused() {
        let (_dir, store) = setup();
        let added = store
            .add_image(sample(4, image::ImageFormat::Bmp))
            .await
            .unwrap();
        assert!(added.name.ends_with(".png"));
        let Content::Image { bytes, .. } = store.load(added).await.unwrap() else {
            panic!("expected an image");
        };
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (4, 30));
        // Also one that only starts like an image.
        for bytes in [&b"<svg/>"[..], b"\x89PNG\r\n\x1a\nrest"] {
            assert!(store.add_image(bytes.to_vec()).await.is_err());
        }
        assert_eq!(std::fs::read_dir(&store.dir).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn size_limits_are_checked_before_anything_is_copied() {
        let (dir, store) = setup();
        let path = dir.path().join("big");
        std::fs::write(&path, sample(4, image::ImageFormat::Png)).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_len(MAX_IMAGE_BYTES).unwrap();
        assert!(store.add_file(path.clone()).await.unwrap().is_image());
        file.set_len(MAX_IMAGE_BYTES + 1).unwrap();
        assert!(store.add_file(path).await.is_err());
        // One image and its thumbnail.
        assert_eq!(std::fs::read_dir(&store.dir).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn only_unused_copies_are_cleaned_up() {
        let (_dir, store) = setup();
        store.retain(&HashSet::new()).unwrap();
        let kept = store
            .add_image(sample(4, image::ImageFormat::Png))
            .await
            .unwrap();
        let dropped = store
            .add_image(sample(4, image::ImageFormat::Gif))
            .await
            .unwrap();
        let text = store.add_text("zażółć\n".into()).await.unwrap();
        let unused = store.add_text("unused".into()).await.unwrap();
        let path = |text: &Attachment| match &text.source {
            Source::File(path) => path.clone(),
            Source::Image { .. } => panic!("expected a file"),
        };
        assert_eq!((&*text.name, text.size), ("Pasted text.txt", 11));
        assert_eq!(std::fs::read_to_string(path(&text)).unwrap(), "zażółć\n");
        let hash = path(&text)
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        std::fs::write(store.dir.join("notes.txt"), "not ours").unwrap();
        std::fs::write(store.dir.join("half.tmp"), "stopped write").unwrap();
        let Source::Image { sha256, .. } = &kept.source else {
            panic!("expected an image");
        };
        store
            .retain(&HashSet::from([sha256.clone(), hash]))
            .unwrap();
        assert!(path(&text).is_file() && !path(&unused).exists());
        assert!(store.load(kept.clone()).await.is_ok());
        assert!(store.load(dropped).await.is_err());
        // The image, its thumbnail, the text and the foreign file.
        assert_eq!(std::fs::read_dir(&store.dir).unwrap().count(), 4);
    }
}

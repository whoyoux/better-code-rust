//! Files and images sent with a message (CMP-04). A file is a link to the
//! original, which the agent opens itself. An image is copied when it is
//! added, because a pasted one has no file, and is sent as its bytes. The
//! limits are those of T3 Code.
use anyhow::{Result, ensure};
use bc_i18n::engine as t;
use futures::future::BoxFuture;
use std::path::PathBuf;

pub const MAX_ATTACHMENTS: usize = 100;
pub const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_ALL_IMAGES_BYTES: u64 = 80 * 1024 * 1024;
/// Characters in one message. A longer text goes as a file.
pub const MAX_MESSAGE_CHARS: usize = 120_000;
/// Only the link is sent.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The image formats every provider takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageKind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl ImageKind {
    const ALL: [Self; 4] = [Self::Png, Self::Jpeg, Self::Gif, Self::Webp];

    /// File extension and the name stored in the database.
    pub fn name(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }

    /// By content, never by the file name.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some(Self::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(Self::Gif),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Self::Webp),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Absolute path of the user's own file.
    File(PathBuf),
    /// The application's copy, named by its SHA-256 in hex.
    Image { sha256: String, kind: ImageKind },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub size: u64,
    pub source: Source,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        matches!(self.source, Source::Image { .. })
    }
}

/// What goes to the agent, read just before sending.
#[derive(Clone, PartialEq, Eq)]
pub enum Content {
    File {
        name: String,
        path: PathBuf,
        size: u64,
    },
    Image {
        kind: ImageKind,
        bytes: Vec<u8>,
    },
}

/// Where attachments come from and images are kept. `bc-platform` implements it.
pub trait Attachments: Send + Sync {
    /// Checks a file the user chose and copies it if it is an image.
    fn add_file(&self, path: PathBuf) -> BoxFuture<'static, Result<Attachment>>;
    /// Keeps a pasted image; other formats become PNG.
    fn add_image(&self, bytes: Vec<u8>) -> BoxFuture<'static, Result<Attachment>>;
    /// Keeps a text that is too long for a message as a file.
    fn add_text(&self, text: String) -> BoxFuture<'static, Result<Attachment>>;
    /// A small PNG made when the image was added, to show it.
    fn thumbnail(&self, sha256: &str) -> PathBuf;
    /// Fails when the file is gone or the copy is damaged.
    fn load(&self, attachment: Attachment) -> BoxFuture<'static, Result<Content>>;
}

/// How long a message is, when that is too much.
pub fn too_long(text: &str) -> Option<usize> {
    let text = text.trim();
    // No text has more characters than bytes.
    if text.len() <= MAX_MESSAGE_CHARS {
        return None;
    }
    Some(text.chars().count()).filter(|count| *count > MAX_MESSAGE_CHARS)
}

/// The limits of one message.
pub fn check(attachments: &[Attachment]) -> Result<()> {
    ensure!(
        attachments.len() <= MAX_ATTACHMENTS,
        t::too_many_attachments(MAX_ATTACHMENTS)
    );
    let images = attachments.iter().filter(|a| a.is_image());
    ensure!(
        images.map(|image| image.size).sum::<u64>() <= MAX_ALL_IMAGES_BYTES,
        t::images_too_large(MAX_ALL_IMAGES_BYTES / (1024 * 1024))
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(size: u64) -> Attachment {
        Attachment {
            name: "a.png".into(),
            size,
            source: Source::Image {
                sha256: "0".repeat(64),
                kind: ImageKind::Png,
            },
        }
    }

    #[test]
    fn the_limits_of_a_message_are_inclusive() {
        assert!(check(&vec![image(1); MAX_ATTACHMENTS]).is_ok());
        assert!(check(&vec![image(1); MAX_ATTACHMENTS + 1]).is_err());
        assert!(check(&vec![image(MAX_IMAGE_BYTES); 8]).is_ok());
        let mut over = vec![image(MAX_IMAGE_BYTES); 8];
        over.push(image(1));
        assert!(check(&over).is_err());
        // Files are links: their size does not count.
        let file = Attachment {
            name: "big".into(),
            size: MAX_FILE_BYTES,
            source: Source::File("/big".into()),
        };
        assert!(check(&vec![file; MAX_ATTACHMENTS]).is_ok());
    }

    #[test]
    fn the_length_of_a_message_is_counted_in_characters() {
        let most = "ż".repeat(MAX_MESSAGE_CHARS);
        assert_eq!(too_long(&most), None);
        assert_eq!(too_long(&format!("\n{most}  ")), None);
        assert_eq!(too_long(&format!("{most}a")), Some(MAX_MESSAGE_CHARS + 1));
    }

    #[test]
    fn images_are_recognized_by_content() {
        assert_eq!(
            ImageKind::of(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(ImageKind::Webp)
        );
        assert_eq!(ImageKind::of(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(ImageKind::of(b"GIF89a"), Some(ImageKind::Gif));
        assert_eq!(ImageKind::of(b""), None);
        for kind in ImageKind::ALL {
            assert_eq!(ImageKind::parse(kind.name()), Some(kind));
        }
    }
}

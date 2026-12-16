use super::*;
use futures::executor::block_on;

/// A file with these page contents and the font `F1`. Without its table of
/// objects, which a reader has to survive anyway.
fn file(pages: &[&str]) -> Vec<u8> {
    let mut out = String::from("%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let kids: Vec<_> = (0..pages.len())
        .map(|i| format!("{} 0 R", 10 + i * 2))
        .collect();
    out += &format!(
        "2 0 obj\n<< /Type /Pages /Count {} /Kids [{}] >>\nendobj\n\
         3 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
        pages.len(),
        kids.join(" ")
    );
    for (i, body) in pages.iter().enumerate() {
        let number = 10 + i * 2;
        out += &format!(
            "{number} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] \
             /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>\nendobj\n\
             {} 0 obj\n<< /Length {} >>\nstream\n{body}\nendstream\nendobj\n",
            number + 1,
            number + 1,
            body.len()
        );
    }
    out += "trailer\n<< /Root 1 0 R >>\n%%EOF\n";
    out.into_bytes()
}

struct Folder(tempfile::TempDir);

impl Folder {
    fn with(name: &str, bytes: &[u8]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join(name), bytes).unwrap();
        Self(folder)
    }

    fn service(&self) -> DocumentService {
        DocumentService::open(self.0.path()).unwrap()
    }

    fn open(&self, name: &str, password: Option<&str>) -> PdfOpen {
        open(
            &self.service(),
            Path::new(name),
            password.map(str::to_owned),
        )
        .unwrap()
    }
}

fn ready(opened: PdfOpen) -> Arc<dyn PdfDocument> {
    match opened {
        PdfOpen::Ready(document) => document,
        PdfOpen::Password => panic!("wants a password"),
        PdfOpen::Invalid | PdfOpen::TooLarge => panic!("cannot be opened"),
    }
}

#[test]
fn pages_are_drawn_and_their_text_keeps_words_and_lines() {
    // `Tj` after a big `Td` and a wide gap in `TJ` stand for spaces.
    let body = "BT /F1 20 Tf 20 150 Td (Hello) Tj 80 0 Td (there) Tj ET\n\
                BT /F1 20 Tf 20 120 Td [(Sec) -20 (ond) -600 (line  x)] TJ ET\n\
                1 0 0 rg 0 0 300 50 re f";
    let folder = Folder::with("a.pdf", &file(&[body, "", "BT /F1 9 Tf (off) Tj"]));
    let document = ready(folder.open("a.pdf", None));
    let size = PageSize {
        width: 300.,
        height: 200.,
    };
    assert_eq!(document.pages(), [size; 3]);
    let text = block_on(document.text(0)).unwrap();
    assert_eq!(text.text, "Hello there\nSecond line x");
    let hello = text.areas(&(0..5));
    assert_eq!(hello.len(), 1, "{hello:?}");
    // The baseline is 150 points above the bottom of a 200 point page.
    assert!((19. ..22.).contains(&hello[0].left), "{hello:?}");
    assert!(hello[0].top < 40. && hello[0].bottom > 50., "{hello:?}");
    assert!((55. ..75.).contains(&hello[0].right), "{hello:?}");
    assert_eq!(block_on(document.text(1)).unwrap(), PageText::default());

    let image = block_on(document.draw(0, 2.)).unwrap();
    assert_eq!((image.width, image.height), (600, 400));
    assert_eq!(image.bgra.len(), 600 * 400 * 4);
    assert_eq!(image.bgra[..4], [255; 4]);
    // Blue, green, red: the last row is red.
    assert_eq!(image.bgra[599 * 400 * 4..][..4], [0, 0, 255, 255]);
    // However large it is asked for, it has a limit.
    let large = block_on(document.draw(0, 1000.)).unwrap();
    assert!(large.width.max(large.height) <= SIDE as u32);
    assert!((large.width * large.height) as f32 <= PIXELS);
    assert!(block_on(document.draw(3, 1.)).is_none());
    assert!(block_on(document.text(3)).is_none());
}

#[test]
fn a_password_opens_the_file() {
    let locked = include_bytes!("../../tests/fixtures/locked.pdf");
    let folder = Folder::with("locked.pdf", locked);
    for wrong in [None, Some(""), Some("no")] {
        assert!(matches!(
            folder.open("locked.pdf", wrong),
            PdfOpen::Password
        ));
    }
    let document = ready(folder.open("locked.pdf", Some("open-me")));
    assert_eq!(block_on(document.text(0)).unwrap().text, "Locked page");
}

#[test]
fn damaged_files_never_stop_the_application() {
    let whole = file(&["BT /F1 20 Tf 20 150 Td (Hello) Tj ET", "q q q 0 0 1 rg"]);
    let folder = Folder::with("a.pdf", b"%PDF-1.7 and nothing else");
    assert!(matches!(folder.open("a.pdf", None), PdfOpen::Invalid));
    let path = folder.0.path().join("a.pdf");
    let mut cases: Vec<Vec<u8>> = (0..whole.len())
        .step_by(23)
        .map(|cut| whole[..cut].to_vec())
        .collect();
    cases.extend((0..whole.len()).step_by(11).map(|at| {
        let mut bytes = whole.clone();
        bytes[at] ^= 0x15;
        bytes
    }));
    // Content that contains itself.
    let itself = String::from_utf8(file(&["/X Do"])).unwrap();
    cases.push(
        itself
            .replace("/Length 5", "/Subtype /Form /BBox [0 0 9 9] /Resources << /XObject << /X 11 0 R >> >> /Length 5")
            .replace("/Font <<", "/XObject << /X 11 0 R >> /Font <<")
            .into_bytes(),
    );
    for bytes in cases {
        std::fs::write(&path, bytes).unwrap();
        if let PdfOpen::Ready(document) = folder.open("a.pdf", None) {
            for page in 0..document.pages().len() {
                let _ = block_on(document.draw(page, 0.5));
                let _ = block_on(document.text(page));
            }
        }
    }
}

#[test]
fn a_pdf_is_told_by_its_header() {
    let whole = file(&[""]);
    let folder = Folder::with("no-extension", &whole);
    let root = folder.0.path();
    std::fs::write(root.join("late.PDF"), [b"\r\n\r\n", &whole[..]].concat()).unwrap();
    std::fs::write(root.join("notes.txt"), "about %PDF-1.7").unwrap();
    std::fs::write(root.join("fake.pdf"), "only text").unwrap();
    let service = folder.service();
    for name in ["no-extension", "late.PDF"] {
        let view = service.preview(Path::new(name)).unwrap();
        assert!(matches!(view, FileView::Pdf { .. }), "{name}: {view:?}");
    }
    for name in ["notes.txt", "fake.pdf"] {
        let view = service.preview(Path::new(name)).unwrap();
        assert!(matches!(view, FileView::Text(_)), "{name}: {view:?}");
    }
    assert!(open(&service, Path::new("../x.pdf"), None).is_err());
}

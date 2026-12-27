//! Documents read in a process of their own: a good one, and what is made to
//! harm whoever opens it.

use std::fs::File;
use std::io::{Seek as _, Write as _};
use std::path::PathBuf;

use envelope_reader::{Place, Reader, Unreadable};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn reader() -> Reader {
    Reader::apart(PathBuf::from(env!("CARGO_BIN_EXE_document-text"))).within(1)
}

/// In a file that has no name.
fn file(data: &[u8]) -> File {
    let path = std::env::temp_dir().join(format!(
        "envelope-reader-{}-{}",
        std::process::id(),
        data.len()
    ));
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    file.write_all(data).unwrap();
    file.rewind().unwrap();
    file
}

fn word(body: impl FnOnce(&mut dyn std::io::Write)) -> Vec<u8> {
    let mut out = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    out.start_file("_rels/.rels", options).unwrap();
    out.write_all(br#"<Relationships><Relationship Id="a" Type="x/officeDocument" Target="word/document.xml"/></Relationships>"#).unwrap();
    out.start_file("word/document.xml", options).unwrap();
    out.write_all(b"<w:document><w:body>").unwrap();
    body(&mut out);
    out.write_all(b"</w:body></w:document>").unwrap();
    out.finish().unwrap().into_inner()
}

#[tokio::test]
async fn a_document_is_read_in_another_process() {
    let data = word(|out| {
        out.write_all("<w:p><w:r><w:t>Merhaba, dünya</w:t></w:r></w:p>".as_bytes())
            .unwrap();
    });
    let piece = reader()
        .read(file(&data), Place::default(), 100)
        .await
        .unwrap();
    assert_eq!(piece.text, "Merhaba, dünya");
    assert_eq!(piece.next, None);
    let far = Place { part: 3, at: 0 };
    let none = reader().read(file(&data), far, 100).await;
    assert_eq!(none, Err(Unreadable::NoPart(1)));
}

#[tokio::test]
async fn one_that_unpacks_to_more_than_there_is_memory_ends_only_itself() {
    let much = vec![b'a'; 1 << 20];
    let data = word(|out| {
        out.write_all(b"<w:p><w:r><w:t>").unwrap();
        for _ in 0..700 {
            out.write_all(&much).unwrap();
        }
        out.write_all(b"</w:t></w:r></w:p>").unwrap();
    });
    assert!(data.len() < 2 << 20);
    let read = reader().read(file(&data), Place::default(), 100).await;
    assert!(
        matches!(read, Err(Unreadable::TooMuch | Unreadable::Broken)),
        "{read:?}"
    );
}

#[tokio::test]
async fn one_that_never_ends_is_ended() {
    // Each list is in the one before it, ten times: ten thousand million rows.
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_string(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Contents 4 0 R/Resources<</XObject<</X 5 0 R>>>>>>".to_string(),
        "<</Length 5>>stream\n/X Do\nendstream".to_string(),
    ];
    for n in 5..15 {
        let inner = "/X Do 0 0 5 5 re f ".repeat(10);
        objects.push(format!(
            "<</Type/XObject/Subtype/Form/BBox[0 0 100 100]/Resources<</XObject<</X {} 0 R>>>>/Length {}>>stream\n{inner}\nendstream",
            n + 1,
            inner.len()
        ));
    }
    objects
        .push("<</Type/XObject/Subtype/Form/BBox[0 0 9 9]/Length 1>>stream\n \nendstream".into());
    let mut data = "%PDF-1.7\n".to_string();
    for (n, object) in objects.iter().enumerate() {
        data.push_str(&format!("{} 0 obj\n{object}\nendobj\n", n + 1));
    }
    data.push_str("trailer\n<</Root 1 0 R>>\n%%EOF\n");
    let started = std::time::Instant::now();
    let read = reader()
        .read(file(data.as_bytes()), Place::default(), 100)
        .await;
    assert!(started.elapsed().as_secs() < 10);
    assert_eq!(read, Err(Unreadable::TooMuch));
}

#[tokio::test]
async fn a_file_that_is_too_large_is_not_even_opened() {
    let large = file(b"%PDF-1.7");
    large.set_len(envelope_reader::LARGEST + 1).unwrap();
    let read = reader().read(large, Place::default(), 100).await;
    assert_eq!(read, Err(Unreadable::TooMuch));
}

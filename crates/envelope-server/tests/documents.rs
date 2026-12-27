//! The service starts itself again for each document out of somebody's mail,
//! with little memory. Here with its own way to give out memory, which likes to
//! take much of it at once.

use std::fs::File;
use std::io::Write as _;
use std::path::PathBuf;

use envelope_reader::{Parts, Place, Reader, Unreadable};

fn reader() -> Reader {
    Reader::apart(PathBuf::from(env!("CARGO_BIN_EXE_envelope-server")))
}

/// A file that is gone as soon as nobody has it open.
fn file(data: &[u8]) -> File {
    let path = std::env::temp_dir().join(format!("envelope-document-{}", uuid::Uuid::new_v4()));
    File::create_new(&path).unwrap().write_all(data).unwrap();
    let file = File::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    file
}

fn pdf(text: &str) -> Vec<u8> {
    let drawn = format!("BT /F 12 Tf 50 700 Td ({text}) Tj ET");
    format!(
        "%PDF-1.7\n1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n\
         2 0 obj\n<</Type/Pages/Count 1/Kids[4 0 R]>>\nendobj\n\
         3 0 obj\n<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>\nendobj\n\
         4 0 obj\n<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 5 0 R/Resources<</Font<</F 3 0 R>>>>>>\nendobj\n\
         5 0 obj\n<</Length {}>>stream\n{drawn}\nendstream\nendobj\n\
         trailer<</Root 1 0 R>>\n%%EOF\n",
        drawn.len()
    )
    .into_bytes()
}

#[tokio::test]
async fn the_service_reads_documents_in_a_process_of_its_own() {
    let reader = reader();
    let all = Place::default();
    let piece = reader.read(file(&pdf("Invoice 42")), all, 24_000).await;
    let piece = piece.unwrap();
    assert_eq!(piece.text, "[Page 1]\nInvoice 42");
    assert_eq!((piece.parts, piece.count), (Parts::Pages, 1));
    // A large one, as far as that may take memory.
    let mut large = pdf("Large");
    large.resize(24 << 20, b'\n');
    let piece = reader.read(file(&large), all, 24_000).await.unwrap();
    assert_eq!(piece.text, "[Page 1]\nLarge");
    let other = reader.read(file(b"Only words"), all, 24_000).await;
    assert_eq!(other.unwrap_err(), Unreadable::Other);
}

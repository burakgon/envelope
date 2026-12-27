//! What an agent gets to read of a document: `document-text FILE [PAGE]`. It
//! also is the program that [`envelope_reader::Reader`] starts in the tests.

use std::process::ExitCode;

use envelope_reader::{Place, WORD, child, read};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|a| a == WORD) {
        return child(&arguments);
    }
    let Some(data) = arguments.first().and_then(|file| std::fs::read(file).ok()) else {
        eprintln!("document-text FILE [PAGE]");
        return ExitCode::from(64);
    };
    let page = arguments.get(1).and_then(|n| n.parse::<usize>().ok());
    let mut from = Place {
        part: page.unwrap_or(1).saturating_sub(1),
        at: 0,
    };
    loop {
        match read(data.clone(), from, 24_000) {
            Ok(piece) => {
                println!("{}", piece.text);
                eprintln!("{:?} {} {:?}", piece.parts, piece.count, piece.seen);
                match piece.next {
                    Some(next) => from = next,
                    None => return ExitCode::SUCCESS,
                }
            }
            Err(e) => {
                eprintln!("{e:?}");
                return ExitCode::from(3);
            }
        }
    }
}

//! On a server, mail servers are addresses that strangers typed: they must
//! not lead back into its own network, fill its memory or end its process.

use std::io::{BufRead as _, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use envelope_imap::{Client, Config, Error, Security};
use envelope_net::testing::{Trap, exempt, stopped_by_guard};
use envelope_net::{Owner, Reach, set_reach};

#[tokio::test]
async fn never_into_the_servers_own_network() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    for host in [
        "127.0.0.1",
        "::1",
        "::ffff:127.0.0.1",
        "0.0.0.0",
        "localhost",
        "localhost.",
    ] {
        for security in [Security::Tls, Security::StartTls, Security::None] {
            for careless in [false, true] {
                let mut config = Config::new(host, trap.port(), security);
                config.accept_invalid_certs = careless;
                let error = Client::connect(&config).await.unwrap_err();
                assert!(stopped_by_guard(&error), "{host}: {error:?}");
            }
        }
    }
    trap.assert_untouched();
}

/// A server that greets, and then does this for every command.
fn server(
    answer: impl Fn(&mut TcpStream, &str) -> std::io::Result<()> + Send + Sync + 'static,
) -> Config {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    exempt(addr);
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, answer) = (stream.unwrap(), answer.clone());
            std::thread::spawn(move || {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                // The client hangs up in the middle of most answers.
                let _ = stream.write_all(b"* OK [CAPABILITY IMAP4rev1] hello\r\n");
                while let Some(Ok(line)) = lines.next() {
                    let tag = line.split(' ').next().unwrap_or_default();
                    if answer(&mut stream, tag).is_err() {
                        break;
                    }
                }
            });
        }
    });
    Config::new("127.0.0.1", addr.port(), Security::None)
}

#[tokio::test]
async fn answers_without_end_are_refused() {
    set_reach(Reach::Public);
    type Answer = fn(&mut TcpStream, &str) -> std::io::Result<()>;
    let answers: [(&str, Answer); 7] = [
        ("a literal larger than any memory", |io, _| {
            io.write_all(b"* 1 FETCH (UID 1 BODY[] {999999999999}\r\nx")
        }),
        ("a literal whose size does not fit a number", |io, _| {
            io.write_all(b"* 1 FETCH (UID 1 BODY[] {99999999999999999999999}\r\nx")?;
            io.write_all(&[b'x'; 1 << 20].repeat(300))
        }),
        ("a line without end", |io, _| {
            let piece = vec![b'x'; 1 << 20];
            loop {
                io.write_all(&piece)?;
            }
        }),
        ("lines without end", |io, _| {
            let piece = b"* 1 EXISTS\r\n".repeat(10_000);
            loop {
                io.write_all(&piece)?;
            }
        }),
        ("words without end", |io, _| {
            let flags = "a ".repeat(500_000);
            loop {
                write!(io, "* 1 FETCH (UID 1 FLAGS ({flags}b))\r\n")?;
            }
        }),
        ("numbers without end", |io, _| {
            let uids = "1,".repeat(5_000_000);
            loop {
                write!(io, "* VANISHED (EARLIER) {uids}1\r\n")?;
            }
        }),
        ("literals without end", |io, _| {
            let mut piece = b"* 1 FETCH (UID 1 BODY[] {1048576}\r\n".to_vec();
            piece.resize(piece.len() + (1 << 20), b'x');
            piece.extend(b")\r\n");
            loop {
                io.write_all(&piece)?;
            }
        }),
    ];
    for (what, answer) in answers {
        let mut client = Client::connect(&server(answer)).await.unwrap();
        let begun = Instant::now();
        let error = client.uid_fetch("1", "UID BODY.PEEK[]").await.unwrap_err();
        assert!(matches!(error, Error::TooLarge), "{what}: {error:?}");
        assert!(begun.elapsed() < Duration::from_secs(20), "{what}");
    }
}

/// Every message of a large folder can change at once: "mark all as read".
#[tokio::test]
async fn a_large_folder_can_change_as_a_whole() {
    set_reach(Reach::Public);
    // As they came, not even 400,000 of these would be let in.
    const MESSAGES: u32 = 500_000;
    let config = server(|io, tag| {
        let mut io = std::io::BufWriter::new(io);
        for n in 1..=MESSAGES {
            let flags = ["\\Seen", "\\Seen \\Answered"][n as usize % 2];
            let uid = 2 * n;
            write!(
                io,
                "* {n} FETCH (UID {uid} FLAGS ({flags}) MODSEQ (98765432))\r\n"
            )?;
        }
        write!(io, "{tag} OK done\r\n")?;
        io.flush()
    });
    let mut client = Client::connect(&config).await.unwrap();
    let changes = client.uid_fetch_flags("1:*", "UID FLAGS", Some(1)).await;
    let changes = changes.unwrap();
    assert_eq!(changes.messages.len(), MESSAGES as usize);
    assert_eq!(changes.messages.last().unwrap().0, 2 * MESSAGES);
    assert_eq!(changes.sets.len(), 2);
}

/// What is not kept counts too, or the answer would never have to end.
#[tokio::test]
async fn flags_come_to_an_end() {
    set_reach(Reach::Public);
    type Answer = fn(&mut TcpStream, &str) -> std::io::Result<()>;
    let answers: [(&str, Answer); 2] = [
        ("always the same", |io, _| {
            let mut piece = b"* 1 FETCH (UID 1 FLAGS () BODY[] {1048576}\r\n".to_vec();
            piece.resize(piece.len() + (1 << 20), b'x');
            piece.extend(b")\r\n");
            loop {
                io.write_all(&piece)?;
            }
        }),
        ("always others", |io, _| {
            let words = "a ".repeat(5000);
            for n in 1.. {
                write!(io, "* {n} FETCH (UID {n} FLAGS ({words}{n}))\r\n")?;
            }
            Ok(())
        }),
    ];
    for (what, answer) in answers {
        let mut client = Client::connect(&server(answer)).await.unwrap();
        let error = client.uid_fetch_flags("1:*", "UID FLAGS", None).await;
        let error = error.unwrap_err();
        assert!(matches!(error, Error::TooLarge), "{what}: {error:?}");
    }
}

/// The parser goes down by calling itself, and running out of stack ends the
/// process.
#[tokio::test]
async fn deep_answers_are_passed_over() {
    set_reach(Reach::Public);
    let structure = |depth: usize| {
        let part = r#"("TEXT" "PLAIN" NIL NIL NIL "7BIT" 1 1)"#;
        let end = r#" "MIXED")"#.repeat(depth);
        format!("BODYSTRUCTURE {}{part}{end}", "(".repeat(depth))
    };
    let deep = structure(100_000);
    let len = deep.len() + 2;
    let messages = [
        structure(3),
        deep.clone(),
        structure(100),
        // Where only the parser finds it: it skips what it does not know up
        // to the next parenthesis or space, in quotes and literals too.
        format!("X (\"a\\\") {deep}\")"),
        format!("X \"\\a {deep}\""),
        format!("X ({{{len}}}\r\n) {deep})"),
        format!("X a{{{len}}}\r\nb {deep}"),
        format!("X {{{len}+}}\r\nb {deep}"),
        // Each of these takes up a kilobyte.
        "X 1 ".repeat(1_000_000) + "X 1",
        structure(1),
    ];
    let answer: String = (1..)
        .zip(&messages)
        .map(|(uid, message)| format!("* {uid} FETCH (UID {uid} {message})\r\n"))
        .collect();
    let answer: &'static str = answer.leak();
    let config = server(move |io, tag| write!(io, "{answer}{tag} OK done\r\n"));
    let mut client = Client::connect(&config).await.unwrap();
    let items = client.uid_fetch("1:*", "UID BODYSTRUCTURE").await.unwrap();
    let uids: Vec<_> = items.iter().filter_map(|item| item.uid).collect();
    assert_eq!(uids, [1, 3, 10]);
}

/// A few bytes that name more messages than there is memory for.
#[tokio::test]
async fn ranges_are_not_taken_at_their_word() {
    set_reach(Reach::Public);
    let config = server(|io, tag| {
        let ranges = vec!["1:4999999"; 2000].join(",");
        write!(io, "* VANISHED (EARLIER) {ranges}\r\n{tag} OK done\r\n")
    });
    let mut client = Client::connect(&config).await.unwrap();
    let changes = client.uid_fetch_flags("1:*", "FLAGS", Some(1)).await;
    assert_eq!(changes.unwrap().vanished.len(), 2000);
}

/// The same in the answer to a move, many times over.
#[tokio::test]
async fn copied_uids_are_no_more_than_were_asked_for() {
    set_reach(Reach::Public);
    let config = server(|io, tag| {
        for _ in 0..10_000 {
            write!(io, "* OK [COPYUID 1 2:4294967295 1:4294967294] a\r\n")?;
        }
        write!(io, "{tag} OK done\r\n")
    });
    let mut client = Client::connect(&config).await.unwrap();
    let pairs = client.uid_copy(&[2, 3, 7], "Archive").await.unwrap();
    assert_eq!(pairs, [(2, 1), (3, 2), (4, 3)]);
}

/// The most memory this process ever took, in megabytes.
fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
    let kib = line.and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok());
    kib.unwrap_or_default() / 1024
}

/// Any line of a server can name UIDs, before anybody has signed in.
#[test]
fn a_greeting_does_not_fill_the_memory() {
    envelope_net::testing::run_alone("greeted_with_many_uids", &[]);
}

#[tokio::test]
#[ignore = "run by a_greeting_does_not_fill_the_memory, which has the memory for itself"]
async fn greeted_with_many_uids() {
    set_reach(Reach::Public);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    exempt(addr);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let ranges = vec!["1:999999"; 1000].join(",");
            let greeting = format!("* OK [COPYUID 1 {ranges} {ranges}] hello\r\n");
            assert!(greeting.len() < 20_000);
            let _ = stream.unwrap().write_all(greeting.as_bytes());
        }
    });
    let before = memory();
    let config = Config::new("127.0.0.1", addr.port(), Security::None);
    let _ = Client::connect(&config).await;
    let more = memory() - before;
    assert!(more < 50, "{more} MB for one line");
}

/// A mail server of one's own can hold up many answers at once, each as
/// large as one may be, for ever.
#[test]
fn many_large_answers_do_not_fill_the_memory() {
    envelope_net::testing::run_alone("twelve_accounts_on_a_hostile_server", &[]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "run by many_large_answers_do_not_fill_the_memory, which has the memory for itself"]
async fn twelve_accounts_on_a_hostile_server() {
    set_reach(Reach::Public);
    let hostile = server(|io, _| {
        // Announced is what one may have; then it sends most of it, and a
        // byte now and then.
        write!(io, "* 1 FETCH (UID 1 BODY[] {{62000000}}\r\n")?;
        let piece = [b'x'; 1 << 16];
        for _ in 0..900 {
            io.write_all(&piece)?;
        }
        loop {
            io.write_all(b"x")?;
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    let honest = server(|io, tag| {
        let text = "x".repeat(3_000_000);
        write!(
            io,
            "* 1 FETCH (UID 1 BODY[] {{{}}}\r\n{text})\r\n",
            text.len()
        )?;
        write!(io, "{tag} OK done\r\n")
    });
    let before = memory();
    let one = Owner::new();
    for _ in 0..12 {
        let config = hostile.clone();
        tokio::spawn(one.clone().run(async move {
            let mut client = Client::connect(&config).await.unwrap();
            client.uid_fetch("1", "BODY[]").await.unwrap();
        }));
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    let more = memory() - before;
    assert!((50..100).contains(&more), "{more} MB for twelve answers");

    // Whoever else has mail to read is not kept waiting.
    let read = Owner::new().run(async {
        let mut client = Client::connect(&honest).await.unwrap();
        client.uid_fetch("1", "BODY[]").await.unwrap()
    });
    let read = tokio::time::timeout(Duration::from_secs(5), read);
    let body = read.await.unwrap()[0].body.clone().unwrap();
    assert_eq!(body.len(), 3_000_000);
}

/// Only messages and lists of them can be large.
#[tokio::test]
async fn other_answers_are_small() {
    set_reach(Reach::Public);
    let config = server(|io, _| write!(io, "* LIST () \"/\" {{40000000}}\r\n"));
    let mut client = Client::connect(&config).await.unwrap();
    let error = client.list(false).await.unwrap_err();
    assert!(matches!(error, Error::TooLarge), "{error:?}");
    assert!(client.is_broken());
}

/// Whoever waited for an answer may be gone before it ends. The rest of it is
/// not the answer to the next question.
#[tokio::test]
async fn an_answer_given_up_is_nobody_elses() {
    set_reach(Reach::Public);
    let config = server(|io, tag| {
        write!(io, "* 1 FETCH (UID 5 BODY[] {{5}}\r\nfirst)\r\n")?;
        std::thread::sleep(Duration::from_millis(300));
        write!(io, "* 1 FETCH (UID 5 FLAGS ())\r\n{tag} OK done\r\n")
    });
    let mut client = Client::connect(&config).await.unwrap();
    client.noop().await.unwrap();
    assert!(!client.is_broken());
    let given_up = client.uid_fetch("5", "BODY[]");
    let wait = tokio::time::timeout(Duration::from_millis(100), given_up);
    assert!(wait.await.is_err());
    assert!(client.is_broken());
    let error = client.uid_fetch("6", "BODY[]").await.unwrap_err();
    assert!(error.is_transient(), "{error:?}");
}

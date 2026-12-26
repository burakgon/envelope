//! Many encrypted databases that open at once, as the first thing a process does: a server that
//! starts while everybody's devices connect again. In a file of its own, because only the first
//! databases of a process can show it.
#![cfg(feature = "cipher")]

use std::sync::Barrier;

use envelope_core::db::Db;
use envelope_core::{DbKey, DbOptions};

#[test]
fn many_databases_open_at_once_as_the_first_thing() {
    let dir = std::env::temp_dir().join(format!("envelope-start-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let together = Barrier::new(16);
    std::thread::scope(|threads| {
        for n in 0..16u8 {
            let (dir, together) = (&dir, &together);
            threads.spawn(move || {
                let options = DbOptions::hosted(DbKey::new([n; 32]));
                together.wait();
                let db = Db::open_with(&dir.join(format!("{n}.db")), &options);
                db.expect("opens").close();
            });
        }
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

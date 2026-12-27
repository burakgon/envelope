//! The same tests in Aurora DSQL, and what only shows there.

use std::time::Instant;

use sqlx::{AssertSqlSafe, Connection};
use tokio::sync::{Mutex, MutexGuard};

use super::oauth::{let_in, publish_agent, refresh, tokens};
use super::passkeys::{sign_in, sign_up};
use super::{World, world};
use crate::store::{Store, ask, transaction};

const SCHEMA: &str = "accounts_test";

pub type Turn = MutexGuard<'static, ()>;

/// Our schema in the cluster that the tests are told of.
pub fn address() -> Option<String> {
    let endpoint = std::env::var("ENVELOPE_TEST_DSQL").ok()?;
    (!endpoint.is_empty()).then(|| format!("dsql://{endpoint}/{SCHEMA}"))
}

pub fn on_dsql() -> bool {
    address().is_some()
}

/// How often to try what depends on who comes first. Over a network once takes
/// long, and there is more chance in it.
pub fn rounds(many: u64) -> u64 {
    if on_dsql() { many.min(4) } else { many }
}

pub async fn turn() -> Turn {
    static TURN: Mutex<()> = Mutex::const_new(());
    TURN.lock().await
}

pub async fn tables(store: &Store) -> Vec<String> {
    ask!(store, db => sqlx::query_scalar(
        "SELECT tablename::text FROM pg_tables WHERE schemaname = current_schema()",
    )
    .fetch_all(db))
    .unwrap()
}

/// Nobody is left from the test before.
pub async fn empty(store: &Store) {
    for table in tables(store).await {
        // Those say what the schema is and what the servers have in common.
        if !["envelope_schema", "in_common"].contains(&table.as_str()) {
            let all = format!("DELETE FROM {table}");
            ask!(store, db => sqlx::raw_sql(AssertSqlSafe(all.as_str())).execute(db)).unwrap();
        }
    }
}

/// That others were in the way is said in the ways the store knows, and it
/// goes on.
#[tokio::test]
async fn conflicts_are_told_as_the_store_expects() {
    if !on_dsql() {
        return;
    }
    let world = world!();
    let store = &world.accounts.store;
    let ada = world.person("Ada").await.id().await;
    let write = format!("UPDATE people SET name = 'Eva' WHERE id = '{ada}'");
    let told = |e: sqlx::Error| {
        let e = e.into_database_error().unwrap();
        eprintln!("{:?} {}", e.code(), e.message());
        (e.code().unwrap().into_owned(), e.message().to_owned())
    };

    // Two that write the same.
    let (mut one, mut other) = (store.begin().await.unwrap(), store.begin().await.unwrap());
    for tx in [&mut one, &mut other] {
        let write = AssertSqlSafe(write.as_str());
        sqlx::raw_sql(write).execute(&mut **tx).await.unwrap();
    }
    one.commit().await.unwrap();
    let (code, message) = told(other.commit().await.unwrap_err());
    assert_eq!(code, "40001");
    assert!(message.contains("OC000"), "{message}");

    // One that writes while somebody changes the schema.
    let mut one = store.begin().await.unwrap();
    let first = sqlx::raw_sql(AssertSqlSafe(write.as_str())).execute(&mut *one);
    first.await.unwrap();
    world.sql("CREATE TABLE beside (id int PRIMARY KEY)").await;
    let done = async {
        sqlx::query("UPDATE people SET turn = 1")
            .execute(&mut *one)
            .await?;
        one.commit().await
    };
    match done.await {
        Ok(()) => eprintln!("a new table beside does not matter"),
        Err(e) => assert_eq!(told(e).0, "40001"),
    }

    // The same by the store's own means.
    let mut tries = 0;
    transaction!(store, tx => {
        tries += 1;
        sqlx::raw_sql(AssertSqlSafe(write.as_str())).execute(&mut *tx).await?;
        if tries == 1 {
            world.sql("UPDATE people SET name = 'Ada'").await;
        }
    })
    .unwrap();
    assert_eq!(tries, 2);
    world.sql("DROP TABLE beside").await;
    assert_eq!(world.count("people WHERE name = 'Eva'").await, 1);
}

/// Does something a few times and says how long it took, and the last time in
/// what steps.
async fn cost<T>(world: &World, what: &str, mut doing: impl AsyncFnMut() -> T) -> T {
    let mut took = Vec::new();
    loop {
        let before = world.statements().len();
        let started = Instant::now();
        let done = doing().await;
        took.push(started.elapsed().as_secs_f64() * 1000.0);
        if took.len() < 7 {
            continue;
        }
        let first = took[0];
        took.sort_by(f64::total_cmp);
        let statements = &world.statements()[before..];
        eprintln!(
            "{what}: {} statements, {:.0} ms, the first time {first:.0} ms",
            statements.len(),
            took[took.len() / 2],
        );
        for statement in statements {
            eprintln!("    {statement}");
        }
        return done;
    }
}

#[tokio::test]
#[ignore = "only prints what things cost: --ignored --nocapture what_things_cost"]
async fn what_things_cost() {
    let world = world!();
    publish_agent(&world).await;
    let store = &world.accounts.store;
    {
        let mut db = store.pool().acquire().await.unwrap();
        cost(&world, "there and back", async || db.ping().await.unwrap()).await;
        cost(&world, "nothing", async || {
            sqlx::raw_sql("SELECT 1").execute(&mut *db).await.unwrap()
        })
        .await;
    }
    cost(&world, "a passkey signs up", async || {
        sign_up(&world.browser(), "Ada").await
    })
    .await;
    let ada = world.browser();
    let (mut key, _) = sign_up(&ada, "Ada").await;
    cost(&world, "a passkey signs in", async || {
        sign_in(&world.browser(), &mut key).await.ok()
    })
    .await;
    cost(&world, "who a browser is", async || {
        world.accounts.known.forget_recent().await;
        ada.who().await.unwrap()
    })
    .await;
    cost(&world, "the start of the web app", async || {
        world.accounts.known.forget_recent().await;
        ada.get("/api/session").await.ok()
    })
    .await;
    cost(&world, "an agent is let in", async || let_in(&ada).await).await;
    let mut given = let_in(&ada).await;
    world.who(&given.access).await.unwrap();
    cost(&world, "who an agent is", async || {
        world.accounts.known.forget_recent().await;
        world.who(&given.access).await.unwrap()
    })
    .await;
    cost(
        &world,
        "a refresh and the first use of its token",
        async || {
            given = tokens(refresh(&world, &given.refresh).await);
            world.who(&given.access).await.unwrap()
        },
    )
    .await;
}

/// Takes the schema of the tests away.
#[tokio::test]
#[ignore = "the last thing to do in Aurora DSQL"]
async fn nothing_is_left() {
    if !on_dsql() {
        return;
    }
    let world = world!();
    for table in tables(&world.accounts.store).await {
        world.sql(&format!("DROP TABLE {table}")).await;
    }
    world.sql(&format!("DROP SCHEMA {SCHEMA}")).await;
}

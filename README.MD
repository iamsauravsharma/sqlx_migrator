# SQLX migrator

Write your database migrations in Rust, run them with [SQLx][sqlx_link].

|                    License                     |              Crates Version               |                 Docs                 |
| :--------------------------------------------: | :---------------------------------------: | :----------------------------------: |
| [![License: MIT][license_badge]][license_link] | [![Crate][cratesio_badge]][cratesio_link] | [![Docs][docsrs_badge]][docsrs_link] |

Works with PostgreSQL, SQLite and MySQL.

## Features

- Write migrations as Rust code, as SQL strings or as `.sql` files.
- Set the order of migrations with parents, `replaces` and `run_before`.
- Built-in command line: `apply`, `revert`, `redo`, `list`, `repair`, `prune`
  and more.
- Locks so two processes don't migrate at the same time.
- Keeps track of failed migrations.
- Hooks that run before and after migrations.
- Move over from another migration tool without running old migrations again.

## Installation

Turn on the feature for your database: `postgres`, `mysql` or `sqlite`. Add
`json` if you want JSON output from the command line.

```toml
sqlx_migrator = { version = "0.21.0", features = ["postgres"] }
```

## Quick start

```rust
use sqlx_migrator::migrator::{Migrator, Plan};
use sqlx_migrator::vec_box;

struct CreateSample;

// each operation is a pair of SQL strings: one to apply, one to undo
// (implement `Operation` to write it in Rust instead)
sqlx_migrator::postgres_migration!(
    CreateSample,
    "main",
    "create_sample",
    vec_box![],
    vec_box![(
        "CREATE TABLE sample (id INTEGER PRIMARY KEY, name TEXT)",
        "DROP TABLE sample"
    )]
);

#[tokio::main]
async fn main() {
    let pool = sqlx::PgPool::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();

    let mut migrator = Migrator::default();
    migrator.add_migration(Box::new(CreateSample)).unwrap();
    migrator.run(&mut *conn, &Plan::apply_all()).await.unwrap();
}
```

## Documentation

The [crate docs][docsrs_link] have the full guide, plus details on locking, the
command line, hooks and moving from other tools.

[sqlx_link]: https://github.com/launchbadge/sqlx
[license_badge]: https://img.shields.io/github/license/iamsauravsharma/sqlx_migrator.svg?style=for-the-badge
[license_link]: LICENSE
[cratesio_badge]: https://img.shields.io/crates/v/sqlx_migrator.svg?style=for-the-badge
[cratesio_link]: https://crates.io/crates/sqlx_migrator
[docsrs_badge]: https://img.shields.io/docsrs/sqlx_migrator/latest?style=for-the-badge
[docsrs_link]: https://docs.rs/sqlx_migrator

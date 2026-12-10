//! Tests against every supported database.
//!
//! The scenarios live in `common`, and each database runs them through its own
//! small `Harness`. `SQLite` tests always run. Postgres and MySQL tests are
//! marked `#[ignore]`. CI runs them with `cargo test --test backend --
//! --include-ignored` once `POSTGRES_DATABASE_URL` and `MYSQL_DATABASE_URL`
//! point at databases.
#![cfg(test)]
#![cfg(any(feature = "postgres", feature = "mysql", feature = "sqlite"))]

mod common;

#[cfg(feature = "mysql")]
mod mysql;
#[cfg(feature = "postgres")]
mod postgres;
#[cfg(feature = "sqlite")]
mod sqlite;

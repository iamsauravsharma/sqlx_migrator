//! Internal migrations: how the migrator creates and changes its own tables.
//!
//! Each database has an ordered list of `(name, sql)` steps. The meta table
//! saves the names that already ran, so only new steps run. A saved name that
//! this version doesn't know is an error.
//!
//! Never edit a step, only add new ones at the end. The first step is safe to
//! run again; later ones run exactly once.

use std::collections::HashSet;

use sqlx::Database;

use super::dialect::SupportedDatabase;
use crate::error::Error;

/// Internal migrations of one database, with the table names filled in
#[derive(Debug, Clone)]
pub(crate) struct InternalMigrations {
    create_meta_table: String,
    fetch_applied: String,
    insert_applied: String,
    steps: Vec<(&'static str, String)>,
}

impl InternalMigrations {
    /// `insert_applied` saves a name (bound as a parameter), `fetch_applied`
    /// reads the saved names, and `steps` is the ordered `(name, sql)` list
    #[cfg(any(feature = "postgres", feature = "mysql", feature = "sqlite"))]
    pub(crate) fn new(
        create_meta_table: String,
        fetch_applied: String,
        insert_applied: String,
        steps: Vec<(&'static str, String)>,
    ) -> Self {
        Self {
            create_meta_table,
            fetch_applied,
            insert_applied,
            steps,
        }
    }

    /// The steps in order, as `(name, sql)`
    #[cfg(all(test, feature = "sqlite"))]
    pub(crate) fn steps(&self) -> &[(&'static str, String)] {
        &self.steps
    }

    /// Step names in order
    pub(crate) fn names(&self) -> Vec<&'static str> {
        self.steps.iter().map(|(name, _)| *name).collect()
    }
}

/// Creates the meta table if it is missing, then runs and saves each step
/// that hasn't run yet.
pub(crate) async fn ensure_tables<DB>(
    connection: &mut DB::Connection,
    internal: &InternalMigrations,
) -> Result<(), Error>
where
    DB: Database + SupportedDatabase,
{
    DB::execute(connection, &internal.create_meta_table).await?;

    let applied: HashSet<String> = fetch_applied::<DB>(connection, internal)
        .await?
        .into_iter()
        .collect();
    let pending = internal
        .steps
        .iter()
        .filter(|(name, _)| !applied.contains(*name));

    for (name, sql) in pending {
        tracing::info!(name, "running internal migration");
        DB::execute(connection, sql).await?;
        DB::execute_bound(connection, &internal.insert_applied, &[name]).await?;
    }
    Ok(())
}

/// Saved step names, sorted by name.
///
/// # Errors
/// If a saved name is unknown, which means a newer version of the crate
/// changed the table
pub(crate) async fn fetch_applied<DB>(
    connection: &mut DB::Connection,
    internal: &InternalMigrations,
) -> Result<Vec<String>, Error>
where
    DB: Database + SupportedDatabase,
{
    let mut applied = DB::fetch_text(connection, &internal.fetch_applied).await?;
    applied.sort();

    let known = internal.names();
    let unknown = applied.iter().find(|name| !known.contains(&name.as_str()));
    match unknown {
        Some(name) => Err(Error::UnknownInternalMigration { name: name.clone() }),
        None => Ok(applied),
    }
}

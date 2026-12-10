//! `list` subcommand
use std::collections::HashSet;
use std::io::Write as _;

use clap::Parser;
#[cfg(feature = "json")]
use serde::Serialize;
use sqlx::Database;
use time::{OffsetDateTime, UtcOffset};

use super::output::{OutputFormat, render_table};
use crate::error::Error;
use crate::migration::AppliedMigrationSqlRow;
use crate::migrator::{Migrator, Plan, SupportedDatabase};

/// Status of a migration in the `list` output
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "json", derive(Serialize), serde(rename_all = "lowercase"))]
pub(super) enum ListStatus {
    /// Applied, and saved in the migration table
    Applied,
    /// Started but never finished, so the database may be only partly
    /// changed. Fix it by hand, then run the `repair` command
    Failed,
    /// In your code, but not applied yet
    Pending,
    /// In your code, but won't be applied because another migration replaces
    /// it
    Replaced,
    /// In the migration table, but no longer in your code. Remove it with the
    /// `prune` command
    Unknown,
}

impl ListStatus {
    fn symbol(self) -> &'static str {
        match self {
            ListStatus::Applied => "\u{2713}",
            ListStatus::Failed => "!",
            ListStatus::Pending => "\u{2717}",
            ListStatus::Replaced => "\u{2194}",
            ListStatus::Unknown => "?",
        }
    }
}

/// One row of the `list` output
#[cfg_attr(feature = "json", derive(Serialize))]
pub(super) struct ListEntry<'a> {
    pub(super) id: Option<i32>,
    pub(super) app: &'a str,
    pub(super) name: &'a str,
    pub(super) status: ListStatus,
    pub(super) applied_time: Option<String>,
    pub(super) execution_time_ns: Option<i64>,
    pub(super) batch: Option<i32>,
}

/// Build the rows for `list`: every migration in your code, in the order they
/// apply, then the applied rows that are no longer in your code.
pub(super) fn list_entries<'a, DB>(
    migrator: &'a Migrator<DB>,
    applied_migrations: &'a [AppliedMigrationSqlRow],
) -> Result<Vec<ListEntry<'a>>, Error>
where
    DB: SupportedDatabase,
{
    let status_list = migrator.status(applied_migrations)?;
    let apply_plan_keys = if status_list.is_empty() {
        HashSet::new()
    } else {
        migrator
            .generate_migration_plan(Some(&Plan::apply_all()), applied_migrations)?
            .iter()
            .map(|migration| (migration.app(), migration.name()))
            .collect::<HashSet<_>>()
    };
    let known_keys = status_list
        .iter()
        .map(|(migration, _)| (migration.app(), migration.name()))
        .collect::<HashSet<_>>();
    let mut entries = status_list
        .iter()
        .map(|(migration, applied)| {
            let key = (migration.app(), migration.name());
            match applied {
                Some(row) => {
                    ListEntry {
                        id: Some(row.id()),
                        app: migration.app(),
                        name: migration.name(),
                        status: if row.success() {
                            ListStatus::Applied
                        } else {
                            ListStatus::Failed
                        },
                        applied_time: Some(format_time(row.applied_time())),
                        execution_time_ns: Some(row.execution_time_ns()),
                        batch: Some(row.batch()),
                    }
                }
                None => {
                    ListEntry {
                        id: None,
                        app: migration.app(),
                        name: migration.name(),
                        status: if apply_plan_keys.contains(&key) {
                            ListStatus::Pending
                        } else {
                            ListStatus::Replaced
                        },
                        applied_time: None,
                        execution_time_ns: None,
                        batch: None,
                    }
                }
            }
        })
        .collect::<Vec<_>>();
    // applied migrations that are no longer in the code (for example, removed
    // from the codebase), so the mismatch shows up in the list
    entries.extend(
        applied_migrations
            .iter()
            .filter(|row| !known_keys.contains(&(row.app(), row.name())))
            .map(|row| {
                ListEntry {
                    id: Some(row.id()),
                    app: row.app(),
                    name: row.name(),
                    status: ListStatus::Unknown,
                    applied_time: Some(format_time(row.applied_time())),
                    execution_time_ns: Some(row.execution_time_ns()),
                    batch: Some(row.batch()),
                }
            }),
    );
    Ok(entries)
}

/// Format the applied time in UTC as `YYYY-MM-DD HH:MM:SS`
fn format_time(applied_time: OffsetDateTime) -> String {
    applied_time
        .to_offset(UtcOffset::UTC)
        .format(time::macros::format_description!(
            version = 2,
            "[year]-[month]-[day] [hour]:[minute]:[second]"
        ))
        .unwrap_or_default()
}

/// Turn nanoseconds into milliseconds with three decimals, for example
/// `1.234` for 1234567 nanoseconds
pub(super) fn milliseconds(nanoseconds: i64) -> String {
    format!(
        "{}.{:03}",
        nanoseconds / 1_000_000,
        nanoseconds % 1_000_000 / 1_000
    )
}

/// Print the `list` rows in the chosen format
#[cfg_attr(
    not(feature = "json"),
    expect(
        clippy::unnecessary_wraps,
        reason = "only JSON serialization can fail; keep one signature"
    )
)]
pub(super) fn render_list(
    entries: &[ListEntry<'_>],
    format: OutputFormat,
) -> Result<String, Error> {
    match format {
        #[cfg(feature = "json")]
        OutputFormat::Json => Ok(serde_json::to_string_pretty(entries)?),
        OutputFormat::Table => {
            let rows = entries
                .iter()
                .map(|entry| {
                    vec![
                        entry
                            .id
                            .map_or_else(|| "N/A".to_string(), |id| id.to_string()),
                        entry.app.to_string(),
                        entry.name.to_string(),
                        entry.status.symbol().to_string(),
                        entry
                            .applied_time
                            .clone()
                            .unwrap_or_else(|| "N/A".to_string()),
                        entry
                            .batch
                            .map_or_else(|| "N/A".to_string(), |batch| batch.to_string()),
                        entry
                            .execution_time_ns
                            .map_or_else(|| "N/A".to_string(), milliseconds),
                    ]
                })
                .collect::<Vec<_>>();
            Ok(render_table(
                &[
                    "ID",
                    "App",
                    "Name",
                    "Status",
                    "Applied time",
                    "Batch",
                    "Time (ms)",
                ],
                &rows,
            ))
        }
    }
}

#[derive(Parser, Debug)]
pub(super) struct List {
    /// How to print the list
    #[arg(long, value_enum, default_value_t)]
    pub(super) format: OutputFormat,
}

impl List {
    pub(super) async fn run<DB>(
        &self,
        connection: &mut <DB as Database>::Connection,
        migrator: &Migrator<DB>,
    ) -> Result<(), Error>
    where
        DB: SupportedDatabase,
    {
        let mut stdout = std::io::stdout();
        let applied_migrations = migrator.fetch_applied_migration_from_db(connection).await?;
        let entries = list_entries(migrator, &applied_migrations)?;
        writeln!(stdout, "{}", render_list(&entries, self.format)?)?;
        Ok(())
    }
}

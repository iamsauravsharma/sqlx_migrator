//! `revert` subcommand
use std::io::Write as _;

use clap::Parser;
use sqlx::Database;

use super::output::{OutputFormat, confirm, render_plan};
use crate::error::Error;
use crate::migrator::{Migrator, Plan, SupportedDatabase};

#[derive(Parser, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is an independent cli flag"
)]
pub(super) struct Revert {
    /// Undo every migration. Can't be used with --app
    #[arg(long, conflicts_with = "app")]
    all: bool,
    /// Undo migrations until this app is fully undone. With --migration, stop
    /// at that migration instead
    #[arg(long)]
    app: Option<String>,
    /// Undo only this many migrations. Can't be used with --all or --app
    #[arg(long, conflicts_with_all = ["all", "app"])]
    count: Option<usize>,
    /// Undo the migrations applied by the last run (the last batch). Can't be
    /// used with --all, --app or --count
    #[arg(long, conflicts_with_all = ["all", "app", "count"])]
    last_batch: bool,
    /// Mark migrations as reverted without running them
    #[arg(long)]
    fake: bool,
    /// Run everything in one transaction, so either all migrations are undone
    /// or none are. Every migration must be atomic
    #[arg(long, conflicts_with_all = ["plan"])]
    grouped: bool,
    /// Don't ask for confirmation
    #[arg(long)]
    force: bool,
    /// Output format of the plan. Needs --plan
    #[arg(long, value_enum, default_value_t, requires = "plan")]
    format: OutputFormat,
    /// Undo migrations up to and including this migration. Needs --app
    #[arg(long, requires = "app")]
    migration: Option<String>,
    /// Show which migrations would be undone, without undoing them
    #[arg(long, conflicts_with_all = ["fake", "force"])]
    plan: bool,
}

impl Revert {
    pub(super) async fn run<DB>(
        &self,
        connection: &mut <DB as Database>::Connection,
        migrator: &Migrator<DB>,
    ) -> Result<(), Error>
    where
        DB: SupportedDatabase,
    {
        let mut stdout = std::io::stdout();
        let mut revert_last = false;
        let plan = if let Some(count) = self.count {
            Plan::revert_count(count)
        } else if let Some(app) = &self.app {
            Plan::revert_name(app, self.migration.as_deref())
        } else if self.all {
            Plan::revert_all()
        } else if self.last_batch {
            Plan::revert_last_batch()
        } else {
            revert_last = true;
            Plan::revert_count(1)
        }
        .fake(self.fake)
        .grouped(self.grouped);
        let applied_rows = migrator.fetch_applied_migration_from_db(connection).await?;
        // undoing the last migration when nothing is applied is fine, but a
        // --count larger than what is applied is an error
        let nothing_applied = revert_last
            && migrator
                .generate_migration_plan(Some(&Plan::revert_all()), &applied_rows)?
                .is_empty();
        let revert_migrations = if nothing_applied {
            vec![]
        } else {
            migrator.generate_migration_plan(Some(&plan), &applied_rows)?
        };
        if self.plan {
            writeln!(
                stdout,
                "{}",
                render_plan(
                    revert_migrations.iter().map(AsRef::as_ref),
                    self.format,
                    "No migration exists for reverting"
                )?
            )?;
            return Ok(());
        }
        if revert_migrations.is_empty() {
            writeln!(stdout, "No migration exists for reverting")?;
            return Ok(());
        }
        let items = revert_migrations
            .iter()
            .map(|m| (m.app(), m.name()))
            .collect::<Vec<_>>();
        if !self.force
            && !self.fake
            && !items.is_empty()
            && !confirm(
                &format!("Do you want to revert {} migrations?", items.len()),
                &items,
            )?
        {
            writeln!(stdout, "Aborted reverting migrations")?;
            return Ok(());
        }
        let report = migrator.run(connection, &plan).await?;
        writeln!(
            stdout,
            "Successfully reverted {} migrations according to plan in {}ms",
            report.len(),
            report.total_elapsed().as_millis()
        )?;
        Ok(())
    }
}

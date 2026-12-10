//! `apply` subcommand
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
pub(super) struct Apply {
    /// Apply migrations up to and including this app. With --migration, stop
    /// at that migration instead
    #[arg(long)]
    app: Option<String>,
    /// Fail if any migration still needs to be applied
    #[arg(long, conflicts_with_all = ["count", "fake", "force", "plan"])]
    check: bool,
    /// Apply only this many migrations. Can't be used with --app
    #[arg(long, conflicts_with = "app")]
    count: Option<usize>,
    /// Mark migrations as applied without running them
    #[arg(long)]
    fake: bool,
    /// Run everything in one transaction, so either all migrations are applied
    /// or none are. Every migration must be atomic
    #[arg(long, conflicts_with_all = ["plan", "check"])]
    grouped: bool,
    /// Don't ask for confirmation before applying destructible migrations
    #[arg(long)]
    force: bool,
    /// Output format of the plan. Needs --plan
    #[arg(long, value_enum, default_value_t, requires = "plan")]
    pub(super) format: OutputFormat,
    /// Apply migrations up to and including this migration. Needs --app
    #[arg(long, requires = "app")]
    migration: Option<String>,
    /// Show which migrations would be applied, without applying them
    #[arg(long, conflicts_with_all = ["fake", "force"])]
    pub(super) plan: bool,
}

impl Apply {
    pub(super) async fn run<DB>(
        &self,
        connection: &mut <DB as Database>::Connection,
        migrator: &Migrator<DB>,
    ) -> Result<(), Error>
    where
        DB: SupportedDatabase,
    {
        let mut stdout = std::io::stdout();
        let plan = if let Some(count) = self.count {
            Plan::apply_count(count)
        } else if let Some(app) = &self.app {
            Plan::apply_name(app, self.migration.as_deref())
        } else {
            Plan::apply_all()
        }
        .fake(self.fake)
        .grouped(self.grouped);
        let applied_rows = migrator.fetch_applied_migration_from_db(connection).await?;
        let migrations = migrator.generate_migration_plan(Some(&plan), &applied_rows)?;
        if self.check {
            if !migrations.is_empty() {
                return Err(Error::PendingMigrationPresent);
            }
            writeln!(stdout, "No pending migration to apply")?;
            return Ok(());
        }
        if self.plan {
            writeln!(
                stdout,
                "{}",
                render_plan(
                    migrations.iter().map(AsRef::as_ref),
                    self.format,
                    "No migration exists for applying"
                )?
            )?;
            return Ok(());
        }
        let destructible_migrations = migrations
            .iter()
            .filter(|m| m.operations().iter().any(|o| o.is_destructible()))
            .map(|m| (m.app(), m.name()))
            .collect::<Vec<_>>();
        if !self.force
            && !self.fake
            && !destructible_migrations.is_empty()
            && !confirm(
                &format!(
                    "Do you want to apply {} destructible migrations?",
                    destructible_migrations.len()
                ),
                &destructible_migrations,
            )?
        {
            writeln!(stdout, "Aborted applying migrations")?;
            return Ok(());
        }
        let report = migrator.run(connection, &plan).await?;
        writeln!(
            stdout,
            "Successfully applied {} migrations according to plan in {}ms",
            report.len(),
            report.total_elapsed().as_millis()
        )?;
        Ok(())
    }
}

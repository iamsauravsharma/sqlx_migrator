//! Runs a plan: applies or reverts migrations while the lock is held, and
//! builds the [`RunReport`]

use sqlx::{Connection as _, Database};
use tracing::Instrument as _;

use super::plan::{Plan, PlanType};
use super::{BoxMigration, Migrator, SupportedDatabase};
use crate::error::Error;
use crate::migration::AppliedMigrationSqlRow;

/// One migration that [`Migrator::run`] applied or reverted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    app: String,
    name: String,
    elapsed: std::time::Duration,
}

impl RunRecord {
    /// App name of the migration
    #[must_use]
    pub fn app(&self) -> &str {
        &self.app
    }

    /// Name of the migration
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How long it took to apply or revert the migration, including the
    /// update to the migration table
    #[must_use]
    pub fn elapsed(&self) -> std::time::Duration {
        self.elapsed
    }
}

/// What a [`Migrator::run`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    apply: bool,
    fake: bool,
    records: Vec<RunRecord>,
}

impl RunReport {
    /// `true` if the run applied migrations, `false` if it reverted them
    #[must_use]
    pub fn is_apply(&self) -> bool {
        self.apply
    }

    /// `true` if the run was fake: only the migration table changed and no
    /// operation ran
    #[must_use]
    pub fn is_fake(&self) -> bool {
        self.fake
    }

    /// Migrations that were applied or reverted, in the order they ran
    #[must_use]
    pub fn records(&self) -> &[RunRecord] {
        &self.records
    }

    /// How many migrations were applied or reverted
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// `true` if the run did nothing
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Total time taken by all migrations
    #[must_use]
    pub fn total_elapsed(&self) -> std::time::Duration {
        self.records.iter().map(RunRecord::elapsed).sum()
    }
}

/// Batch number for a new run: one more than the highest batch in the
/// migration table
pub(super) fn next_batch(applied_rows: &[AppliedMigrationSqlRow]) -> i32 {
    applied_rows
        .iter()
        .map(AppliedMigrationSqlRow::batch)
        .max()
        .unwrap_or(0)
        + 1
}

/// Applies one migration and saves it in the migration table.
///
/// A non atomic migration is saved as failed before it runs and marked as
/// successful at the end. If it fails halfway, it stays marked as failed, so it
/// isn't run again on top of the changes it already made.
async fn apply_migration<DB>(
    migrator: &Migrator<DB>,
    connection: &mut <DB as Database>::Connection,
    migration: &BoxMigration<DB>,
    fake: bool,
    batch: i32,
) -> Result<(), Error>
where
    DB: SupportedDatabase,
{
    let start_instant = std::time::Instant::now();
    let operations = migration.operations();
    if migration.is_atomic() {
        let mut transaction = connection.begin().await?;
        if !fake {
            migrator
                .before_migration_hooks(&mut transaction, migration.as_ref(), true)
                .await?;
            for operation in operations {
                operation.up(&mut transaction).await?;
            }
        }
        let execution_time = if fake {
            std::time::Duration::ZERO
        } else {
            start_instant.elapsed()
        };
        migrator
            .add_migration_to_db_table(&mut transaction, migration.as_ref(), execution_time, batch)
            .await?;
        if !fake {
            migrator
                .after_migration_hooks(&mut transaction, migration.as_ref(), true)
                .await?;
        }
        transaction.commit().await?;
    } else if fake {
        migrator
            .add_migration_to_db_table(
                connection,
                migration.as_ref(),
                std::time::Duration::ZERO,
                batch,
            )
            .await?;
    } else {
        migrator
            .before_migration_hooks(connection, migration.as_ref(), true)
            .await?;
        migrator
            .start_migration_in_db_table(connection, migration.as_ref(), batch)
            .await?;
        for operation in operations {
            operation.up(connection).await?;
        }
        migrator
            .finish_migration_in_db_table(connection, migration.as_ref(), start_instant.elapsed())
            .await?;
        migrator
            .after_migration_hooks(connection, migration.as_ref(), true)
            .await?;
    }
    Ok(())
}

/// Reverts one migration and removes it from the migration table
async fn revert_migration<DB>(
    migrator: &Migrator<DB>,
    connection: &mut <DB as Database>::Connection,
    migration: &BoxMigration<DB>,
    fake: bool,
) -> Result<(), Error>
where
    DB: SupportedDatabase,
{
    // undo the operations in reverse, last one first
    let mut operations = migration.operations();
    operations.reverse();

    if migration.is_atomic() {
        let mut transaction = connection.begin().await?;
        if !fake {
            migrator
                .before_migration_hooks(&mut transaction, migration.as_ref(), false)
                .await?;
            for operation in operations {
                operation.down(&mut transaction).await?;
            }
        }
        migrator
            .delete_migration_from_db_table(&mut transaction, migration.as_ref())
            .await?;
        if !fake {
            migrator
                .after_migration_hooks(&mut transaction, migration.as_ref(), false)
                .await?;
        }
        transaction.commit().await?;
    } else {
        if !fake {
            migrator
                .before_migration_hooks(connection, migration.as_ref(), false)
                .await?;
            for operation in operations {
                operation.down(connection).await?;
            }
        }
        migrator
            .delete_migration_from_db_table(connection, migration.as_ref())
            .await?;
        if !fake {
            migrator
                .after_migration_hooks(connection, migration.as_ref(), false)
                .await?;
        }
    }
    Ok(())
}

/// Runs the plan while the lock is held. It is separate from
/// [`Migrator::run`] so the lock is always released, even on errors.
pub(super) async fn run_plan<DB>(
    migrator: &Migrator<DB>,
    connection: &mut <DB as Database>::Connection,
    plan: &Plan,
) -> Result<RunReport, Error>
where
    DB: SupportedDatabase,
{
    let applied_rows = migrator.fetch_applied_migration_from_db(connection).await?;
    if let Some(failed) = applied_rows.iter().find(|row| !row.success()) {
        return Err(Error::FailedMigration {
            app: failed.app().to_string(),
            name: failed.name().to_string(),
        });
    }
    let plan_migrations = migrator.generate_migration_plan(Some(plan), &applied_rows)?;
    // a transaction lock runs the whole plan in one transaction
    if !plan.fake
        && migrator.dialect().lock_strategy().in_transaction()
        && plan_migrations
            .iter()
            .any(|migration| !migration.is_atomic())
    {
        return Err(Error::PlanError {
            message: "the transaction lock runs the plan in one transaction so every migration \
                      must be atomic"
                .to_string(),
        });
    }
    if plan.grouped
        && !plan.fake
        && plan_migrations
            .iter()
            .any(|migration| !migration.is_atomic())
    {
        return Err(Error::PlanError {
            message: "a grouped plan runs in one transaction so every migration must be atomic"
                .to_string(),
        });
    }
    // every migration applied in this run gets the same batch number
    let batch = next_batch(&applied_rows);
    if !plan.grouped {
        return execute_plan(migrator, connection, plan, plan_migrations, batch).await;
    }
    // run everything in one transaction and roll it all back if anything
    // fails. Each migration's own transaction runs inside this one
    let mut transaction = connection.begin().await?;
    match execute_plan(migrator, &mut transaction, plan, plan_migrations, batch).await {
        Ok(report) => {
            transaction.commit().await?;
            Ok(report)
        }
        Err(error) => {
            if let Err(rollback_error) = transaction.rollback().await {
                tracing::debug!(error = %rollback_error, "rolling back the grouped plan failed");
            }
            Err(error)
        }
    }
}

/// Runs the plan's migrations one by one, with the run hooks before and after
async fn execute_plan<DB>(
    migrator: &Migrator<DB>,
    connection: &mut <DB as Database>::Connection,
    plan: &Plan,
    plan_migrations: Vec<&BoxMigration<DB>>,
    batch: i32,
) -> Result<RunReport, Error>
where
    DB: SupportedDatabase,
{
    let apply = matches!(plan.kind, PlanType::Apply);
    migrator.before_run_hooks(connection, apply).await?;
    let mut report = RunReport {
        apply,
        fake: plan.fake,
        records: Vec::with_capacity(plan_migrations.len()),
    };
    if plan_migrations.is_empty() {
        tracing::info!("no migration to run");
    }
    for migration in plan_migrations {
        let migration_span = tracing::info_span!(
            "sqlx_migrator_migration",
            app = migration.app(),
            name = migration.name()
        );
        let elapsed = async {
            let start_instant = std::time::Instant::now();
            match plan.kind {
                PlanType::Apply => {
                    tracing::info!("applying migration");
                    apply_migration(migrator, connection, migration, plan.fake, batch).await?;
                }
                PlanType::Revert(_) => {
                    tracing::info!("reverting migration");

                    revert_migration(migrator, connection, migration, plan.fake).await?;
                }
            }
            let elapsed = start_instant.elapsed();
            tracing::info!(elapsed_ns = elapsed.as_nanos(), "migration finished");
            Ok::<_, Error>(elapsed)
        }
        .instrument(migration_span)
        .await?;
        report.records.push(RunRecord {
            app: migration.app().to_string(),
            name: migration.name().to_string(),
            elapsed,
        });
    }
    migrator.after_run_hooks(connection, &report).await?;
    Ok(report)
}

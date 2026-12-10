//! Migrator module
//!
//! [`Migrator`] plans and runs migrations for [`Postgres`](sqlx::Postgres),
//! [`Sqlite`](sqlx::Sqlite) and [`MySql`](sqlx::MySql). Turn on the feature for
//! your database to use it. Settings such as the table prefix, schema and lock
//! live in a [`Dialect`], which you can change with its setters.
#![cfg_attr(
    feature = "postgres",
    doc = r"
# Example
Postgres migrator with no lock

```rust,no_run
use sqlx::Postgres;
use sqlx_migrator::{Dialect, LockStrategy, Migrator};

let dialect = Dialect::postgres().set_lock_strategy(LockStrategy::None).unwrap();
let migrator = Migrator::<Postgres>::new(dialect);
```
"
)]
#![doc = include_str!("../../docs/migrator.md")]

use std::collections::{HashMap, HashSet};

use sqlx::Database;
use tracing::Instrument as _;

pub use self::dialect::{Dialect, LockStrategy, SupportedDatabase};
pub use self::plan::Plan;
use self::plan::PlanType;
use self::relations::Relations;
pub use self::run::{RunRecord, RunReport};
use self::run::{next_batch, run_plan};
use crate::error::Error;
use crate::hook::{BoxHook, HookContext, HookFuture, HookType};
use crate::migration::{AppliedMigrationSqlRow, Migration};
use crate::sync::OldMigrator;

/// Module with the SQL for each database and the code that runs it
mod dialect;

/// Module for the internal migrations of the migrator tables
mod internal_migration;

/// Module for mysql
#[cfg(feature = "mysql")]
mod mysql;

/// Module for sqlite
#[cfg(feature = "sqlite")]
mod sqlite;

/// Module for postgres
#[cfg(feature = "postgres")]
mod postgres;

/// Module that puts migrations in order and picks the ones a plan needs
mod relations;

/// Module for the plan of a run
mod plan;

/// Module for running a plan
mod run;

/// Module for testing
#[cfg(feature = "sqlite")]
#[cfg(test)]
mod tests;

type BoxMigration<DB> = Box<dyn Migration<DB>>;
type MigrationVec<'migration, DB> = Vec<&'migration BoxMigration<DB>>;
type MigrationVecResult<'migration, DB> = Result<MigrationVec<'migration, DB>, Error>;
type StatusVec<'migration, 'row, DB> = Vec<(
    &'migration BoxMigration<DB>,
    Option<&'row AppliedMigrationSqlRow>,
)>;

/// What a lock is held on
enum Held<'connection, DB: Database> {
    /// The connection. The lock is released by running SQL, or there is no lock
    Connection(&'connection mut <DB as Database>::Connection),
    /// A transaction. The lock is held until the transaction ends
    #[cfg(feature = "postgres")]
    Transaction(sqlx::Transaction<'connection, DB>),
}

/// A lock taken by [`Migrator::lock`]
pub(crate) struct Locked<'connection, DB: Database>(Held<'connection, DB>);

impl<DB: Database> Locked<'_, DB> {
    /// Connection to use while the lock is held
    pub(crate) fn connection(&mut self) -> &mut <DB as Database>::Connection {
        match &mut self.0 {
            Held::Connection(connection) => connection,
            #[cfg(feature = "postgres")]
            Held::Transaction(transaction) => transaction,
        }
    }
}

/// Holds your migrations and settings, such as the table and schema name, and
/// runs them
pub struct Migrator<DB: Database> {
    migrations: Vec<BoxMigration<DB>>,
    dialect: Dialect<DB>,
    hooks: Vec<(HookType, BoxHook<DB>)>,
}

impl<DB> Migrator<DB>
where
    DB: SupportedDatabase,
{
    /// Creates a migrator with the settings in `dialect`.
    ///
    /// `Migrator::default` uses [`Dialect::postgres`], [`Dialect::mysql`] or
    /// [`Dialect::sqlite`]. Pass your own dialect to change the lock, DDL
    /// behaviour, table prefix or schema. For example, turn off the lock when
    /// you connect through a transaction pooler such as `PgBouncer`.
    ///
    /// # Example
    /// ```rust
    /// # #[cfg(feature="sqlite")]
    /// # fn main() {
    /// use sqlx_migrator::{Dialect, Migrator};
    /// let dialect = Dialect::sqlite_with(Some("v1"), None).unwrap();
    /// let migrator = Migrator::<sqlx::Sqlite>::new(dialect);
    /// assert_eq!(migrator.table_name(), "_v1_sqlx_migrator_migrations");
    /// # }
    /// # #[cfg(not(feature="sqlite"))]
    /// # fn main() {}
    /// ```
    #[must_use]
    pub fn new(dialect: Dialect<DB>) -> Self {
        Self {
            migrations: Vec::default(),
            dialect,
            hooks: Vec::default(),
        }
    }

    /// Adds a function that runs at the point given by `hook_type` (see
    /// [`HookType`]). It gets the connection and a [`HookContext`].
    ///
    /// Hooks of the same type run in the order you add them. If one fails, the
    /// run stops.
    ///
    /// The function must return a boxed future so it can borrow the
    /// connection. Wrap its body in `Box::pin(async move { .. })`.
    pub fn add_hook(
        &mut self,
        hook_type: HookType,
        function: impl for<'a> Fn(
            &'a mut <DB as Database>::Connection,
            &'a HookContext<'a, DB>,
        ) -> HookFuture<'a>
        + Send
        + Sync
        + 'static,
    ) {
        self.hooks.push((hook_type, Box::new(function)));
    }

    async fn run_hooks(
        &self,
        hook_type: HookType,
        connection: &mut <DB as Database>::Connection,
        context: &HookContext<'_, DB>,
    ) -> Result<(), Error> {
        for (_, function) in self.hooks.iter().filter(|(kind, _)| *kind == hook_type) {
            function(connection, context).await?;
        }
        Ok(())
    }

    async fn before_run_hooks(
        &self,
        connection: &mut <DB as Database>::Connection,
        apply: bool,
    ) -> Result<(), Error> {
        let context = HookContext::new(apply, None, None);
        self.run_hooks(HookType::BeforeRun, connection, &context)
            .await
    }

    async fn after_run_hooks(
        &self,
        connection: &mut <DB as Database>::Connection,
        report: &RunReport,
    ) -> Result<(), Error> {
        let context = HookContext::new(report.is_apply(), None, Some(report));
        self.run_hooks(HookType::AfterRun, connection, &context)
            .await
    }

    async fn before_migration_hooks(
        &self,
        connection: &mut <DB as Database>::Connection,
        migration: &dyn Migration<DB>,
        apply: bool,
    ) -> Result<(), Error> {
        let context = HookContext::new(apply, Some(migration), None);
        self.run_hooks(HookType::BeforeMigration, connection, &context)
            .await
    }

    async fn after_migration_hooks(
        &self,
        connection: &mut <DB as Database>::Connection,
        migration: &dyn Migration<DB>,
        apply: bool,
    ) -> Result<(), Error> {
        let context = HookContext::new(apply, Some(migration), None);
        self.run_hooks(HookType::AfterMigration, connection, &context)
            .await
    }

    /// Returns the dialect, which holds the settings and the SQL the migrator
    /// runs
    #[must_use]
    pub fn dialect(&self) -> &Dialect<DB> {
        &self.dialect
    }

    /// Returns the migrations added so far
    #[must_use]
    pub fn migrations(&self) -> &[BoxMigration<DB>] {
        &self.migrations
    }

    /// Adds many migrations at once. Each one is added with
    /// [`Migrator::add_migration`].
    ///
    /// # Errors
    /// Same as [`Migrator::add_migration`]
    pub fn add_migrations(&mut self, migrations: Vec<BoxMigration<DB>>) -> Result<(), Error> {
        for migration in migrations {
            self.add_migration(migration)?;
        }
        Ok(())
    }

    /// Adds one migration. Its parents, `replaces` and `run_before` migrations
    /// are added too. Adding the same migration twice is fine.
    ///
    /// # Errors
    /// - [`Error::InconsistentMigration`] if a migration with the same app and
    ///   name was already added but is different: other parents, `replaces`,
    ///   `run_before`, `is_atomic` or number of operations.
    /// - [`Error::InvalidVirtualMigration`] if a virtual migration has parents,
    ///   operations, `replaces` or `run_before`.
    pub fn add_migration(&mut self, migration: BoxMigration<DB>) -> Result<(), Error> {
        if migration.is_virtual() {
            // a virtual migration can only have an app and a name
            if !migration.parents().is_empty()
                || !migration.operations().is_empty()
                || !migration.replaces().is_empty()
                || !migration.run_before().is_empty()
            {
                return Err(Error::InvalidVirtualMigration);
            }
            // add it only if it isn't there yet
            if self.migrations.contains(&migration) {
                return Ok(());
            }
            self.migrations.push(migration);
        } else {
            let mut skip_add = false;
            if let Some((migration_index, found_migration)) = self
                .migrations()
                .iter()
                .enumerate()
                .find(|(_, elem)| elem == &&migration)
            {
                if found_migration.is_virtual() {
                    // swap the virtual placeholder for the real migration
                    self.migrations.remove(migration_index);
                } else if found_migration.parents() != migration.parents()
                    || found_migration.operations().len() != migration.operations().len()
                    || found_migration.replaces() != migration.replaces()
                    || found_migration.run_before() != migration.run_before()
                    || found_migration.is_atomic() != migration.is_atomic()
                {
                    // same app and name, but a different migration
                    return Err(Error::InconsistentMigration {
                        app: migration.app().to_string(),
                        name: migration.name().to_string(),
                    });
                } else {
                    // the same migration was already added
                    skip_add = true;
                }
            }

            if !skip_add {
                // add it, then its parents, replaces and run_before
                // migrations (and theirs, and so on)
                let migration_parents = migration.parents();
                let migration_replaces = migration.replaces();
                let migration_run_before = migration.run_before();

                self.migrations.push(migration);

                for parent in migration_parents {
                    self.add_migration(parent)?;
                }
                for replace in migration_replaces {
                    self.add_migration(replace)?;
                }
                for run_before in migration_run_before {
                    self.add_migration(run_before)?;
                }
            }
        }
        Ok(())
    }

    /// Returns the name of the table that stores applied migrations.
    ///
    /// The name depends on the prefix and schema of the dialect:
    /// - With schema: `{schema}._sqlx_migrator_migrations`
    /// - With prefix: `_{prefix}_sqlx_migrator_migrations`
    /// - With both: `{schema}._{prefix}_sqlx_migrator_migrations`
    /// - Default: `_sqlx_migrator_migrations`
    ///
    /// # Examples
    /// ```rust
    /// # #[cfg(feature="sqlite")]
    /// # fn main() {
    /// use sqlx_migrator::{Dialect, Migrator};
    /// let dialect = Dialect::sqlite_with(Some("v1"), Some("app_schema")).unwrap();
    /// let migrator = Migrator::<sqlx::Sqlite>::new(dialect);
    /// assert_eq!(
    ///     migrator.table_name(),
    ///     "app_schema._v1_sqlx_migrator_migrations"
    /// );
    /// # }
    /// # #[cfg(not(feature="sqlite"))]
    /// # fn main() {}
    /// ```
    #[must_use]
    pub fn table_name(&self) -> String {
        self.dialect.table_name()
    }

    /// Returns the name of the meta table. The migrator uses it to track
    /// changes to its own tables. It follows the same prefix and schema rules
    /// as [`Migrator::table_name`].
    ///
    /// # Examples
    /// ```rust
    /// # #[cfg(feature="sqlite")]
    /// # fn main() {
    /// use sqlx_migrator::{Dialect, Migrator};
    /// let dialect = Dialect::sqlite_with(Some("v1"), None).unwrap();
    /// let migrator = Migrator::<sqlx::Sqlite>::new(dialect);
    /// assert_eq!(migrator.meta_table_name(), "_v1_sqlx_migrator_meta");
    /// # }
    /// # #[cfg(not(feature="sqlite"))]
    /// # fn main() {}
    /// ```
    #[must_use]
    pub fn meta_table_name(&self) -> String {
        self.dialect.meta_table_name()
    }

    /// Creates the migration table if it is missing, or upgrades it
    ///
    /// # Errors
    /// If the SQL fails, or the meta table has an internal migration this
    /// version of the crate does not know
    pub(crate) async fn ensure_migration_table_exists(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<(), Error> {
        let sql = self.dialect.sql();
        if let Some(create_schema) = self.dialect.create_schema_statement() {
            DB::execute(connection, create_schema).await?;
        }
        internal_migration::ensure_tables::<DB>(connection, &sql.internal).await
    }

    /// Deletes the migration and meta tables if they exist
    ///
    /// # Errors
    /// If the SQL fails
    pub async fn drop_migration_table_if_exists(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<(), Error> {
        DB::execute(connection, &self.dialect.sql().drop_tables).await
    }

    /// Saves a migration as applied. `execution_time` is zero when no
    /// operation ran
    ///
    /// # Errors
    /// If the SQL fails
    pub(crate) async fn add_migration_to_db_table(
        &self,
        connection: &mut <DB as Database>::Connection,
        migration: &dyn Migration<DB>,
        execution_time: std::time::Duration,
        batch: i32,
    ) -> Result<(), Error> {
        DB::execute_bound(
            connection,
            &self.dialect.sql().add_migration,
            &[
                migration.app(),
                migration.name(),
                &execution_time.as_nanos().to_string(),
                &batch.to_string(),
            ],
        )
        .await?;
        Ok(())
    }

    /// Saves a migration that is about to run as failed.
    /// [`Migrator::finish_migration_in_db_table`] marks it as successful at
    /// the end, so a migration that fails halfway stays marked as failed
    ///
    /// # Errors
    /// If the SQL fails
    pub(crate) async fn start_migration_in_db_table(
        &self,
        connection: &mut <DB as Database>::Connection,
        migration: &dyn Migration<DB>,
        batch: i32,
    ) -> Result<(), Error> {
        DB::execute_bound(
            connection,
            &self.dialect.sql().start_migration,
            &[migration.app(), migration.name(), &batch.to_string()],
        )
        .await?;
        Ok(())
    }

    /// Marks a migration saved by [`Migrator::start_migration_in_db_table`] as
    /// successful
    ///
    /// # Errors
    /// If the SQL fails
    pub(crate) async fn finish_migration_in_db_table(
        &self,
        connection: &mut <DB as Database>::Connection,
        migration: &dyn Migration<DB>,
        execution_time: std::time::Duration,
    ) -> Result<(), Error> {
        DB::execute_bound(
            connection,
            &self.dialect.sql().finish_migration,
            &[
                &execution_time.as_nanos().to_string(),
                migration.app(),
                migration.name(),
            ],
        )
        .await?;
        Ok(())
    }

    /// Removes a migration from the migration table
    ///
    /// # Errors
    /// If the SQL fails
    pub(crate) async fn delete_migration_from_db_table(
        &self,
        connection: &mut <DB as Database>::Connection,
        migration: &dyn Migration<DB>,
    ) -> Result<(), Error> {
        DB::execute_bound(
            connection,
            &self.dialect.sql().delete_migration,
            &[migration.app(), migration.name()],
        )
        .await?;
        Ok(())
    }

    /// Returns the applied migrations. Creates or upgrades the migration table
    /// first if needed.
    ///
    /// # Errors
    /// If the SQL fails, or the meta table has an internal migration this
    /// version of the crate does not know
    pub async fn fetch_applied_migration_from_db(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<Vec<AppliedMigrationSqlRow>, Error> {
        self.ensure_migration_table_exists(connection).await?;
        DB::fetch_rows(connection, &self.dialect.sql().fetch_rows).await
    }

    /// Takes the lock set by the dialect's [`LockStrategy`]
    ///
    /// # Errors
    /// If the SQL fails, or another run already holds the lock row
    pub(crate) async fn lock<'connection>(
        &self,
        connection: &'connection mut <DB as Database>::Connection,
    ) -> Result<Locked<'connection, DB>, Error> {
        match self.dialect.lock_strategy() {
            LockStrategy::None => {}
            #[cfg(any(feature = "postgres", feature = "mysql"))]
            LockStrategy::Advisory => {
                if let Some(lock) = self.dialect.advisory_lock() {
                    DB::execute_bound(connection, lock.acquire(), &[&self.table_name()]).await?;
                }
            }
            LockStrategy::Row => self.take_row_lock(connection).await?,
            #[cfg(feature = "postgres")]
            strategy @ (LockStrategy::TransactionAdvisory
            | LockStrategy::TableShareUpdateExclusive
            | LockStrategy::TableAccessExclusive) => {
                return self.begin_locked_transaction(connection, strategy).await;
            }
        }
        Ok(Locked(Held::Connection(connection)))
    }

    /// Releases the lock taken by [`Migrator::lock`]. For a transaction lock,
    /// the transaction is committed if `succeeded` is `true` and rolled back
    /// if not
    ///
    /// # Errors
    /// If the SQL fails or the transaction can't be committed
    pub(crate) async fn unlock(
        &self,
        locked: Locked<'_, DB>,
        // only transaction locks, which are Postgres only, use it
        #[cfg_attr(not(feature = "postgres"), expect(unused_variables))] succeeded: bool,
    ) -> Result<(), Error> {
        match locked.0 {
            #[cfg(feature = "postgres")]
            Held::Transaction(transaction) => {
                if succeeded {
                    transaction.commit().await?;
                } else {
                    transaction.rollback().await?;
                }
            }
            Held::Connection(connection) => {
                match self.dialect.lock_strategy() {
                    #[cfg(any(feature = "postgres", feature = "mysql"))]
                    LockStrategy::Advisory => {
                        if let Some(lock) = self.dialect.advisory_lock() {
                            DB::execute_bound(connection, lock.release(), &[&self.table_name()])
                                .await?;
                        }
                    }
                    LockStrategy::Row => {
                        DB::execute_bound(
                            connection,
                            &self.dialect.sql().row_lock.release,
                            &[&self.table_name()],
                        )
                        .await?;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Starts the transaction that holds the lock for a transaction lock
    /// strategy
    #[cfg(feature = "postgres")]
    async fn begin_locked_transaction<'connection>(
        &self,
        connection: &'connection mut <DB as Database>::Connection,
        strategy: LockStrategy,
    ) -> Result<Locked<'connection, DB>, Error> {
        let Some(locks) = &self.dialect.sql().transaction_locks else {
            return Err(Error::UnsupportedLockStrategy { strategy });
        };
        let mut transaction = sqlx::Connection::begin(connection).await?;
        // the advisory lock stops two processes from creating the tables at
        // once. A table lock can't do this, since the table must exist first
        DB::execute_bound(&mut transaction, &locks.advisory, &[&self.table_name()]).await?;
        DB::execute(&mut transaction, &locks.after_lock).await?;
        let table_lock = match strategy {
            LockStrategy::TableShareUpdateExclusive => Some(&locks.share_update_exclusive),
            LockStrategy::TableAccessExclusive => Some(&locks.access_exclusive),
            _ => None,
        };
        if let Some(table_lock) = table_lock {
            self.ensure_migration_table_exists(&mut transaction).await?;
            DB::execute(&mut transaction, table_lock).await?;
        }
        Ok(Locked(Held::Transaction(transaction)))
    }

    /// Adds the lock row
    async fn take_row_lock(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<(), Error> {
        let sql = self.dialect.sql();
        if let Some(create_schema) = self.dialect.create_schema_statement() {
            DB::execute(connection, create_schema).await?;
        }
        // if two processes create the table at once, one may fail. Ignore it:
        // if the table is really missing, taking the lock below fails
        if let Err(error) = DB::execute(connection, &sql.row_lock.create_table).await {
            tracing::debug!(%error, "creating the lock table failed");
        }
        match DB::execute_bound(connection, &sql.row_lock.acquire, &[&self.table_name()]).await {
            Err(Error::Sqlx(sqlx::Error::Database(error))) if error.is_unique_violation() => {
                Err(Error::LockHeld {
                    table: self.dialect.lock_table_name(),
                })
            }
            result => result,
        }
    }

    /// Deletes the lock table used by [`LockStrategy::Row`] if it exists.
    ///
    /// The lock row lives in this table, so only call it when nothing holds
    /// the lock, after [`Migrator::drop_migration_table_if_exists`].
    ///
    /// # Errors
    /// If the SQL fails
    pub async fn drop_lock_table_if_exists(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<(), Error> {
        DB::execute(connection, &self.dialect.sql().drop_lock_table).await
    }

    /// Returns the head of every app, in the order the migrations were added.
    /// A head is a migration that no other migration in its app comes after.
    ///
    /// # Errors
    /// If a migration points to one that was not added, is replaced twice, or
    /// is replaced by a migration it also replaces
    pub fn heads(&self) -> Result<Vec<&BoxMigration<DB>>, Error> {
        let relations = Relations::new(self.migrations())?;
        // the indexes are in the order the migrations were added
        Ok(relations
            .heads()
            .into_iter()
            .map(|index| &self.migrations()[index])
            .collect())
    }

    /// Checks that every app has only one head. Two heads usually mean two
    /// migrations were written at the same time and neither depends on the
    /// other.
    ///
    /// # Errors
    /// [`Error::MultipleHeads`] for the first app with more than one head, or
    /// any error from [`Migrator::heads`]
    pub fn check_heads(&self) -> Result<(), Error> {
        let mut apps = Vec::<(&str, Vec<&str>)>::new();
        for head in self.heads()? {
            match apps.iter_mut().find(|(app, _)| *app == head.app()) {
                Some((_, names)) => names.push(head.name()),
                None => apps.push((head.app(), vec![head.name()])),
            }
        }
        match apps.into_iter().find(|(_, names)| names.len() > 1) {
            Some((app, names)) => {
                Err(Error::MultipleHeads {
                    app: app.to_string(),
                    heads: names.into_iter().map(ToString::to_string).collect(),
                })
            }
            None => Ok(()),
        }
    }

    /// Returns the migrations a plan would run, in the order they would run.
    ///
    /// This does **not** touch the database. Pass in the rows you got from
    /// [`Migrator::fetch_applied_migration_from_db`], so you don't have to
    /// query the database twice.
    ///
    /// With `plan` set to `None`, it returns every migration in apply order.
    ///
    /// # Errors
    /// If no migrations were added, a virtual migration is not replaced, the
    /// migrations depend on each other in a loop, or the plan names an app or
    /// migration that does not exist.
    pub fn generate_migration_plan(
        &self,
        plan: Option<&Plan>,
        applied_migration_sql_rows: &[AppliedMigrationSqlRow],
    ) -> MigrationVecResult<'_, DB> {
        if self.migrations().is_empty() {
            return Err(Error::PlanError {
                message: "no migrations are added to the migration list".to_string(),
            });
        }
        // a virtual migration is only a stand-in for one being replaced, so
        // one that is left over is an error
        if self
            .migrations()
            .iter()
            .any(|migration| migration.is_virtual())
        {
            return Err(Error::PlanError {
                message: "virtual migration which is not replaced is present".to_string(),
            });
        }

        tracing::debug!("generating {:?} migration plan", plan);

        let relations = Relations::new(self.migrations())?;
        let order = relations.order()?;

        // with a plan, keep only the migrations it needs. Without one, return
        // every migration in apply order
        let order = if let Some(some_plan) = plan {
            let applied_keys: HashSet<(&str, &str)> = applied_migration_sql_rows
                .iter()
                .map(|row| (row.app(), row.name()))
                .collect();
            let applied = self
                .migrations()
                .iter()
                .map(|migration| applied_keys.contains(&(migration.app(), migration.name())))
                .collect::<Vec<_>>();
            let last_batch_keys: HashSet<(&str, &str)> = match &some_plan.kind {
                PlanType::Revert(revert_plan) if revert_plan.last_batch => {
                    let last_batch = applied_migration_sql_rows
                        .iter()
                        .map(AppliedMigrationSqlRow::batch)
                        .max();
                    applied_migration_sql_rows
                        .iter()
                        .filter(|row| Some(row.batch()) == last_batch)
                        .map(|row| (row.app(), row.name()))
                        .collect()
                }
                _ => HashSet::new(),
            };
            relations.plan(order, &applied, some_plan, &last_batch_keys)?
        } else {
            order
        };

        Ok(order
            .into_iter()
            .map(|index| &self.migrations()[index])
            .collect())
    }

    /// Checks that every migration has been applied.
    ///
    /// Use it when your app starts, so it doesn't run against an old database.
    ///
    /// # Errors
    /// [`Error::PendingMigrationPresent`] if a migration still needs to run,
    /// [`Error::MultipleHeads`] if an app has more than one head, or any
    /// error from building the plan
    pub async fn check_pending(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<(), Error> {
        self.check_heads()?;
        let applied_rows = self.fetch_applied_migration_from_db(connection).await?;
        let pending = self.generate_migration_plan(Some(&Plan::apply_all()), &applied_rows)?;
        if !pending.is_empty() {
            return Err(Error::PendingMigrationPresent);
        }
        Ok(())
    }

    /// Returns every migration in apply order, each with its row from the
    /// migration table if it was applied. Returns an empty list if no
    /// migrations were added.
    ///
    /// This does **not** touch the database. Pass in the rows you got from
    /// [`Migrator::fetch_applied_migration_from_db`].
    ///
    /// # Errors
    /// If building the plan fails
    pub fn status<'get>(
        &self,
        applied_migration_sql_rows: &'get [AppliedMigrationSqlRow],
    ) -> Result<StatusVec<'_, 'get, DB>, Error> {
        if self.migrations().is_empty() {
            return Ok(vec![]);
        }
        let applied_by_key = applied_migration_sql_rows
            .iter()
            .map(|row| ((row.app(), row.name()), row))
            .collect::<HashMap<_, _>>();
        Ok(self
            .generate_migration_plan(None, &[])?
            .into_iter()
            .map(|migration| {
                let applied = applied_by_key
                    .get(&(migration.app(), migration.name()))
                    .copied();
                (migration, applied)
            })
            .collect())
    }

    /// Deletes rows from the migration table for migrations that are no
    /// longer in your code. Returns how many rows were deleted.
    ///
    /// Use it after you remove old migrations from your code. Without it,
    /// their rows stay in the table forever.
    ///
    /// # Errors
    /// If reading or deleting the rows fails
    pub async fn prune(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<usize, Error> {
        tracing::debug!("pruning unknown applied migrations");
        let mut locked = self.lock(connection).await?;
        // keep the result so the lock is released before returning
        let result = async {
            let connection = locked.connection();
            let applied_migrations = self.fetch_applied_migration_from_db(connection).await?;
            let known_migrations = self
                .migrations()
                .iter()
                .map(|migration| (migration.app(), migration.name()))
                .collect::<HashSet<_>>();
            let mut pruned_count = 0;
            for row in &applied_migrations {
                if !known_migrations.contains(&(row.app(), row.name())) {
                    let unknown_migration = (row.app().to_string(), row.name().to_string());
                    self.delete_migration_from_db_table(connection, &unknown_migration)
                        .await?;
                    pruned_count += 1;
                }
            }
            Ok(pruned_count)
        }
        .await;
        // release the lock. If both pruning and unlocking fail, return the
        // pruning error
        let unlock_result = self.unlock(locked, result.is_ok()).await;
        result.and_then(|count| unlock_result.map(|()| count))
    }

    /// Deletes the rows of migrations that started but never finished, so they
    /// run again next time. Returns how many rows were deleted.
    ///
    /// Only the migration table changes. A failed migration may have changed
    /// part of the database, so fix the database by hand first.
    ///
    /// # Errors
    /// If reading or deleting the failed rows fails
    pub async fn repair(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<usize, Error> {
        tracing::debug!("repairing failed migrations");
        let mut locked = self.lock(connection).await?;
        // keep the result so the lock is released before returning
        let result = async {
            let connection = locked.connection();
            let applied_migrations = self.fetch_applied_migration_from_db(connection).await?;
            let failed_count = applied_migrations
                .iter()
                .filter(|row| !row.success())
                .count();
            if failed_count > 0 {
                DB::execute(connection, &self.dialect.sql().delete_failed_migrations).await?;
            }
            Ok(failed_count)
        }
        .await;
        // release the lock. If both repairing and unlocking fail, return the
        // repairing error
        let unlock_result = self.unlock(locked, result.is_ok()).await;
        result.and_then(|count| unlock_result.map(|()| count))
    }

    /// Marks the migrations that `old_migrator` has applied as applied here
    /// too. Migrations this migrator doesn't know, or already has, are
    /// skipped. The old applied times are not kept.
    ///
    /// Use it to move from another migration tool, or to rename the migration
    /// table.
    ///
    /// # Errors
    /// If the sync can't be completed
    pub async fn sync<O>(
        &self,
        connection: &mut <DB as Database>::Connection,
        old_migrator: &O,
    ) -> Result<(), Error>
    where
        O: OldMigrator<DB>,
    {
        tracing::debug!("syncing old migrator");
        let mut locked = self.lock(connection).await?;
        // keep the result so the lock is released before returning
        let result = async {
            let connection = locked.connection();
            let old_migrator_applied_migrations =
                old_migrator.applied_migrations(connection).await?;
            let already_applied_migration =
                self.fetch_applied_migration_from_db(connection).await?;
            let known_migrations = self
                .migrations
                .iter()
                .map(|migration| (migration.app(), migration.name()))
                .collect::<HashSet<_>>();
            let already_applied = already_applied_migration
                .iter()
                .map(|row| (row.app(), row.name()))
                .collect::<HashSet<_>>();
            // all synced migrations get the same batch number
            let batch = next_batch(&already_applied_migration);
            for migration in old_migrator_applied_migrations {
                let key = (migration.app(), migration.name());
                if known_migrations.contains(&key) && !already_applied.contains(&key) {
                    self.add_migration_to_db_table(
                        connection,
                        migration.as_ref(),
                        std::time::Duration::ZERO,
                        batch,
                    )
                    .await?;
                }
            }
            Ok(())
        }
        .await;
        // release the lock. If both syncing and unlocking fail, return the
        // syncing error
        let unlock_result = self.unlock(locked, result.is_ok()).await;
        result.and(unlock_result)
    }

    /// Runs the migrations in `plan`.
    ///
    /// Returns a [`RunReport`] with every migration that was applied or
    /// reverted, and how long each one took. Progress is logged with `tracing`
    /// at `info` level, in one span for the run and one for each migration.
    ///
    /// # Errors
    /// [`Error::MultipleHeads`] before anything runs if an app has more than
    /// one head (see [`Migrator::check_heads`]), or any error while running
    /// the plan
    pub async fn run(
        &self,
        connection: &mut <DB as Database>::Connection,
        plan: &Plan,
    ) -> Result<RunReport, Error> {
        let run_span = tracing::info_span!(
            "sqlx_migrator_run",
            plan_type = ?plan.kind,
            fake = plan.fake
        );
        async {
            tracing::debug!("running plan {:?}", plan);
            self.check_heads()?;
            let mut locked = self.lock(connection).await?;
            // keep the result so the lock is released before returning
            let result = run_plan(self, locked.connection(), plan).await;
            // release the lock. If both the run and unlocking fail, return
            // the run error
            let unlock_result = self.unlock(locked, result.is_ok()).await;
            let report = result.and_then(|report| unlock_result.map(|()| report))?;
            tracing::info!(
                count = report.len(),
                elapsed_ns = report.total_elapsed().as_nanos(),
                "run finished"
            );
            Ok(report)
        }
        .instrument(run_span)
        .await
    }
}

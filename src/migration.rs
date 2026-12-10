//! The [`Migration`] trait
//!
//! A migration is a named group of operations.
#![cfg_attr(
    feature = "sqlite",
    doc = r#"
To write your own migration, implement the trait for a type

### Example
```rust,no_run
use sqlx_migrator::error::Error;
use sqlx_migrator::migration::Migration;
use sqlx_migrator::operation::Operation;
use sqlx::Sqlite;

struct ExampleMigration;

impl Migration<Sqlite> for ExampleMigration {
    fn app(&self) -> &str {
        "example"
    }

    fn name(&self) -> &str {
        "first_migration"
    }

    fn parents(&self) -> Vec<Box<dyn Migration<Sqlite>>> {
        vec![]
    }

    fn operations(&self) -> Vec<Box<dyn Operation<Sqlite>>> {
        vec![]
    }

    fn replaces(&self) -> Vec<Box<dyn Migration<Sqlite>>> {
        vec![]
    }

    fn run_before(&self) -> Vec<Box<dyn Migration<Sqlite>>> {
        vec![]
    }

    fn is_atomic(&self) -> bool {
        true
    }

    fn is_virtual(&self) -> bool {
        false
    }
}
```
"#
)]

use std::hash::Hash;

use time::OffsetDateTime;

use crate::operation::Operation;

/// A named group of operations that change the database.
///
/// The app name and migration name together identify a migration, so the pair
/// must be unique. A migration can depend on other migrations through
/// `parents`, `replaces` and `run_before`.
///
/// The trait is also implemented for `(A, N)` where `A: AsRef<str>` is the app
/// name and `N: AsRef<str>` is the migration name. This makes a virtual
/// migration: a stand-in for a migration you can't import into your code, such
/// as one from another library.
pub trait Migration<DB>: Send + Sync {
    /// The app the migration belongs to, such as the folder or library it is
    /// in.
    ///
    /// Together with the migration name, it identifies the migration.
    fn app(&self) -> &str;

    /// The migration name, usually the file name without the extension.
    ///
    /// Together with the app name, it identifies the migration.
    fn name(&self) -> &str;

    /// Migrations that must be applied before this one.
    fn parents(&self) -> Vec<Box<dyn Migration<DB>>>;

    /// The operations in this migration. They run when the migration is
    /// applied or reverted.
    fn operations(&self) -> Vec<Box<dyn Operation<DB>>>;

    /// Migrations that this one replaces. Empty by default.
    ///
    /// If any of them are already applied, this migration is not applied.
    /// Otherwise this migration is applied or reverted in their place.
    fn replaces(&self) -> Vec<Box<dyn Migration<DB>>> {
        vec![]
    }

    /// Migrations that this one must run before. Empty by default.
    ///
    /// When applying, this migration runs before them. When reverting, they
    /// are reverted before this one. Use it when a migration in another library
    /// has to come after yours.
    fn run_before(&self) -> Vec<Box<dyn Migration<DB>>> {
        vec![]
    }

    /// Whether the migration runs in a transaction. `true` by default.
    ///
    /// If it is not atomic, none of its operations run in a transaction. If you
    /// need both kinds, split them into two migrations.
    fn is_atomic(&self) -> bool {
        true
    }

    /// Whether the migration is virtual. `false` by default.
    ///
    /// A virtual migration only points to the real migration with the same app
    /// and name, which is used in its place. Only `app` and `name` are used;
    /// everything else is ignored.
    fn is_virtual(&self) -> bool {
        false
    }
}

impl<DB> PartialEq for dyn Migration<DB> {
    fn eq(&self, other: &Self) -> bool {
        self.app() == other.app() && self.name() == other.name()
    }
}

impl<DB> Eq for dyn Migration<DB> {}

impl<DB> Hash for dyn Migration<DB> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.app().hash(state);
        self.name().hash(state);
    }
}

impl<DB, A, N> Migration<DB> for (A, N)
where
    A: AsRef<str> + Send + Sync,
    N: AsRef<str> + Send + Sync,
{
    fn app(&self) -> &str {
        self.0.as_ref()
    }

    fn name(&self) -> &str {
        self.1.as_ref()
    }

    fn parents(&self) -> Vec<Box<dyn Migration<DB>>> {
        vec![]
    }

    fn operations(&self) -> Vec<Box<dyn Operation<DB>>> {
        vec![]
    }

    fn is_virtual(&self) -> bool {
        true
    }
}

/// One row of the migration table, for a migration that has been applied.
#[derive(sqlx::FromRow, Clone)]
pub struct AppliedMigrationSqlRow {
    id: i32,
    app: String,
    name: String,
    applied_time: OffsetDateTime,
    success: bool,
    execution_time_ns: i64,
    batch: i32,
}

impl AppliedMigrationSqlRow {
    #[cfg(all(test, feature = "sqlite"))]
    pub(crate) fn new(id: i32, app: &str, name: &str) -> Self {
        Self {
            id,
            app: app.to_string(),
            name: name.to_string(),
            applied_time: OffsetDateTime::UNIX_EPOCH,
            success: true,
            execution_time_ns: 0,
            batch: 0,
        }
    }

    /// The row id in the database
    #[must_use]
    pub fn id(&self) -> i32 {
        self.id
    }

    /// The app name saved in the database
    #[must_use]
    pub fn app(&self) -> &str {
        &self.app
    }

    /// The migration name saved in the database
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// When the migration was applied
    #[must_use]
    pub fn applied_time(&self) -> OffsetDateTime {
        self.applied_time
    }

    /// `false` if a non atomic migration started but never finished. The
    /// database may then be only partly migrated
    #[must_use]
    pub fn success(&self) -> bool {
        self.success
    }

    /// How long the migration took to run, in nanoseconds. `0` for fake runs
    /// and synced migrations
    #[must_use]
    pub fn execution_time_ns(&self) -> i64 {
        self.execution_time_ns
    }

    /// The batch of the run that applied the migration. Migrations applied in
    /// the same run share a batch
    #[must_use]
    pub fn batch(&self) -> i32 {
        self.batch
    }
}

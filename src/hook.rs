//! Hooks are functions that run at set points during a run
//!
//! Add one with [`Migrator::add_hook`](crate::Migrator::add_hook). The
//! [`HookType`] says when it runs.
//!
//! A hook gets the same connection the migration uses. For an atomic migration
//! this is its transaction, so a hook can set options that last only for the
//! transaction, such as Postgres `SET LOCAL lock_timeout`. If the lock strategy
//! runs the whole plan in one transaction, every hook runs inside it.
//!
//! If a hook fails, the run stops and the transaction it ran in is rolled back.
//!
//! Migration hooks don't run for a fake plan, because nothing is executed.
#![cfg_attr(
    feature = "postgres",
    doc = r#"
# Example
If another session holds a lock, give up after five seconds instead of
waiting forever
```rust,no_run
use sqlx::{Executor as _, Postgres};
use sqlx_migrator::hook::{HookContext, HookFuture, HookType};
use sqlx_migrator::Migrator;

fn lock_timeout<'a>(
    connection: &'a mut sqlx::PgConnection,
    _context: &'a HookContext<'a, Postgres>,
) -> HookFuture<'a> {
    Box::pin(async move {
        connection.execute("SET LOCAL lock_timeout = '5s'").await?;
        Ok(())
    })
}

let mut migrator = Migrator::<Postgres>::default();
migrator.add_hook(HookType::BeforeMigration, lock_timeout);
// a closure works too
migrator.add_hook(HookType::AfterRun, |_connection, context| {
    Box::pin(async move {
        println!("ran {} migrations", context.report().map_or(0, |report| report.len()));
        Ok(())
    })
});
```
"#
)]

use std::pin::Pin;

use sqlx::Database;

use crate::error::Error;
use crate::migration::Migration;
use crate::migrator::RunReport;

/// The future a hook function returns
pub type HookFuture<'a> = Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'a>>;

pub(crate) type BoxHook<DB> = Box<
    dyn for<'a> Fn(&'a mut <DB as Database>::Connection, &'a HookContext<'a, DB>) -> HookFuture<'a>
        + Send
        + Sync,
>;

/// When a hook runs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HookType {
    /// After the lock is taken, before the first migration
    BeforeRun,
    /// After the last migration, before the lock is released. The context
    /// holds the [`RunReport`]
    AfterRun,
    /// Before a migration's operations run. Runs inside the migration's
    /// transaction if it is atomic. The context holds the migration
    BeforeMigration,
    /// After a migration's operations run. Runs inside the migration's
    /// transaction if it is atomic, so a failure here rolls the migration back.
    /// The context holds the migration
    AfterMigration,
}

/// Information about the run, passed to each hook
pub struct HookContext<'a, DB> {
    apply: bool,
    migration: Option<&'a dyn Migration<DB>>,
    report: Option<&'a RunReport>,
}

impl<'a, DB> HookContext<'a, DB> {
    pub(crate) fn new(
        apply: bool,
        migration: Option<&'a dyn Migration<DB>>,
        report: Option<&'a RunReport>,
    ) -> Self {
        Self {
            apply,
            migration,
            report,
        }
    }

    /// `true` when applying migrations, `false` when reverting them
    #[must_use]
    pub fn is_apply(&self) -> bool {
        self.apply
    }

    /// The current migration. Only set for [`HookType::BeforeMigration`] and
    /// [`HookType::AfterMigration`], otherwise `None`
    #[must_use]
    pub fn migration(&self) -> Option<&'a dyn Migration<DB>> {
        self.migration
    }

    /// The run report. Only set for [`HookType::AfterRun`], otherwise `None`
    #[must_use]
    pub fn report(&self) -> Option<&'a RunReport> {
        self.report
    }
}

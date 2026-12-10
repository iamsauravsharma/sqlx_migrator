//! The [`Operation`] trait
//!
//! An operation is one change to the database, run as part of a migration.
//! `up` makes the change and `down` (optional) undoes it.
#![cfg_attr(
    feature = "sqlite",
    doc = "
To write your own operation, implement the trait for a type

### Example
```rust,no_run
use sqlx_migrator::error::Error;
use sqlx_migrator::operation::Operation;
use sqlx::Sqlite;

struct ExampleOperation;

#[async_trait::async_trait]
impl Operation<Sqlite> for ExampleOperation {
    async fn up(
        &self,
        connection: &mut sqlx::SqliteConnection,
    ) -> Result<(), Error> {
        // make the change here
        Ok(())
    }

    // optional: without `down` the operation can't be undone
    async fn down(
        &self,
        connection: &mut sqlx::SqliteConnection,
    ) -> Result<(), Error> {
        // undo the change here
        Ok(())
    }
}
```
"
)]

use std::pin::Pin;

use sqlx::{AssertSqlSafe, Database};

use crate::error::Error;

/// The future that the functions of a [`FnOperation`] return
pub type OperationFuture<'a> = Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'a>>;

type OperationFn<DB> =
    Box<dyn for<'a> Fn(&'a mut <DB as Database>::Connection) -> OperationFuture<'a> + Send + Sync>;

/// One change to the database schema or data.
///
/// A migration is made of operations. Every operation must have `up`, which
/// makes the change. `down`, which undoes it, is optional.
#[async_trait::async_trait]
pub trait Operation<DB>: Send + Sync
where
    DB: Database,
{
    /// Make the change.
    ///
    /// Called when the migration is applied.
    async fn up(&self, connection: &mut <DB as Database>::Connection) -> Result<(), Error>;

    /// Undo the change made by `up`.
    ///
    /// Called when the migration is reverted. This is optional. If you don't
    /// implement it, the operation can't be undone and reverting it fails with
    /// [`Error::IrreversibleOperation`].
    async fn down(&self, _connection: &mut <DB as Database>::Connection) -> Result<(), Error> {
        Err(Error::IrreversibleOperation)
    }

    /// Whether `up` can destroy data. `false` by default.
    ///
    /// When `true`, the command line asks for confirmation before it applies
    /// the migration. `down` is always treated as destructive, and that can't
    /// be changed.
    fn is_destructible(&self) -> bool {
        false
    }
}

#[async_trait::async_trait]
impl<DB, U, D> Operation<DB> for (U, D)
where
    DB: Database,
    U: AsRef<str> + Send + Sync,
    D: AsRef<str> + Send + Sync,
    <DB as Database>::Arguments: sqlx::IntoArguments<DB>,
    for<'c> &'c mut <DB as Database>::Connection: sqlx::Executor<'c, Database = DB>,
{
    /// # Warning
    /// The SQL strings run as they are, through [`AssertSqlSafe`]. Make sure
    /// they don't contain untrusted input.
    async fn up(&self, connection: &mut <DB as Database>::Connection) -> Result<(), Error> {
        let query = self.0.as_ref().to_string();
        sqlx::query(AssertSqlSafe(query))
            .execute(connection)
            .await
            .map_err(Error::from)?;
        Ok(())
    }

    async fn down(&self, connection: &mut <DB as Database>::Connection) -> Result<(), Error> {
        let query = self.1.as_ref().to_string();
        sqlx::query(AssertSqlSafe(query))
            .execute(connection)
            .await
            .map_err(Error::from)?;
        Ok(())
    }
}

/// An operation from one SQL string. It can't be undone.
///
/// Only `up` is implemented, so reverting a migration that contains it fails
/// with [`Error::IrreversibleOperation`]. Use an `(up, down)` tuple if you need
/// to undo it.
///
/// # Warning
/// The SQL string runs as it is, through [`AssertSqlSafe`]. Make sure it
/// doesn't contain untrusted input.
#[async_trait::async_trait]
impl<DB> Operation<DB> for &str
where
    DB: Database,
    <DB as Database>::Arguments: sqlx::IntoArguments<DB>,
    for<'c> &'c mut <DB as Database>::Connection: sqlx::Executor<'c, Database = DB>,
{
    async fn up(&self, connection: &mut <DB as Database>::Connection) -> Result<(), Error> {
        sqlx::query(AssertSqlSafe((*self).to_string()))
            .execute(connection)
            .await
            .map_err(Error::from)?;
        Ok(())
    }
}

/// An operation from one owned SQL string. It can't be undone.
///
/// Works the same as the `&str` version.
#[async_trait::async_trait]
impl<DB> Operation<DB> for String
where
    DB: Database,
    <DB as Database>::Arguments: sqlx::IntoArguments<DB>,
    for<'c> &'c mut <DB as Database>::Connection: sqlx::Executor<'c, Database = DB>,
{
    async fn up(&self, connection: &mut <DB as Database>::Connection) -> Result<(), Error> {
        sqlx::query(AssertSqlSafe(self.clone()))
            .execute(connection)
            .await
            .map_err(Error::from)?;
        Ok(())
    }
}

/// An operation built from functions. Create one with [`from_fn`] or
/// [`from_fn_irreversible`].
pub struct FnOperation<DB: Database> {
    up: OperationFn<DB>,
    down: Option<OperationFn<DB>>,
    destructible: bool,
}

impl<DB: Database> FnOperation<DB> {
    /// Set whether `up` can destroy data. See [`Operation::is_destructible`]
    #[must_use]
    pub fn destructible(mut self, destructible: bool) -> Self {
        self.destructible = destructible;
        self
    }
}

/// Build an operation that can be undone from two functions: one for `up` and
/// one for `down`.
///
/// Each function gets the connection and returns a boxed future, usually
/// written as `Box::pin(async move { .. })`. You have to name the database,
/// for example `from_fn::<Postgres>(..)`, because Rust can't work it out from
/// the closures.
///
/// To run more than one query, pass `&mut *connection` to each one.
///
/// # Example
/// ```rust
/// # #[cfg(feature = "sqlite")]
/// # fn main() {
/// use sqlx::Sqlite;
/// use sqlx_migrator::operation::from_fn;
///
/// let operation = from_fn::<Sqlite>(
///     |connection| {
///         Box::pin(async move {
///             sqlx::query("CREATE TABLE sample (id INTEGER)")
///                 .execute(connection)
///                 .await?;
///             Ok(())
///         })
///     },
///     |connection| {
///         Box::pin(async move {
///             sqlx::query("DROP TABLE sample").execute(connection).await?;
///             Ok(())
///         })
///     },
/// );
/// # }
/// # #[cfg(not(feature = "sqlite"))]
/// # fn main() {}
/// ```
pub fn from_fn<DB: Database>(
    up: impl for<'a> Fn(&'a mut <DB as Database>::Connection) -> OperationFuture<'a>
    + Send
    + Sync
    + 'static,
    down: impl for<'a> Fn(&'a mut <DB as Database>::Connection) -> OperationFuture<'a>
    + Send
    + Sync
    + 'static,
) -> FnOperation<DB> {
    FnOperation {
        up: Box::new(up),
        down: Some(Box::new(down)),
        destructible: false,
    }
}

/// Build an operation that can't be undone from one `up` function. See
/// [`from_fn`]. Reverting a migration that contains it fails with
/// [`Error::IrreversibleOperation`].
pub fn from_fn_irreversible<DB: Database>(
    up: impl for<'a> Fn(&'a mut <DB as Database>::Connection) -> OperationFuture<'a>
    + Send
    + Sync
    + 'static,
) -> FnOperation<DB> {
    FnOperation {
        up: Box::new(up),
        down: None,
        destructible: false,
    }
}

#[async_trait::async_trait]
impl<DB: Database> Operation<DB> for FnOperation<DB> {
    async fn up(&self, connection: &mut <DB as Database>::Connection) -> Result<(), Error> {
        (self.up)(connection).await
    }

    async fn down(&self, connection: &mut <DB as Database>::Connection) -> Result<(), Error> {
        match &self.down {
            Some(down) => down(connection).await,
            None => Err(Error::IrreversibleOperation),
        }
    }

    fn is_destructible(&self) -> bool {
        self.destructible
    }
}

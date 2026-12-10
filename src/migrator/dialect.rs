//! A [`Dialect`] holds the SQL the migrator runs on one database.
//! [`SupportedDatabase`] runs that SQL on any sqlx database.

use std::fmt;
use std::marker::PhantomData;

use sqlx::{AssertSqlSafe, Database, Executor, IntoArguments};

use super::internal_migration::InternalMigrations;
use crate::error::Error;
use crate::migration::AppliedMigrationSqlRow;

/// The SQL for one database, with the table names filled in
#[derive(Debug, Clone)]
pub(crate) struct Sql {
    /// Creates the schema if it doesn't exist. `None` when there is no schema
    /// or the database can't create one
    pub(crate) create_schema: Option<String>,
    /// Internal migrations that create and update the migrator's own tables
    pub(crate) internal: InternalMigrations,
    /// Deletes the migration and meta tables if they exist
    pub(crate) drop_tables: String,
    /// Reads the applied migrations as `id, app, name, applied_time, success,
    /// execution_time_ns, batch`
    pub(crate) fetch_rows: String,
    /// Saves an applied migration. Takes app, name, run time in nanoseconds
    /// and batch
    pub(crate) add_migration: String,
    /// Saves a migration that is starting as failed, until it finishes. Takes
    /// app, name and batch
    pub(crate) start_migration: String,
    /// Marks a running migration as successful. Takes run time in
    /// nanoseconds, app and name
    pub(crate) finish_migration: String,
    /// Removes an applied migration. Takes app and name
    pub(crate) delete_migration: String,
    /// Removes migrations that started but never finished
    pub(crate) delete_failed_migrations: String,
    /// Advisory lock SQL. `None` when the database has no advisory lock
    #[cfg(any(feature = "postgres", feature = "mysql"))]
    pub(crate) lock: Option<Lock>,
    /// SQL for the lock that is a row in the lock table
    pub(crate) row_lock: RowLock,
    /// SQL for locks held until the transaction ends. `None` when the database
    /// doesn't have them
    #[cfg(feature = "postgres")]
    pub(crate) transaction_locks: Option<TransactionLocks>,
    /// Deletes the lock table if it exists
    pub(crate) drop_lock_table: String,
}

/// SQL for locks held until the transaction ends
#[cfg(feature = "postgres")]
#[derive(Debug, Clone)]
pub(crate) struct TransactionLocks {
    /// Advisory lock. Takes the migration table name
    pub(crate) advisory: String,
    /// Runs right after the lock is taken. Without it, a transaction that
    /// waited for the lock would still use old data and miss what the other
    /// run created
    pub(crate) after_lock: String,
    /// Locks the migration table so no other transaction can take the same
    /// lock
    pub(crate) share_update_exclusive: String,
    /// Locks the migration table fully, so others can't even read it
    pub(crate) access_exclusive: String,
}

/// SQL for the lock that is a row in the lock table
#[derive(Debug, Clone)]
pub(crate) struct RowLock {
    /// Creates the lock table if it doesn't exist
    pub(crate) create_table: String,
    /// Adds the lock row. Fails if the row is already there. Takes the
    /// migration table name
    pub(crate) acquire: String,
    /// Deletes the lock row. Takes the migration table name
    pub(crate) release: String,
}

/// How the migrator stops two processes from migrating at the same time
///
/// A strategy only exists when a database that supports it is turned on, so
/// `TransactionAdvisory` needs the `postgres` feature
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LockStrategy {
    /// No lock
    None,
    /// A database advisory lock held by the connection
    #[cfg(any(feature = "postgres", feature = "mysql"))]
    Advisory,
    /// A row in the lock table. Doesn't need a session. If the row is already
    /// there, the run fails with [`Error::LockHeld`]. If a run crashes, its row
    /// stays, so delete it by hand
    Row,
    /// Postgres only. The whole plan runs in one transaction, and an advisory
    /// lock is held until it ends. Doesn't need a session
    #[cfg(feature = "postgres")]
    TransactionAdvisory,
    /// Postgres only. Same as `TransactionAdvisory`, and also locks the
    /// migration table in `SHARE UPDATE EXCLUSIVE` mode. Others can still read
    /// the table
    #[cfg(feature = "postgres")]
    TableShareUpdateExclusive,
    /// Postgres only. Same as `TransactionAdvisory`, and also locks the
    /// migration table in `ACCESS EXCLUSIVE` mode. Others can't even read the
    /// table
    #[cfg(feature = "postgres")]
    TableAccessExclusive,
}

impl LockStrategy {
    /// Whether the whole plan runs in one transaction that holds the lock.
    /// Then the plan runs fully or not at all, and every migration must be
    /// atomic
    pub(crate) fn in_transaction(self) -> bool {
        match self {
            #[cfg(feature = "postgres")]
            Self::TransactionAdvisory
            | Self::TableShareUpdateExclusive
            | Self::TableAccessExclusive => true,
            _ => false,
        }
    }
}

const DEFAULT_TABLE_NAME: &str = "_sqlx_migrator_migrations";
const DEFAULT_META_TABLE_NAME: &str = "_sqlx_migrator_meta";
const DEFAULT_LOCK_TABLE_NAME: &str = "_sqlx_migrator_lock";

/// The checked table prefix and schema used to build the SQL
#[derive(Debug, Clone, Default)]
pub(crate) struct Names {
    /// Table prefix
    table_prefix: Option<String>,
    /// Schema the tables live in
    schema: Option<String>,
}

impl Names {
    /// Checks and stores an optional table prefix and schema
    ///
    /// # Errors
    /// If the table prefix or schema has characters that aren't allowed
    #[cfg(any(feature = "postgres", feature = "mysql", feature = "sqlite"))]
    pub(crate) fn new(table_prefix: Option<&str>, schema: Option<&str>) -> Result<Self, Error> {
        let is_name_char = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        if table_prefix.is_some_and(|prefix| prefix.is_empty() || !prefix.chars().all(is_name_char))
        {
            return Err(Error::InvalidTablePrefix);
        }
        if schema.is_some_and(|schema| {
            !schema.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                || !schema.chars().all(is_name_char)
        }) {
            return Err(Error::InvalidSchema);
        }
        Ok(Self {
            table_prefix: table_prefix.map(str::to_string),
            schema: schema.map(str::to_string),
        })
    }

    /// Table prefix, if any
    pub(crate) fn table_prefix(&self) -> Option<&str> {
        self.table_prefix.as_deref()
    }

    /// Schema the tables live in, if any
    pub(crate) fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    /// Adds the prefix and schema to a table name
    fn qualified(&self, base: &str) -> String {
        let name = self
            .table_prefix
            .as_ref()
            .map_or(base.to_string(), |prefix| format!("_{prefix}{base}"));
        self.schema
            .as_ref()
            .map_or(name.clone(), |schema| format!("{schema}.{name}"))
    }

    /// Name of the migration table
    pub(crate) fn table(&self) -> String {
        self.qualified(DEFAULT_TABLE_NAME)
    }

    /// Name of the meta table
    pub(crate) fn meta_table(&self) -> String {
        self.qualified(DEFAULT_META_TABLE_NAME)
    }

    /// Name of the lock table
    pub(crate) fn lock_table(&self) -> String {
        self.qualified(DEFAULT_LOCK_TABLE_NAME)
    }
}

/// Advisory lock held while a plan runs
#[cfg(any(feature = "postgres", feature = "mysql"))]
#[derive(Debug, Clone)]
pub(crate) struct Lock {
    acquire: String,
    release: String,
}

#[cfg(any(feature = "postgres", feature = "mysql"))]
impl Lock {
    /// Lock from two statements: one takes the lock (waiting until it's free)
    /// and one releases it
    pub(crate) fn new(acquire: impl Into<String>, release: impl Into<String>) -> Self {
        Self {
            acquire: acquire.into(),
            release: release.into(),
        }
    }

    /// Statement that takes the lock
    pub(crate) fn acquire(&self) -> &str {
        &self.acquire
    }

    /// Statement that releases the lock
    pub(crate) fn release(&self) -> &str {
        &self.release
    }
}

/// Settings of the migrator for database `DB`: table names, locking and schema
/// creation, plus the SQL built from them.
///
/// Use [`Dialect::postgres`], [`Dialect::mysql`] or [`Dialect::sqlite`] for the
/// defaults. Use the matching `_with` function to also set a table prefix and
/// schema. These can't be changed after the dialect is built. Settings that
/// only some databases support, such as the advisory lock, are only available
/// on those databases.
pub struct Dialect<DB> {
    names: Names,
    sql: Sql,
    lock_strategy: LockStrategy,
    create_schema: bool,
    database: PhantomData<DB>,
}

impl<DB> Clone for Dialect<DB> {
    fn clone(&self) -> Self {
        Self {
            names: self.names.clone(),
            sql: self.sql.clone(),
            lock_strategy: self.lock_strategy,
            create_schema: self.create_schema,
            database: PhantomData,
        }
    }
}

impl<DB> fmt::Debug for Dialect<DB> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dialect")
            .field("names", &self.names)
            .field("sql", &self.sql)
            .field("lock_strategy", &self.lock_strategy)
            .field("create_schema", &self.create_schema)
            .finish()
    }
}

impl<DB> Dialect<DB> {
    /// Dialect for `names`, with its SQL built once by `build_sql`
    #[cfg(any(feature = "postgres", feature = "mysql", feature = "sqlite"))]
    pub(crate) fn new(names: Names, build_sql: fn(&Names) -> Sql) -> Self {
        let sql = build_sql(&names);
        #[cfg(any(feature = "postgres", feature = "mysql"))]
        let lock_strategy = if sql.lock.is_some() {
            LockStrategy::Advisory
        } else {
            LockStrategy::None
        };
        #[cfg(not(any(feature = "postgres", feature = "mysql")))]
        let lock_strategy = LockStrategy::None;
        Self {
            names,
            sql,
            lock_strategy,
            create_schema: true,
            database: PhantomData,
        }
    }

    /// The SQL the migrator runs
    pub(crate) fn sql(&self) -> &Sql {
        &self.sql
    }

    /// Advisory lock SQL, if that is the chosen lock strategy
    #[cfg(any(feature = "postgres", feature = "mysql"))]
    pub(crate) fn advisory_lock(&self) -> Option<&Lock> {
        self.sql
            .lock
            .as_ref()
            .filter(|_| self.lock_strategy == LockStrategy::Advisory)
    }

    /// SQL that creates the schema, if turned on and the database has a schema
    pub(crate) fn create_schema_statement(&self) -> Option<&str> {
        self.sql
            .create_schema
            .as_deref()
            .filter(|_| self.create_schema)
    }

    /// Name of the table that stores applied migrations
    ///
    /// The name depends on the prefix and schema:
    /// - With schema: `{schema}._sqlx_migrator_migrations`
    /// - With prefix: `_{prefix}_sqlx_migrator_migrations`
    /// - With both: `{schema}._{prefix}_sqlx_migrator_migrations`
    /// - Default: `_sqlx_migrator_migrations`
    #[must_use]
    pub fn table_name(&self) -> String {
        self.names.table()
    }

    /// Name of the meta table, which tracks the migrator's own internal
    /// migrations. Uses the same prefix and schema rules as
    /// [`Dialect::table_name`].
    #[must_use]
    pub fn meta_table_name(&self) -> String {
        self.names.meta_table()
    }

    /// Name of the lock table used by [`LockStrategy::Row`]
    #[must_use]
    pub fn lock_table_name(&self) -> String {
        self.names.lock_table()
    }

    /// How the migrator stops two processes from migrating at the same time
    #[must_use]
    pub fn lock_strategy(&self) -> LockStrategy {
        self.lock_strategy
    }

    /// Sets how the migrator stops two processes from migrating at the same
    /// time
    ///
    /// # Errors
    /// If this database can't use the strategy. This happens when more than
    /// one database feature is on, for example `Advisory` on SQLite
    pub fn set_lock_strategy(mut self, strategy: LockStrategy) -> Result<Self, Error> {
        let supported = match strategy {
            LockStrategy::None | LockStrategy::Row => true,
            #[cfg(any(feature = "postgres", feature = "mysql"))]
            LockStrategy::Advisory => self.sql.lock.is_some(),
            #[cfg(feature = "postgres")]
            LockStrategy::TransactionAdvisory
            | LockStrategy::TableShareUpdateExclusive
            | LockStrategy::TableAccessExclusive => self.sql.transaction_locks.is_some(),
        };
        if !supported {
            return Err(Error::UnsupportedLockStrategy { strategy });
        }
        self.lock_strategy = strategy;
        Ok(self)
    }

    /// Schema the tables are in, if any
    #[must_use]
    pub fn schema(&self) -> Option<&str> {
        self.names.schema()
    }

    /// Table prefix used in the table names, if any
    #[must_use]
    pub fn table_prefix(&self) -> Option<&str> {
        self.names.table_prefix()
    }
}

#[cfg(feature = "postgres")]
impl Dialect<sqlx::Postgres> {
    /// Postgres dialect with the default table names
    #[must_use]
    pub fn postgres() -> Self {
        super::postgres::dialect(Names::default())
    }

    /// Postgres dialect with a table prefix and schema. The schema is created
    /// if it doesn't exist
    ///
    /// # Errors
    /// If the table prefix or schema has characters that aren't allowed
    pub fn postgres_with(table_prefix: Option<&str>, schema: Option<&str>) -> Result<Self, Error> {
        Names::new(table_prefix, schema).map(super::postgres::dialect)
    }

    /// Whether the schema is created (if it doesn't exist) before the tables
    #[must_use]
    pub fn create_schema(&self) -> bool {
        self.create_schema
    }

    /// Sets whether to create the schema if it doesn't exist. Use `false` if
    /// the schema is managed somewhere else, for example when the database user
    /// can't create schemas
    #[must_use]
    pub fn set_create_schema(mut self, create_schema: bool) -> Self {
        self.create_schema = create_schema;
        self
    }
}

#[cfg(feature = "mysql")]
impl Dialect<sqlx::MySql> {
    /// MySQL dialect with the default table names
    #[must_use]
    pub fn mysql() -> Self {
        super::mysql::dialect(Names::default())
    }

    /// MySQL dialect with a table prefix and schema. In MySQL the schema is a
    /// database, and it must already exist
    ///
    /// # Errors
    /// If the table prefix or schema has characters that aren't allowed
    pub fn mysql_with(table_prefix: Option<&str>, schema: Option<&str>) -> Result<Self, Error> {
        Names::new(table_prefix, schema).map(super::mysql::dialect)
    }
}

#[cfg(feature = "sqlite")]
impl Dialect<sqlx::Sqlite> {
    /// `SQLite` dialect with the default table names. `SQLite` already allows
    /// only one writer at a time, so there is no lock by default. Two migrators
    /// running on the same file at once aren't protected
    #[must_use]
    pub fn sqlite() -> Self {
        super::sqlite::dialect(Names::default())
    }

    /// `SQLite` dialect with a table prefix and schema
    ///
    /// # Errors
    /// If the table prefix or schema has characters that aren't allowed
    pub fn sqlite_with(table_prefix: Option<&str>, schema: Option<&str>) -> Result<Self, Error> {
        Names::new(table_prefix, schema).map(super::sqlite::dialect)
    }
}

/// A sqlx database the migrator can run a [`Dialect`] on.
///
/// Implemented for every database that can run plain and bound queries,
/// including Postgres, MySQL and `SQLite`.
#[async_trait::async_trait]
pub trait SupportedDatabase: Database + Send + Sync {
    /// Runs one or more statements that take no values
    async fn execute(connection: &mut Self::Connection, sql: &str) -> Result<(), Error>;

    /// Runs one statement with the given text values, in order
    async fn execute_bound(
        connection: &mut Self::Connection,
        sql: &str,
        binds: &[&str],
    ) -> Result<(), Error>;

    /// Gets the first column of every row as text
    async fn fetch_text(connection: &mut Self::Connection, sql: &str)
    -> Result<Vec<String>, Error>;

    /// Gets the applied migration rows
    async fn fetch_rows(
        connection: &mut Self::Connection,
        sql: &str,
    ) -> Result<Vec<AppliedMigrationSqlRow>, Error>;
}

#[async_trait::async_trait]
impl<DB> SupportedDatabase for DB
where
    DB: Database + Send + Sync,
    DB::Arguments: IntoArguments<DB>,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    for<'q> String: sqlx::Encode<'q, DB> + sqlx::Type<DB>,
    for<'r> (String,): sqlx::FromRow<'r, DB::Row>,
    for<'r> AppliedMigrationSqlRow: sqlx::FromRow<'r, DB::Row>,
{
    async fn execute(connection: &mut Self::Connection, sql: &str) -> Result<(), Error> {
        sqlx::raw_sql(AssertSqlSafe(sql.to_string()))
            .execute(connection)
            .await?;
        Ok(())
    }

    async fn execute_bound(
        connection: &mut Self::Connection,
        sql: &str,
        binds: &[&str],
    ) -> Result<(), Error> {
        let mut query = sqlx::query(AssertSqlSafe(sql.to_string()));
        for bind in binds {
            query = query.bind((*bind).to_string());
        }
        query.execute(connection).await?;
        Ok(())
    }

    async fn fetch_text(
        connection: &mut Self::Connection,
        sql: &str,
    ) -> Result<Vec<String>, Error> {
        let rows: Vec<(String,)> = sqlx::query_as(AssertSqlSafe(sql.to_string()))
            .fetch_all(connection)
            .await?;
        Ok(rows.into_iter().map(|(value,)| value).collect())
    }

    async fn fetch_rows(
        connection: &mut Self::Connection,
        sql: &str,
    ) -> Result<Vec<AppliedMigrationSqlRow>, Error> {
        Ok(sqlx::query_as(AssertSqlSafe(sql.to_string()))
            .fetch_all(connection)
            .await?)
    }
}

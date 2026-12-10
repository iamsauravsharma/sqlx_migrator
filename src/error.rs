//! Errors returned by this library

/// Every error this library can return
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// An error from sqlx
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    /// Any other error, such as one returned by your own operation
    #[error(transparent)]
    Box(#[from] Box<dyn std::error::Error + Send + Sync>),
    /// An input or output error, such as failing to read from the terminal
    #[cfg(feature = "cli")]
    #[error(transparent)]
    StdIo(#[from] std::io::Error),
    /// The command line output could not be turned into JSON
    #[cfg(feature = "json")]
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// The plan could not be built
    #[error("plan error: {message}")]
    PlanError {
        /// What went wrong
        message: String,
    },
    /// The operation can't be reverted because it has no `down`
    #[error("operation is irreversible")]
    IrreversibleOperation,
    /// Some migrations still need to be applied
    #[error("pending migrations exists. Apply pending migrations first")]
    PendingMigrationPresent,
    /// Some migrations are still applied. Revert them first
    #[cfg(feature = "cli")]
    #[error("applied migrations exists. Revert all using revert subcommand")]
    AppliedMigrationExists,
    /// The command needs confirmation, but there is no terminal to ask in
    #[cfg(feature = "cli")]
    #[error(
        "confirmation is required but stdin is not a terminal. Use --force flag to run \
         non-interactively"
    )]
    ConfirmationRequired,
    /// The table prefix has characters other than `a-z`, `0-9` and `_`
    #[error("table prefix name can only contain [a-z0-9_]")]
    InvalidTablePrefix,
    /// The schema name has characters other than `a-z`, `0-9` and `_`, or
    /// starts with a digit
    #[error("schema name can only contain [a-z0-9_] and begin with [a-z_]")]
    InvalidSchema,
    /// Two migrations have the same app and name but are not the same
    #[error("inconsistent migration found for {app} - {name}")]
    InconsistentMigration {
        /// App name of the migration
        app: String,
        /// Name of the migration
        name: String,
    },
    /// A virtual migration has something other than an app and a name. A
    /// virtual migration may only have those two
    #[error("invalid virtual migration")]
    InvalidVirtualMigration,
    /// This database does not support the chosen lock strategy
    #[error("lock strategy {strategy:?} is not supported by this database")]
    UnsupportedLockStrategy {
        /// The lock strategy that was chosen
        strategy: crate::migrator::LockStrategy,
    },
    /// Another run is holding the lock row in the lock table
    #[error(
        "migration lock in {table} is held by another run. If a previous run crashed, delete its \
         row from the lock table"
    )]
    LockHeld {
        /// Name of the lock table
        table: String,
    },
    /// A non atomic migration started but never finished, so the database
    /// may be only partly migrated
    #[error(
        "migration {app} - {name} failed and left the database partly migrated. Fix the database \
         by hand and repair the migration table"
    )]
    FailedMigration {
        /// App name of the migration
        app: String,
        /// Name of the migration
        name: String,
    },
    /// An app has more than one head. A head is a migration that no other
    /// migration in the app comes after. To fix it, make one head depend on
    /// the others
    #[error("app {app} has multiple heads: {}", .heads.join(", "))]
    MultipleHeads {
        /// App name
        app: String,
        /// Names of the app's heads
        heads: Vec<String>,
    },
    /// The migration table was changed by a newer version of this crate.
    /// Upgrade `sqlx_migrator` to use it
    #[error(
        "migration table was changed by internal migration {name} which this version of \
         sqlx_migrator does not know, upgrade sqlx_migrator"
    )]
    UnknownInternalMigration {
        /// Name of the unknown internal migration saved in the database
        name: String,
    },
}

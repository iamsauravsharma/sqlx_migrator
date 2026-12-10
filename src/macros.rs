/// Build a `Vec` that puts each item in a [`Box`]
#[macro_export]
macro_rules! vec_box {
    ($($x:expr),* $(,)?) => (vec![$(Box::new($x)),*]);
}

/// Implement the [Migration](crate::migration::Migration) trait for a type.
///
/// This covers the simple case: app, name, parents and operations. If you need
/// `replaces`, `run_before` or `is_atomic`, implement the
/// [Migration](crate::migration::Migration) trait yourself.
///
/// [`postgres_migration!`](crate::postgres_migration),
/// [`sqlite_migration!`](crate::sqlite_migration) and
/// [`mysql_migration!`](crate::mysql_migration) work the same way, but without
/// the first database argument.
///
/// Arguments, in order:
/// - `$db:ty`: the database type
/// - `$op:ty`: the type to implement the migration for
/// - `$app_name:expr`: the app name
/// - `$migration_name:expr`: the migration name
/// - `$parents:expr`: the parent migrations
/// - `$operations:expr`: the operations
///
/// ```ignore
/// sqlx_migrator::migration!(
///     sqlx::Postgres,
///     FirstMigration,
///     "main",
///     "first_migration",
///     sqlx_migrator::vec_box![],
///     sqlx_migrator::vec_box![FirstOperation]
/// );
/// ```
#[macro_export]
macro_rules! migration {
    (
        $db:ty, $op:ty, $app_name:expr, $migration_name:expr, $parents:expr, $operations:expr $(,)?
    ) => {
        impl $crate::migration::Migration<$db> for $op {
            fn app(&self) -> &str {
                $app_name
            }

            fn name(&self) -> &str {
                $migration_name
            }

            fn parents(&self) -> Vec<Box<dyn $crate::migration::Migration<$db>>> {
                $parents
            }

            fn operations(&self) -> Vec<Box<dyn $crate::operation::Operation<$db>>> {
                $operations
            }
        }
    };
}

/// Build an operation from SQL files, read in at compile time.
///
/// Paths are relative to the file that uses the macro, the same as
/// [`include_str!`].
///
/// Ways to call it:
/// - `include_sql!("sql/0001")` reads `sql/0001.up.sql` and
///   `sql/0001.down.sql`. The operation can be undone.
/// - `include_sql!("a.sql", "b.sql")` or `include_sql!(up: "a.sql", down:
///   "b.sql")` reads the two files you name. The operation can be undone.
/// - `include_sql!(up: "a.sql")` reads only an `up` file. The operation can't
///   be undone.
///
/// ```ignore
/// sqlx_migrator::postgres_migration!(
///     FirstMigration,
///     "main",
///     "first_migration",
///     sqlx_migrator::vec_box![],
///     sqlx_migrator::vec_box![
///         sqlx_migrator::include_sql!("sql/0001"),
///         sqlx_migrator::include_sql!(up: "sql/0001_seed.sql"),
///     ]
/// );
/// ```
#[macro_export]
macro_rules! include_sql {
    (up: $up:literal,down: $down:literal $(,)?) => {
        (include_str!($up), include_str!($down))
    };
    (up: $up:literal $(,)?) => {
        include_str!($up)
    };
    ($up:literal, $down:literal $(,)?) => {
        (include_str!($up), include_str!($down))
    };
    ($base:literal $(,)?) => {
        (
            include_str!(concat!($base, ".up.sql")),
            include_str!(concat!($base, ".down.sql")),
        )
    };
}

/// [`migration`] for `MySql`.
///
/// Takes the same arguments as [`migration`], without the first database
/// argument.
#[macro_export]
#[cfg(feature = "mysql")]
macro_rules! mysql_migration {
    ($($args:tt)*) => {
        $crate::migration!(sqlx::MySql, $($args)*);
    };
}

/// [`migration`] for `Postgres`.
///
/// Takes the same arguments as [`migration`], without the first database
/// argument.
#[macro_export]
#[cfg(feature = "postgres")]
macro_rules! postgres_migration {
    ($($args:tt)*) => {
        $crate::migration!(sqlx::Postgres, $($args)*);
    };
}

/// [`migration`] for `Sqlite`.
///
/// Takes the same arguments as [`migration`], without the first database
/// argument.
#[macro_export]
#[cfg(feature = "sqlite")]
macro_rules! sqlite_migration {
    ($($args:tt)*) => {
        $crate::migration!(sqlx::Sqlite, $($args)*);
    };
}

//! `drop` subcommand
use std::io::Write as _;

use sqlx::Database;

use crate::error::Error;
use crate::migrator::{Migrator, SupportedDatabase};

pub(super) async fn drop_migrations<DB>(
    connection: &mut <DB as Database>::Connection,
    migrator: &Migrator<DB>,
) -> Result<(), Error>
where
    DB: SupportedDatabase,
{
    let mut stdout = std::io::stdout();
    // hold the lock while dropping, so another process can't apply
    // migrations while the table is being dropped
    let mut locked = migrator.lock(connection).await?;
    let result = async {
        let connection = locked.connection();
        if !migrator
            .fetch_applied_migration_from_db(connection)
            .await?
            .is_empty()
        {
            return Err(Error::AppliedMigrationExists);
        }
        migrator.drop_migration_table_if_exists(connection).await?;
        Ok(())
    }
    .await;
    let unlock_result = migrator.unlock(locked, result.is_ok()).await;
    result.and(unlock_result)?;
    // the lock table can't be dropped while we still hold its row
    migrator.drop_lock_table_if_exists(connection).await?;
    writeln!(stdout, "Dropped migrations table")?;
    Ok(())
}

//! Move from another migration tool to `sqlx_migrator`
#![doc = include_str!("../docs/sync.md")]

use sqlx::Database;

use crate::migrator::SupportedDatabase;
use crate::{Error, Migration, Migrator};

/// The old migration tool you are moving from. Pass it to [`Migrator::sync`]
#[async_trait::async_trait]
pub trait OldMigrator<DB>: Send + Sync
where
    DB: Database,
{
    /// Return the migrations the old tool has already applied
    async fn applied_migrations(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<Vec<Box<dyn Migration<DB>>>, Error>;
}

/// A [`Migrator`] can be the old tool too. To rename the migration table or
/// move it to another schema, build a migrator with the old settings and sync
/// from it.
#[async_trait::async_trait]
impl<DB> OldMigrator<DB> for Migrator<DB>
where
    DB: SupportedDatabase,
{
    async fn applied_migrations(
        &self,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<Vec<Box<dyn Migration<DB>>>, Error> {
        let mut applied_list: Vec<Box<dyn Migration<DB>>> = vec![];
        for migration in self.fetch_applied_migration_from_db(connection).await? {
            applied_list.push(Box::new((
                migration.app().to_string(),
                migration.name().to_string(),
            )));
        }
        Ok(applied_list)
    }
}

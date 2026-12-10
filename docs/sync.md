# Moving from another migrator

If your database was migrated with another tool, you can switch without running
the old migrations again:

1. Write a matching migration for each old one.
2. Implement [`OldMigrator`] so it returns the migrations the old tool already
   applied.
3. Call `sync` once before you run the migrator. It marks those migrations as
   applied.

```rust,ignore
use sqlx::Postgres;
use sqlx_migrator::error::Error;
use sqlx_migrator::migration::Migration;
use sqlx_migrator::sync::OldMigrator;

struct SqlxMigrator;

#[async_trait::async_trait]
impl OldMigrator<Postgres> for SqlxMigrator {
    async fn applied_migrations(
        &self,
        connection: &mut sqlx::PgConnection,
    ) -> Result<Vec<Box<dyn Migration<Postgres>>>, Error> {
        let rows: Vec<(i64, String)> =
            sqlx::query_as("SELECT version, description FROM _sqlx_migrations")
                .fetch_all(connection)
                .await?;
        let mut migrations: Vec<Box<dyn Migration<Postgres>>> = vec![];
        for (version, description) in rows {
            migrations.push(Box::new(("main", format!("{version}_{description}"))));
        }
        Ok(migrations)
    }
}

migrator.sync(&mut *conn, &SqlxMigrator).await?;
```

## Renaming the table or schema

A `Migrator` is also an `OldMigrator`. To move to a new table prefix or schema,
build a migrator with the old settings and sync from it.

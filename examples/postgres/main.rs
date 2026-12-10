//! Example for Postgres
use sqlx::Postgres;
use sqlx_migrator::cli::MigrationCommand;
use sqlx_migrator::{Dialect, Migrator};

mod migrations;
#[tokio::main]
async fn main() {
    let uri = std::env::var("POSTGRES_DATABASE_URL").unwrap();
    let pool = sqlx::Pool::<Postgres>::connect(&uri).await.unwrap();
    // the migrator creates the schema if it doesn't exist
    let mut migrator =
        Migrator::new(Dialect::postgres_with(Some("prefix"), Some("random_schema_name")).unwrap());
    migrator.add_migrations(migrations::migrations()).unwrap();
    // There are two ways to run migrations. You can add a command line, as
    // shown below
    let mut conn = pool.acquire().await.unwrap();
    MigrationCommand::parse_and_run(&mut *conn, &migrator)
        .await
        .unwrap();
    // Or you can call the migrator's run function directly
    // migrator
    //     .run(&mut *conn, &sqlx_migrator::migrator::Plan::apply_all())
    //     .await
    //     .unwrap();
    conn.close().await.unwrap();
}

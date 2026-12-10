# Usage

There are two parts:

- An [`Operation`] is one change to the database. `up` makes the change and
  `down` undoes it.
- A [`Migration`] is a named group of operations.

```rust,ignore
use sqlx_migrator::error::Error;
use sqlx_migrator::migration::Migration;
use sqlx_migrator::operation::Operation;

struct CreateSample;

#[async_trait::async_trait]
impl Operation<sqlx::Postgres> for CreateSample {
    async fn up(&self, connection: &mut sqlx::PgConnection) -> Result<(), Error> {
        sqlx::query("CREATE TABLE sample (id INTEGER PRIMARY KEY)")
            .execute(connection)
            .await?;
        Ok(())
    }

    async fn down(&self, connection: &mut sqlx::PgConnection) -> Result<(), Error> {
        sqlx::query("DROP TABLE sample").execute(connection).await?;
        Ok(())
    }
}

struct FirstMigration;

impl Migration<sqlx::Postgres> for FirstMigration {
    fn app(&self) -> &str {
        "main"
    }

    fn name(&self) -> &str {
        "first_migration"
    }

    // `app` + `name` must be unique. Parents run first; a `(app, name)` tuple
    // can stand in for a parent you cannot import.
    fn parents(&self) -> Vec<Box<dyn Migration<sqlx::Postgres>>> {
        vec![]
    }

    fn operations(&self) -> Vec<Box<dyn Operation<sqlx::Postgres>>> {
        vec![Box::new(CreateSample)]
    }
}
```

Each migration needs a unique `app` and `name`. Its parents always run before
it.

## Shortcuts

You don't have to write a struct for every operation:

- `("up sql", "down sql")`: an operation that can be undone.
- `"up sql"`: an operation that can't be undone.
- `include_sql!("path")`: loads SQL from `path.up.sql` and `path.down.sql`.
- `operation::from_fn`: builds an operation from closures.

The `migration!` macros (such as `postgres_migration!`) write the migration for
you. If you need `replaces`, `run_before` or `is_atomic`, implement the
`Migration` trait yourself.

```rust,ignore
sqlx_migrator::postgres_migration!(
    FirstMigration,
    "main",
    "first_migration",
    sqlx_migrator::vec_box![],
    sqlx_migrator::vec_box![
        (
            "CREATE TABLE sample (id INTEGER PRIMARY KEY)",
            "DROP TABLE sample"
        ),
        "INSERT INTO sample (id) VALUES (1)",
        sqlx_migrator::include_sql!("sql/0001"),
    ]
);
```

## Running

Add your migrations to a `Migrator`, then run a plan:

```rust,ignore
use sqlx_migrator::migrator::{Migrator, Plan};

let mut migrator = Migrator::default();
migrator.add_migration(Box::new(FirstMigration)).unwrap();

let report = migrator.run(&mut *conn, &Plan::apply_all()).await.unwrap();
migrator.run(&mut *conn, &Plan::revert_all()).await.unwrap();
```

A [`Plan`](crate::migrator::Plan) can apply or revert everything, one app, one
migration or a set number of migrations.

Use `.grouped(true)` to run the whole plan in one transaction. Then either every
migration runs or none of them do. Every migration in the plan must be atomic
for this.

## One head per app

The head of an app is its last migration, the one no other migration in the
app comes after. Each app must have exactly one head.

If two people add migrations at the same time, the app can end up with two
heads. `run` then fails with `Error::MultipleHeads`. To fix it, make one of the
new migrations a parent of the other. `Migrator::heads` shows the current heads.

Progress is logged with `tracing`.

## Migration table

The migrator keeps track of applied migrations in a table named
`_sqlx_migrator_migrations`. It creates this table and keeps it up to date on
its own. To add a prefix or use a schema, use `Dialect::postgres_with` (or the
same function for your database).

Each row stores:

- `app` and `name`: which migration it is.
- `applied_time`: when it was applied.
- `success`: whether it finished.
- `execution_time_ns`: how long it took, in nanoseconds.
- `batch`: the run that applied it. Migrations applied in the same run share
  the same batch.

## Failed migrations

Atomic migrations run inside a transaction. If one fails, nothing changes and
no row is left behind.

Non atomic migrations are saved as failed before they start, and marked as
successful when they finish. If one fails halfway, the database may be only
partly changed. The migrator then refuses to run with `Error::FailedMigration`
until you:

1. Fix the database by hand.
2. Run `repair` to remove the failed row.

## Locking

A lock stops two processes from running migrations at the same time. Pick one
with `Dialect::set_lock_strategy`:

| `LockStrategy` | What it does |
| --- | --- |
| `Advisory` | Locks the connection. Default on Postgres and MySQL. |
| `None` | No lock. Default on SQLite. |
| `Row` | Adds a row to `_sqlx_migrator_lock`. Works on every database. |
| `TransactionAdvisory` | Postgres only. Runs the whole plan in one transaction, so every migration must be atomic. |
| `TableShareUpdateExclusive` | Postgres only. Same as above, and also locks the table. Others can still read it. |
| `TableAccessExclusive` | Postgres only. Same as above, but others can't read the table either. |

```rust,ignore
use sqlx::Postgres;
use sqlx_migrator::migrator::LockStrategy;
use sqlx_migrator::{Dialect, Migrator};

let dialect = Dialect::postgres()
    .set_lock_strategy(LockStrategy::Row)
    .unwrap();
let migrator = Migrator::<Postgres>::new(dialect);
```

## MySQL

MySQL saves most schema changes (such as `CREATE TABLE`) right away, even inside
a transaction. So on MySQL, a failed atomic migration or a failed grouped plan
(`Plan::grouped`) can't be fully rolled back.

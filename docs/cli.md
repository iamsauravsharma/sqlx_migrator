# Subcommands

Add a command line to your app with one call:

```rust,ignore
use sqlx_migrator::cli::MigrationCommand;

MigrationCommand::parse_and_run(&mut *conn, &migrator).await?;
```

| Subcommand | What it does |
| --- | --- |
| `apply` | Applies migrations that haven't run yet. |
| `revert` | Undoes the last migration. |
| `redo` | Undoes the last migration, then applies it again. |
| `heads` | Shows the last migration of each app. Fails if an app has more than one. |
| `list` | Shows every migration with its status, batch and applied time. |
| `repair` | Removes failed rows. Run it after you fix the database. |
| `prune` | Removes rows for migrations that are no longer in your code. |
| `drop` | Deletes the migration table. Everything must be reverted first. |

## Common options

Both `apply` and `revert` take:

- `--app`: stop once this app is done.
- `--migration`: stop at this migration. Use it together with `--app`.
- `--count`: run only this many migrations.
- `--plan`: show what would run, without running it.
- `--fake`: update the migration table without running the migrations.
- `--grouped`: run everything in one transaction, so it all works or nothing
  changes.

`apply` also has:

- `--check`: fail if any migration still needs to run.

`revert` also has:

- `--all`: undo every migration.
- `--last-batch`: undo the migrations from the last run.

With the `json` feature, `list`, `apply --plan` and `revert --plan` can print
JSON with `--format json`.

Some commands ask for confirmation, which needs a terminal. In scripts, pass
`--force` to skip the question.

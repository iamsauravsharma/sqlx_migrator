//! Command line for running migrations
//!
//! You can use it in two ways:
//!
//! - On its own: call `MigrationCommand::parse_and_run`.
//! - Inside your own clap app: add `MigrationCommand` to your subcommand enum,
//!   then call `run` on it.
//! ```rust,no_run
//! #[derive(clap::Parser)]
//! struct Cli {
//!     #[command(subcommand)]
//!     sub_command: CliSubcommand,
//! }
//!
//! #[derive(clap::Subcommand)]
//! enum CliSubcommand {
//!     #[command()]
//!     Migrator(sqlx_migrator::cli::MigrationCommand),
//! }
//! ```
#![doc = include_str!("../../docs/cli.md")]
use clap::{Parser, Subcommand};
use sqlx::Database;

use self::apply::Apply;
use self::heads::Heads;
use self::list::List;
use self::prune::Prune;
use self::redo::Redo;
use self::repair::Repair;
use self::revert::Revert;
use crate::error::Error;
use crate::migrator::{Migrator, SupportedDatabase};

mod apply;
mod drop;
mod heads;
mod list;
mod output;
mod prune;
mod redo;
mod repair;
mod revert;
#[cfg(test)]
mod tests;

/// Command line for applying, reverting and checking migrations
#[derive(Parser, Debug)]
pub struct MigrationCommand {
    #[command(subcommand)]
    sub_command: SubCommand,
}

impl MigrationCommand {
    /// Read [`MigrationCommand`] from the command line arguments and run it
    ///
    /// # Errors
    /// When the command fails
    pub async fn parse_and_run<DB>(
        connection: &mut <DB as Database>::Connection,
        migrator: &Migrator<DB>,
    ) -> Result<(), Error>
    where
        DB: SupportedDatabase,
    {
        let migration_command = Self::parse();
        migration_command.run(connection, migrator).await
    }

    /// Run the command
    ///
    /// # Errors
    /// When the command fails
    pub async fn run<DB>(
        &self,
        connection: &mut <DB as Database>::Connection,
        migrator: &Migrator<DB>,
    ) -> Result<(), Error>
    where
        DB: SupportedDatabase,
    {
        self.sub_command
            .handle_subcommand(migrator, connection)
            .await?;
        Ok(())
    }
}

#[derive(Subcommand, Debug)]
enum SubCommand {
    /// Apply migrations that haven't run yet
    Apply(Apply),
    /// Delete the migration table. Fails unless every migration is reverted
    Drop,
    /// Show the last migration of every app. Fails if an app has more than one
    Heads(Heads),
    /// List every migration with its status, and when it was applied
    List(List),
    /// Remove rows from the migration table for migrations that are no longer
    /// in your code
    Prune(Prune),
    /// Undo the last applied migration, then apply it again
    Redo(Redo),
    /// Remove failed migrations from the migration table so they can run
    /// again. Fix the database by hand first
    Repair(Repair),
    /// Undo migrations. Undoes only the last one by default
    Revert(Revert),
}

impl SubCommand {
    async fn handle_subcommand<DB>(
        &self,
        migrator: &Migrator<DB>,
        connection: &mut <DB as Database>::Connection,
    ) -> Result<(), Error>
    where
        DB: SupportedDatabase,
    {
        match self {
            SubCommand::Apply(apply) => apply.run(connection, migrator).await?,
            SubCommand::Drop => drop::drop_migrations(connection, migrator).await?,
            SubCommand::Heads(_) => heads::run(migrator)?,
            SubCommand::List(list) => list.run(connection, migrator).await?,
            SubCommand::Prune(prune) => prune.run(connection, migrator).await?,
            SubCommand::Redo(redo) => redo.run(connection, migrator).await?,
            SubCommand::Repair(repair) => repair.run(connection, migrator).await?,
            SubCommand::Revert(revert) => revert.run(connection, migrator).await?,
        }
        Ok(())
    }
}

//! `heads` subcommand
use std::io::Write as _;

use clap::Parser;

use super::output::render_table;
use crate::error::Error;
use crate::migrator::{Migrator, SupportedDatabase};

#[derive(Parser, Debug)]
pub(super) struct Heads;

/// Print the last migration (head) of every app. Fails if an app has more
/// than one
pub(super) fn run<DB>(migrator: &Migrator<DB>) -> Result<(), Error>
where
    DB: SupportedDatabase,
{
    let mut stdout = std::io::stdout();
    let rows = migrator
        .heads()?
        .iter()
        .map(|head| vec![head.app().to_string(), head.name().to_string()])
        .collect::<Vec<_>>();
    writeln!(stdout, "{}", render_table(&["App", "Head"], &rows))?;
    migrator.check_heads()
}

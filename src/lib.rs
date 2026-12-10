#![cfg_attr(docsrs, feature(doc_cfg))]

//! Write sqlx migrations in Rust instead of SQL.
//!
//! The guide below covers [`Operation`], [`Migration`] and [`Migrator`]. For
//! hooks, the command line and moving from another migration tool, see the
//! [`hook`], [`cli`] and [`sync`] modules.
#![doc = include_str!("../docs/guide.md")]

#[cfg(feature = "cli")]
#[doc(inline)]
pub use crate::cli::MigrationCommand;
#[doc(inline)]
pub use crate::error::Error;
#[doc(inline)]
pub use crate::migration::Migration;
#[doc(inline)]
pub use crate::migrator::{Dialect, LockStrategy, Migrator, Plan};
#[doc(inline)]
pub use crate::operation::Operation;

#[cfg(feature = "cli")]
pub mod cli;
pub mod error;
pub mod hook;
mod macros;
pub mod migration;
pub mod migrator;
pub mod operation;
pub mod sync;

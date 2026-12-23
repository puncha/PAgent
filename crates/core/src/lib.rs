//! PAgent core: models, VaultStore, SQLite index, rollover, ordering, checks.

pub mod config;
pub mod db;
pub mod error;
pub mod frontmatter;
pub mod fsutil;
pub mod index;
pub mod labels;
pub mod model;
pub mod scan;
pub mod store;
pub mod timeutil;
pub mod ulid;
pub mod yamlutil;

pub use config::{vault_identity, Config};
pub use error::{AppError, ErrorKind, Result};
pub use model::*;
pub use store::{init_vault, VaultPaths, VaultStore, LABELS_REL, LOCK_TIMEOUT};

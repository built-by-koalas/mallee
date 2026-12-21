//! The review engine: a review read and written in process, kept in the repository's git directory.

pub mod forge;
pub mod model;
pub mod open;
pub mod propose;
pub mod state;
pub mod store;
pub mod verbs;
pub mod write;

pub use model::Review;
pub use store::{Repo, VERSION};

use std::path::Path;

use crate::Result;

/// `mallee review state --json`'s `data` for the review named (else the current one) in the repository at `dir`.
pub fn state(dir: &Path, named: Option<&str>) -> Result<serde_json::Value> {
    let repo = Repo::open(dir)?;
    let slug = repo.slug_for(named)?;
    let r = repo.read(&slug)?;
    Ok(state::state(&repo, &r, false))
}

/// The same for the checkout at `dir`'s own review (`Repo::checkout_review`), None when it has none.
pub fn checkout_state(dir: &Path) -> Result<Option<serde_json::Value>> {
    let repo = Repo::open(dir)?;
    Ok(repo.checkout_review()?.map(|r| state::state(&repo, &r, false)))
}

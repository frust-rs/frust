//! The data layer: plain [`models`], the [`repository`] that hands them out,
//! its one implementation ([`mock`]), and how a model is written ([`format`]).

pub mod format;
pub mod mock;
pub mod models;
pub mod repository;

use frust::use_context;

use self::mock::MockRepository;
use self::repository::Repository;

/// The repository of the tree this is called in: the one `app.rs` provides.
/// Call it where a view model is made, in a component's `init`.
///
/// A tree that was given none gets the sample data, so a test can mount one
/// screen without the app around it.
pub fn repository() -> Repository {
    use_context::<Repository>().unwrap_or(&MockRepository)
}

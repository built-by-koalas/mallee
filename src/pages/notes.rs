//! The notes, and one of them read, edited and compared with an older version. Not written yet: `open` leaves
//! what was there before.
use super::Page;
use crate::App;

/// The list, or one note by its slug and maybe its version.
pub fn open(_app: &mut App, _note: Option<(&str, Option<u64>)>) -> Option<Box<dyn Page>> { None }

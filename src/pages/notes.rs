//! The notes, and one of them read, edited and compared with an older version. Not written yet: `open` leaves
//! what was there before.
use super::Page;
use crate::App;

pub fn open(_app: &mut App, _slug: Option<&str>) -> Option<Box<dyn Page>> { None }

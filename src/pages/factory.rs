//! A factory run set up and started, and one that runs. Not written yet: `open` leaves what was there before.
use super::Page;
use crate::App;

pub fn open(_app: &mut App, _run: Option<&str>) -> Option<Box<dyn Page>> { None }

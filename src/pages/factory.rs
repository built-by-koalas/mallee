//! A factory run set up and started, and one that runs. Not written yet: `open` leaves what was there before, and
//! there are no runs to list.
use std::path::PathBuf;

use super::Page;
use crate::App;

/// The runs as last read, by a thread of this page's; the rest of the app asks them while it draws.
#[derive(Default)]
pub struct Runs;

/// A run's row in its project's list, its agents' panes under it.
pub struct Run {
    pub id: String,
    pub title: String,
    pub state: mallee::sub::State,
    pub agents: Vec<String>,
}

/// What a run asks: a line in the Inbox that opens it, never answered there.
pub struct Ask {
    pub run: String,
    pub title: String,
    pub words: String,
}

pub fn open(_app: &mut App, _run: Option<&str>) -> Option<Box<dyn Page>> { None }

/// Once a turn of the screen's loop, the page open or not. Whether something new was read.
pub fn turn(_app: &mut App) -> bool { false }

pub fn rows(_app: &App, _project: &str) -> Vec<Run> { vec![] }

pub fn asks(_app: &App) -> Vec<Ask> { vec![] }

/// Where a run works; none once that is gone.
pub fn checkout(_app: &App, _run: &str) -> Option<PathBuf> { None }

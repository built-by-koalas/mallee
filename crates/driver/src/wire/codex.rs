//! Not written yet.

use std::path::Path;

use super::{Can, Event, Image, Request, Setting, Start, State, Wire};
use crate::Asks;

pub struct Codex;

const NOT_YET: &str = "mallee doesn't drive this agent over its protocol yet";

impl Wire for Codex {
    fn name(&self) -> &'static str { "codex" }
    fn can(&self, _: &Path) -> Can { Can::default() }
    fn start(&self, _: &Start) -> Result<u32, String> { Err(NOT_YET.into()) }
    fn tell(&self, _: &Path, _: &str, _: &[Image]) -> Result<(), String> { Err(NOT_YET.into()) }
    fn stop_turn(&self, _: &Path) -> Result<(), String> { Err(NOT_YET.into()) }
    fn pending(&self, _: &Path) -> Option<Request> { None }
    fn answer(&self, _: &Path, _: &str, _: &Asks, _: &str) -> Result<String, String> { Err(NOT_YET.into()) }
    fn state(&self, _: &Path) -> Option<State> { None }
    fn session(&self, _: &Path) -> Option<String> { None }
    fn settings(&self, _: &Path) -> Vec<Setting> { Vec::new() }
    fn set(&self, _: &Path, _: &str, _: &str) -> Result<(), String> { Err(NOT_YET.into()) }
    fn events(&self, _: &Path, from: u64) -> (Vec<Event>, u64) { (Vec::new(), from) }
    fn last_said(&self, _: &Path) -> String { String::new() }
    fn terminal(&self, _: &Path, _: &str, _: &str) -> Result<Vec<String>, String> { Err(NOT_YET.into()) }
}

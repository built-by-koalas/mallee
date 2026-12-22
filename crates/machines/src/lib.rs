//! mallee-machines: running a program here or on another machine, and the machines one knows. One
//! `Where` says where: this computer, or a machine by a protocol (ssh now). Every way of running
//! (`Tool::capture`, `combined`, `status`, `stream`, `interactive`, `detached`) goes through one
//! match over it, so what calls this never knows one protocol from another.
//!
//!   run       `Where`, `Tool` and its ways of running, `Error`, `halt`/`resume`
//!   machines  mallee's runtimes file (`<mallee config>/runtimes.json`): `Machine`, `Store`, `probe`
//!   reach     whether a machine answers, how fast, its system and tools, how busy it is

pub mod machines;
pub mod reach;
pub mod run;

pub use machines::{LOCAL, Machine, Store, probe};
pub use reach::{Examined, Health, PATH, Reach, ReachState, diagnose, examine, health, reached};
pub use run::{Error, Failure, Tool, Where};

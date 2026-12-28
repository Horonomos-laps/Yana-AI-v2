//! Local capabilities: what an agent may do on this machine, and the records that decide
//! whether it may do it without asking.
//!
//! Imported in steps from the original repository at commit `ef588ab2`. A module is listed here
//! only when it is complete and tested.

mod bounded_read;
pub mod command;
pub mod config_trust;
mod envelope;
pub mod error;
pub mod evidence;
pub mod lease;
pub mod program_path;
pub mod repo;
pub mod untrusted;

pub use error::CapabilityError;

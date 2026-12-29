//! Local capabilities: what an agent may do on this machine, and the records that decide
//! whether it may do it without asking.
//!
//! Imported in steps from the original repository at commit `ef588ab2`. A module is listed here
//! only when it is complete and tested.

mod bounded_read;
pub mod command;
mod command_execution;
pub mod command_isolation;
pub mod config_trust;
pub mod config_write;
pub(crate) mod dir_handle;
pub mod egress;
mod envelope;
pub mod error;
pub mod evidence;
pub mod file_mutation;
pub mod file_patch;
pub mod git;
pub mod harness;
pub mod lease;
pub mod lsp_config;
pub mod mcp_config;
pub mod mcp_disclosure;
pub mod patch;
pub mod program_path;
pub mod registry;
pub mod repo;
mod server_list;
mod swap_point;
pub mod system;
pub mod untrusted;
pub mod web_search;

pub use command_execution::{execute_command, CommandOutcome, COMMANDS_ARE_ISOLATED};
pub use error::CapabilityError;
pub use git::{git_diff, git_diff_path, git_status};
pub use system::host_summary;

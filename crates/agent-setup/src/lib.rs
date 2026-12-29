//! What coding agents need from the app on this computer: the `librelog` command, the
//! skill that teaches it, and the guide in the data folder.

pub mod cli;
mod guide;
pub mod skills;

pub use guide::write_agents_file;

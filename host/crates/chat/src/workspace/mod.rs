//! What the workspace panels (Files, Changes, Terminal) read from the host beyond the chat itself
//! (contract §4.4, §4.5): the conversation's project folder ([`files`]) and its routes ([`routes`]),
//! the commands a job ran and their output ([`commands`]), the review, undo and redo of its jobs
//! ([`undo`]), how a terminal's shell starts ([`shell`]), the git repositories under the person's
//! folders ([`repositories`]), and git in the project folders ([`git`]).

pub mod commands;
pub mod files;
pub mod git;
pub mod repositories;
pub mod routes;
pub mod shell;
pub mod undo;

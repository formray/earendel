//! Earendel's own chat backend (docs/0.5.0/chat-protocol.md): conversations, messages, attachments,
//! jobs and approvals in one SQLite store, served at `/earendel/chat/v1` with a typed event stream.
//! The host gives it a [`service::Runner`] (Arc's agentic loop) and mounts [`api`] in its server.

pub mod api;
pub mod attachments;
pub mod composer;
#[cfg(feature = "ts")]
pub mod contract;
pub mod controls;
pub mod documents;
pub mod http;
pub mod import;
pub mod model;
pub mod page;
pub mod service;
pub mod store;
pub mod terminal;
pub mod token;
pub mod voice_log;
pub mod workspace;

pub use terminal::assignments::connector_bridge::delegate_connector_stdio;
pub use terminal::assignments::scoped::{DelegateScope, DelegateTools, ASTRA};
pub use api::{Body, Reply, Request, BASE};
pub use service::{
    AppLanguage, Ask, ChatService, Config, FencedTerminal, Greeter, JobJournal, JobSink, MemoryLine, Listener, PersonMemory, Runner, Speaker, TerminalFence, TurnEnd, TurnFuture,
    TurnInput, TurnOptions, TurnSink, UndoRefused, ProjectGit, GitRefused,
};

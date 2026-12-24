//! mxp core: a lazy MCP gateway. Servers stay cold until a call needs them.
//!
//! `config` manifest, `child` one server process (states, deadlines, heartbeat), `catalog` tool names on disk
//! plus fuzzy search, `hub` the operations, `gateway` the MCP face (4 tools), `rest` the local HTTP face, `daemon`
//! the link from a client session's gateway to the one background process that holds the hub.

pub mod activity;
pub mod agents;
pub mod audit;
pub mod catalog;
pub mod chain;
pub mod child;
pub mod config;
pub mod daemon;
pub mod gateway;
pub mod hub;
pub mod nudge;
pub mod rest;
pub mod rules;
pub mod stats;

//! Manifest: which child servers exist and how they are run. TOML, one `[[server]]` per child.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Config {
    #[serde(default)]
    pub rest: RestCfg,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub isolation: Isolation,
    #[serde(default)]
    pub gate: Gate,
    #[serde(default)]
    pub server: Vec<ServerCfg>,
}

/// The name of the server the daemon itself provides (tool `mxp.agents`); no configured server may use it.
pub const BUILTIN: &str = "mxp";

/// What a call without a registered agent id meets: `off` ignores the id, `log` lets the call through and marks it in
/// the audit (default), `require` refuses it with a message that says how to register.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum AgentMode {
    Off,
    #[default]
    Log,
    Require,
}

impl AgentMode {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentMode::Off => "off",
            AgentMode::Log => "log",
            AgentMode::Require => "require",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Gate {
    #[serde(default)]
    pub agents: AgentMode,
}

/// How each tier is run. `wrap` is an argv prefix put in front of the server command, so any isolation
/// layer that can run "this command, MCP on its stdio" plugs in: bubblewrap, firejail, a microVM launcher
/// (Firecracker/MXC image for vetted servers, another for untrusted ones). No wrap: trusted runs directly,
/// untrusted uses the built-in bubblewrap profile.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Isolation {
    #[serde(default)]
    pub trusted: TierRun,
    #[serde(default)]
    pub untrusted: TierRun,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct TierRun {
    #[serde(default)]
    pub wrap: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RestCfg {
    /// "127.0.0.1:9191"; the next ports are tried when it is taken. "off" disables REST.
    #[serde(default = "d_listen")]
    pub listen: String,
}
impl Default for RestCfg {
    fn default() -> Self {
        Self { listen: d_listen() }
    }
}
fn d_listen() -> String {
    "127.0.0.1:9191".into()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Limits {
    /// A result text longer than this is written to a file and cut in the answer.
    #[serde(default = "d_inline")]
    pub inline_bytes: usize,
    /// How often idle children are asked whether they still answer.
    #[serde(default = "d_beat")]
    pub heartbeat_s: u64,
    /// A child that does not answer a heartbeat within this time is marked hung and killed.
    #[serde(default = "d_beat_to")]
    pub heartbeat_timeout_s: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self { inline_bytes: d_inline(), heartbeat_s: d_beat(), heartbeat_timeout_s: d_beat_to() }
    }
}
fn d_inline() -> usize {
    24 * 1024
}
fn d_beat() -> u64 {
    20
}
fn d_beat_to() -> u64 {
    5
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    #[default]
    Trusted,
    /// Runs under bubblewrap: $HOME hidden, no network unless `net`, only `ro`/`rw` paths visible.
    Untrusted,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ToolHint {
    pub name: String,
    #[serde(default)]
    pub about: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerCfg {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub tier: Tier,
    /// One line about the whole server; shown in `search` and `status`.
    #[serde(default)]
    pub about: String,
    /// Seconds without a call before the child is stopped (0 = never).
    #[serde(default = "d_idle")]
    pub idle_s: u64,
    #[serde(default = "d_call")]
    pub call_timeout_s: u64,
    #[serde(default = "d_start")]
    pub start_timeout_s: u64,
    /// Own wrapper for this server only (overrides the tier's `wrap`).
    #[serde(default)]
    pub wrap: Vec<String>,
    /// Untrusted only: allow network.
    #[serde(default)]
    pub net: bool,
    /// Untrusted only: paths visible read-only / read-write inside the sandbox.
    #[serde(default)]
    pub ro: Vec<PathBuf>,
    #[serde(default)]
    pub rw: Vec<PathBuf>,
    /// Tools known without starting the child (name + one line); real list is read on first start.
    #[serde(default)]
    pub tools: Vec<ToolHint>,
    /// A JSON file the adapter ships with its tool list (`{"tools":[...]}` or a bare array, MCP `tools/list` shape).
    /// Read without starting the child, so `search`, `describe` and the dashboard know the tools while it is cold.
    /// Write it with `mxp manifest SERVER FILE`. Absolute, or relative to `cwd`.
    #[serde(default)]
    pub manifest: Option<PathBuf>,
    /// A JavaScript file that becomes a tab of its own in the dashboard (see README, "Widgets"). Absolute, or relative
    /// to `cwd`. Runs in a sandboxed frame and can only call this server's tools.
    #[serde(default)]
    pub widget: Option<PathBuf>,
}
fn d_idle() -> u64 {
    300
}
fn d_call() -> u64 {
    60
}
fn d_start() -> u64 {
    20
}

pub fn config_path() -> PathBuf {
    std::env::var_os("MXP_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::config_dir().unwrap_or_default().join("mxp/servers.toml"))
}

pub fn state_dir() -> PathBuf {
    std::env::var_os("MXP_STATE")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::state_dir().or_else(dirs::data_local_dir).unwrap_or_default().join("mxp"))
}

impl Config {
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let c: Config = toml::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        let mut seen = std::collections::HashSet::new();
        for s in &c.server {
            anyhow::ensure!(!s.name.is_empty() && !s.name.contains(['.', ' ', '/']), "bad server name {:?}", s.name);
            anyhow::ensure!(s.name != BUILTIN, "server name {BUILTIN:?} is reserved for the built-in tools (mxp.agents)");
            anyhow::ensure!(seen.insert(&s.name), "duplicate server {:?}", s.name);
        }
        Ok(c)
    }
}

/// FNV-1a, stable across runs (std's hasher is not promised to be).
pub fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(n: &str, text: &str) -> anyhow::Result<Config> {
        let p = std::env::temp_dir().join(format!("mxp-config-{n}-{}.toml", std::process::id()));
        std::fs::write(&p, text).unwrap();
        Config::load(&p)
    }

    #[test]
    fn the_gate_defaults_to_log_and_reads_the_three_modes() {
        assert_eq!(Config::default().gate.agents, AgentMode::Log);
        assert_eq!(load("none", "[rest]\nlisten = \"off\"\n").unwrap().gate.agents, AgentMode::Log);
        for (w, m) in [("off", AgentMode::Off), ("log", AgentMode::Log), ("require", AgentMode::Require)] {
            assert_eq!(load(w, &format!("[gate]\nagents = \"{w}\"\n")).unwrap().gate.agents, m);
        }
        assert!(load("bad", "[gate]\nagents = \"strict\"\n").is_err(), "a typo does not silently open or close the gate");
    }

    #[test]
    fn the_server_name_mxp_is_reserved_for_the_built_in_tools() {
        let e = load("res", "[[server]]\nname = \"mxp\"\ncommand = \"x\"\n").unwrap_err().to_string();
        assert!(e.contains("mxp") && e.contains("reserved"), "{e}");
        assert!(load("ok", "[[server]]\nname = \"mxp2\"\ncommand = \"x\"\n").is_ok());
    }
}

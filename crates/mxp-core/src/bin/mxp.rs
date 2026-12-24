use mxp_core::{config, daemon, gateway::{Backend, Gateway}, hub::Hub, rest};
use rmcp::{ServiceExt, transport::stdio};

// Two workers: the hub only waits on pipes, sockets and sqlite, and every extra worker is a thread and an allocator arena
// in the daemon and in each client session (12 cores meant 12 of each).
#[tokio::main(worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    // `mxp manifest SERVER [FILE]`: start that server once, write its tool list as the adapter's manifest
    if std::env::args().nth(1).as_deref() == Some("manifest") {
        let server = std::env::args().nth(2).ok_or_else(|| anyhow::anyhow!("usage: mxp manifest SERVER [FILE]"))?;
        let cfg = config::Config::load(&config::config_path())?;
        let hub = Hub::new(cfg, config::state_dir());
        hub.index(&server).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        let tools: Vec<serde_json::Value> = hub.catalog.read().unwrap().servers.get(&server).map(|s| s.tools.iter().filter_map(|t| t.tool.clone()).collect()).unwrap_or_default();
        let text = serde_json::to_string_pretty(&serde_json::json!({ "tools": tools }))? + "\n";
        match std::env::args().nth(3) {
            Some(f) => {
                std::fs::write(&f, text)?;
                eprintln!("{} tools -> {f}", tools.len());
            }
            None => print!("{text}"),
        }
        return Ok(());
    }
    // `mxp --serve [CONFIG]`: no MCP on stdio, only the REST API and dashboard, for a background process
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let serve_only = args.first().is_some_and(|a| a == "--serve");
    if serve_only {
        args.remove(0);
    }
    let path = args.first().map(Into::into).unwrap_or_else(config::config_path);
    let dir = config::state_dir();
    // A client session's gateway is a thin client of the one daemon (started on demand), so every session shares
    // the same servers, call log and dashboard. MXP_INPROCESS=1 keeps the hub in this process instead.
    if !serve_only && std::env::var_os("MXP_INPROCESS").is_none() {
        let given = args.first().map(std::path::PathBuf::from);
        if let Some(link) = daemon::Link::ensure(&dir, given.as_deref()).await {
            let svc = Gateway { backend: Backend::Remote(std::sync::Arc::new(daemon::Remote::new(dir, given, link))) }.serve(stdio()).await?;
            svc.waiting().await?;
            return Ok(());
        }
        eprintln!("mxp: no daemon could be started, serving from this process");
    }
    // two daemons would be two memories: the first one holds the lock, the second leaves
    let _lock = if serve_only {
        match daemon::lock_daemon(&dir) {
            Some(l) => Some(l),
            None => {
                let held = daemon::live_rest(&dir).map(|(pid, port)| format!(" (pid {pid}, REST on port {port})")).unwrap_or_default();
                anyhow::bail!("a daemon already runs for the state folder {}{held}; not starting a second one (two daemons would be two memories)", dir.display());
            }
        }
    } else {
        None
    };
    let cfg = config::Config::load(&path)?;
    let hub = Hub::new(cfg, dir);
    hub.watch_config(path.clone());
    hub.start_background();
    if let Some(p) = rest::serve_as(hub.clone(), serve_only).await {
        eprintln!("mxp: REST on http://127.0.0.1:{p}/");
    }
    if serve_only {
        std::future::pending::<()>().await;
    }
    let svc = Gateway { backend: Backend::Local(hub) }.serve(stdio()).await?;
    svc.waiting().await?;
    Ok(())
}

use mxp_core::{config, gateway::Gateway, hub::Hub, rest};
use rmcp::{ServiceExt, transport::stdio};

#[tokio::main]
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
    let cfg = config::Config::load(&path)?;
    let hub = Hub::new(cfg, config::state_dir());
    hub.watch_config(path.clone());
    hub.start_background();
    if let Some(p) = rest::serve(hub.clone()).await {
        eprintln!("mxp: REST on http://127.0.0.1:{p}/");
    }
    if serve_only {
        std::future::pending::<()>().await;
    }
    let svc = Gateway { hub }.serve(stdio()).await?;
    svc.waiting().await?;
    Ok(())
}

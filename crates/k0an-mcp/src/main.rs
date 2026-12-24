//! k0an-mcp: k0an's MCP tool server, served over stdio to the Prism runtime
//! through the k0an plugin's mcp.json.

mod alerts;
mod checks;
mod docs;
mod kube_access;
mod msr;
mod output;
mod server;
mod status;
mod writes;

use rmcp::ServiceExt;
use rmcp::transport::stdio;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // stdout is the MCP channel; logs go to stderr only.
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_env("K0AN_MCP_LOG").unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    if std::env::args().any(|a| a == "--version") {
        println!("k0an-mcp {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let service = server::K0an::new().serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}

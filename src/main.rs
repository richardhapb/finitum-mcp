//! `finitum-mcp` -- an MCP server (stdio) over a Finitum instance's API.
//!
//! Configure with `FINITUM_URL`, `FINITUM_API_KEY` (or `FINITUM_API_KEY_FILE`)
//! and optionally `FINITUM_READ_ONLY=1`. See the README.

use anyhow::Result;
use rmcp::{ServiceExt, transport::stdio};

mod client;
mod config;
mod server;

use client::FinitumClient;
use config::Config;
use server::FinitumServer;

#[tokio::main]
async fn main() -> Result<()> {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("finitum-mcp {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let config = Config::from_env()?;
    // stdout is the MCP channel; diagnostics go to stderr.
    eprintln!(
        "finitum-mcp: {} (read_only={})",
        config.base_url, config.read_only
    );
    let service = FinitumServer::new(FinitumClient::new(config)?)
        .serve(stdio())
        .await?;
    service.waiting().await?;
    Ok(())
}

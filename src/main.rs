mod api;
mod cli;
mod db;
mod error;
mod guide;
mod mcp;
mod model;
mod schema;
mod service;
mod storage;
mod util;
mod webui;

use clap::Parser;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let cli = cli::Cli::parse();
    cli::dispatch(cli).await
}

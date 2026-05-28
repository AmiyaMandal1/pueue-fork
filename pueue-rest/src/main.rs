use std::net::SocketAddr;

use pueue_rest::{AppState, build_router};
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("pueue_rest=info,tower_http=info,axum=info")),
        )
        .with_target(true)
        .init();

    let config_path = std::env::var_os("PUEUE_REST_CONFIG").map(std::path::PathBuf::from);
    info!(?config_path, "loading config");
    let state = AppState::load_from(config_path)?;
    let app = build_router(state);

    let addr: SocketAddr = std::env::var("PUEUE_REST_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:6680".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!(%addr, "pueue-rest listening");
    axum::serve(listener, app).await?;
    Ok(())
}

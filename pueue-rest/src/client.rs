use pueue_lib::{Client, Settings, network::socket::ConnectionSettings, secret::read_shared_secret};
use tracing::{debug, info, instrument};

use crate::error::{AppError, AppResult};

#[derive(Clone)]
pub struct AppState {
    pub settings: Settings,
    pub secret: Vec<u8>,
}

impl AppState {
    pub fn load() -> AppResult<Self> {
        Self::load_from(None)
    }

    #[instrument(skip_all, fields(config = ?config_path))]
    pub fn load_from(config_path: Option<std::path::PathBuf>) -> AppResult<Self> {
        let (settings, used) =
            Settings::read(&config_path).map_err(|e| AppError::Daemon(e.to_string()))?;
        info!(?used, "loaded settings");
        let secret_path = settings.shared.shared_secret_path();
        debug!(?secret_path, "reading shared secret");
        let secret = read_shared_secret(&secret_path)
            .map_err(|e| AppError::Daemon(e.to_string()))?;
        Ok(AppState { settings, secret })
    }

    #[instrument(skip(self))]
    pub async fn connect(&self) -> AppResult<Client> {
        let conn = ConnectionSettings::try_from(self.settings.shared.clone())
            .map_err(|e| AppError::Daemon(e.to_string()))?;
        debug!("connecting to daemon");
        let client = Client::new(conn, &self.secret, false)
            .await
            .map_err(|e| AppError::Daemon(e.to_string()))?;
        debug!(daemon_version = %client.daemon_version(), "daemon handshake ok");
        Ok(client)
    }
}

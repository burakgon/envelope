//! Keeps the session on Android: in a file, sealed with a key that never
//! leaves the phone's hardware.

use std::io::ErrorKind;
use std::path::PathBuf;

use async_trait::async_trait;
use envelope_client::Keep;
use envelope_phone::{Phone, phone};
use tauri::AppHandle;

use crate::here;

pub struct Sealed {
    phone: Phone,
    file: PathBuf,
}

impl Sealed {
    pub fn new(app: &AppHandle, file: PathBuf) -> Sealed {
        Sealed {
            phone: phone(app),
            file,
        }
    }
}

#[async_trait]
impl Keep for Sealed {
    async fn load(&self) -> Result<Option<String>, String> {
        let sealed = match tokio::fs::read_to_string(&self.file).await {
            Ok(sealed) => sealed,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        self.phone.unseal(&sealed).await.map_err(|e| e.to_string())
    }

    async fn save(&self, session: &str) -> Result<(), String> {
        let sealed = self.phone.seal(session).await.map_err(|e| e.to_string())?;
        let file = self.file.clone();
        tokio::task::spawn_blocking(move || here::write(&file, sealed.as_bytes()))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }

    async fn clear(&self) -> Result<(), String> {
        match tokio::fs::remove_file(&self.file).await {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

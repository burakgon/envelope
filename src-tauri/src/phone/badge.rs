//! The unread count on Envelope's icon.

use tauri::AppHandle;

pub async fn show(app: &AppHandle, count: i64) {
    envelope_phone::phone(app).badge(count);
}

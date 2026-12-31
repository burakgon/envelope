//! The Keychain of macOS and iOS, where the session is an item of its own that
//! only Envelope may read: also the next one, as it is signed by the same
//! makers.

#[cfg(target_os = "ios")]
use security_framework::access_control::SecAccessControl;
use security_framework::base::Error;
use security_framework::passwords::{
    PasswordOptions, delete_generic_password, generic_password, set_generic_password_options,
};

use super::{NAME, Result};

/// Whose it is. The person finds it as "Envelope".
const SERVICE: &str = "io.github.burakgon.Envelope";
/// `errSecItemNotFound`.
const NOT_THERE: i32 = -25300;

pub struct Ring(());

impl Ring {
    /// Every device of Apple's has one.
    pub async fn open() -> Option<Ring> {
        Some(Ring(()))
    }

    pub async fn load(&self) -> Result<Option<String>> {
        aside(|| match generic_password(item()) {
            Ok(session) => Ok(Some(String::from_utf8_lossy(&session).into_owned())),
            Err(e) if e.code() == NOT_THERE => Ok(None),
            Err(e) => Err(refused(e)),
        })
        .await
    }

    pub async fn save(&self, session: &str) -> Result<()> {
        let session = session.to_owned();
        aside(move || {
            let mut item = item();
            item.set_label("Envelope");
            #[cfg(target_os = "ios")]
            item.set_access_control(also_while_locked().map_err(refused)?);
            set_generic_password_options(session.as_bytes(), item).map_err(refused)
        })
        .await
    }

    pub async fn clear(&self) -> Result<()> {
        aside(|| match delete_generic_password(SERVICE, NAME) {
            Err(e) if e.code() != NOT_THERE => Err(refused(e)),
            _ => Ok(()),
        })
        .await
    }
}

fn item() -> PasswordOptions {
    PasswordOptions::new_generic_password(SERVICE, NAME)
}

/// The phone lies locked most of the time, and Envelope looks for new mail
/// then, too. A session is one device's: no copy of it goes to another one
/// with a backup.
#[cfg(target_os = "ios")]
fn also_while_locked() -> std::result::Result<SecAccessControl, Error> {
    use security_framework::access_control::ProtectionMode;
    let when = ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly;
    SecAccessControl::create_with_protection(Some(when), 0)
}

/// It may ask the person for a password, and waits as long as that takes.
async fn aside<T: Send + 'static>(does: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(does)
        .await
        .map_err(|e| e.to_string())?
}

fn refused(e: Error) -> String {
    format!("Keychain: {e}")
}

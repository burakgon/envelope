//! Starting Envelope when the user logs in: a login item, which the person
//! finds in System Settings as well.

use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub fn is_enabled() -> bool {
    // SAFETY: about the app that runs; nothing is changed.
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set(enabled: bool) -> Result<(), String> {
    // SAFETY: about the app that runs, which may do this itself.
    unsafe {
        let item = SMAppService::mainAppService();
        if !enabled {
            let there = item.status() != SMAppServiceStatus::NotRegistered
                && item.status() != SMAppServiceStatus::NotFound;
            return match there {
                true => item.unregisterAndReturnError().map_err(|e| said(&e)),
                false => Ok(()),
            };
        }
        let done = item.registerAndReturnError();
        // Turned off in System Settings before: there it is turned on.
        if item.status() == SMAppServiceStatus::RequiresApproval {
            SMAppService::openSystemSettingsLoginItems();
            return Ok(());
        }
        done.map_err(|e| said(&e))
    }
}

fn said(e: &objc2_foundation::NSError) -> String {
    e.localizedDescription().to_string()
}

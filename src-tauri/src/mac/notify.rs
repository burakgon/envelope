//! Notifications of macOS. It keeps them in its Notification Centre, and a
//! click on one comes back here, also when that is what starts Envelope.

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSBundle, NSDictionary, NSError, NSObject, NSObjectProtocol, NSSet, NSString,
    ns_string,
};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationAction,
    UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationDefaultActionIdentifier, UNNotificationDismissActionIdentifier,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use tauri::AppHandle;

use crate::notify::{About, Button, Note, WITH_MAIL, WITH_TASK, act};
use crate::{state, strings};

/// Notifications belong to an app: a program outside of one gets none, and
/// ends if it asks for them.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    let bundle = NSBundle::mainBundle();
    let is_app =
        bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app");
    is_app.then(UNUserNotificationCenter::currentNotificationCenter)
}

/// Hears of clicks from now on. This comes before Envelope has started: a
/// click that started it is told only then.
pub fn listen(app: &AppHandle) {
    let Some(center) = center() else {
        tracing::info!("not started as an app, so there are no notifications");
        return;
    };
    let clicks = Clicks::new(app.clone());
    center.setDelegate(Some(ProtocolObject::from_ref(&*clicks)));
    // The center does not keep it.
    std::mem::forget(clicks);
    put_buttons();
}

/// Asks whether Envelope may show any, once: macOS keeps the answer.
pub fn ask(app: &AppHandle) {
    let wants = |key| state::setting(app, key).and_then(|v| v.as_bool()) != Some(false);
    if ![
        "notifications",
        "calendarNotifications",
        "taskNotifications",
    ]
    .into_iter()
    .any(wants)
    {
        return;
    }
    let Some(center) = center() else { return };
    let answer = RcBlock::new(|allowed: Bool, error: *mut NSError| {
        // SAFETY: an error, or null.
        let error = unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
        tracing::debug!(allowed = allowed.as_bool(), error, "notifications");
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert
            | UNAuthorizationOptions::Sound
            | UNAuthorizationOptions::Badge,
        &answer,
    );
}

/// The two kinds that have buttons.
const KINDS: [(&str, &[Button]); 2] = [("mail", WITH_MAIL), ("task", WITH_TASK)];

/// Tells macOS what the buttons are, in the language of the interface.
pub fn put_buttons() {
    let Some(center) = center() else { return };
    let kinds = KINDS.map(|(kind, buttons)| {
        let actions: Vec<_> = buttons
            .iter()
            .map(|(id, key, english)| {
                UNNotificationAction::actionWithIdentifier_title_options(
                    &NSString::from_str(id),
                    &NSString::from_str(&strings::get(key, english)),
                    // Without opening Envelope.
                    UNNotificationActionOptions::empty(),
                )
            })
            .collect();
        UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
            &NSString::from_str(kind),
            &NSArray::from_retained_slice(&actions),
            &NSArray::new(),
            UNNotificationCategoryOptions::empty(),
        )
    });
    center.setNotificationCategories(&NSSet::from_retained_slice(&kinds));
}

/// Shows one. A later one about the same thing takes its place.
pub fn show(_: &AppHandle, note: Note) {
    let Some(center) = center() else { return };
    let text = |text: &str| NSString::from_str(text);
    let content = UNMutableNotificationContent::new();
    content.setTitle(&text(&note.title));
    if let Some(line) = &note.line {
        content.setSubtitle(&text(line));
    }
    content.setBody(&text(&note.text));
    if note.sound.is_some() {
        content.setSound(Some(&UNNotificationSound::defaultSound()));
    }
    content.setThreadIdentifier(&text(group(note.about)));
    let buttons = note.about.buttons();
    if let Some((kind, _)) = KINDS.iter().find(|(_, those)| *those == buttons) {
        content.setCategoryIdentifier(&text(kind));
    }
    let about = serde_json::to_string(&note.about).unwrap_or_default();
    let about = NSDictionary::from_slices(&[ns_string!("about")], &[&*text(&about)]);
    // SAFETY: a text by a text, which can be kept.
    unsafe { content.setUserInfo(about.cast_unchecked()) };
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &text(&name(note.about)),
        &content,
        None,
    );
    let shown = RcBlock::new(|error: *mut NSError| {
        // SAFETY: an error, or null.
        if let Some(e) = unsafe { error.as_ref() } {
            tracing::debug!("a notification is not shown: {}", e.localizedDescription());
        }
    });
    center.addNotificationRequest_withCompletionHandler(&request, Some(&shown));
}

/// Those of one group lie on one pile.
fn group(about: About) -> &'static str {
    match about {
        About::Mail(_) | About::FollowUp(_) => "mail",
        About::Event { .. } => "calendar",
        About::Task(_) => "tasks",
        About::Envelope => "envelope",
    }
}

fn name(about: About) -> String {
    match about {
        About::Mail(Some(id)) => format!("mail-{id}"),
        About::FollowUp(id) => format!("follow-up-{id}"),
        About::Event { id, start } => format!("event-{id}-{start}"),
        About::Task(id) => format!("task-{id}"),
        // Each says something of its own.
        About::Mail(None) | About::Envelope => {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            format!("at-{}", now.unwrap_or_default().as_millis())
        }
    }
}

define_class!(
    // SAFETY: NSObject asks nothing of what is made from it, and this has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "EnvelopeClicks"]
    #[ivars = AppHandle]
    struct Clicks;

    unsafe impl NSObjectProtocol for Clicks {}

    unsafe impl UNUserNotificationCenterDelegate for Clicks {
        /// Whether it shows while Envelope is in front: whoever makes one has
        /// seen to that (`notify.rs`).
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn comes(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            show: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            show.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(
            &self,
            _: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let action = response.actionIdentifier();
            // SAFETY: these two are texts that are always there.
            let (itself, away) = unsafe {
                (
                    action.isEqualToString(UNNotificationDefaultActionIdentifier),
                    action.isEqualToString(UNNotificationDismissActionIdentifier),
                )
            };
            if !away {
                let about = response.notification().request().content().userInfo();
                let about = about
                    .objectForKey(ns_string!("about"))
                    .and_then(|about| about.downcast::<NSString>().ok())
                    .and_then(|about| serde_json::from_str(&about.to_string()).ok())
                    .unwrap_or(About::Envelope);
                let action = action.to_string();
                act(
                    self.ivars(),
                    about,
                    if itself { "default" } else { &action },
                );
            }
            done.call(());
        }
    }
);

impl Clicks {
    fn new(app: AppHandle) -> Retained<Clicks> {
        let this = Clicks::alloc().set_ivars(app);
        // SAFETY: NSObject's `init` has this type.
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_notification_is_about_can_be_kept() {
        for about in [
            About::Mail(Some(7)),
            About::Mail(None),
            About::FollowUp(7),
            About::Event {
                id: 7,
                start: 1_798_000_000_000,
            },
            About::Task(7),
            About::Envelope,
        ] {
            let kept = serde_json::to_string(&about).unwrap();
            assert_eq!(
                serde_json::from_str::<About>(&kept).unwrap(),
                about,
                "{kept}"
            );
        }
        assert_ne!(name(About::Mail(Some(7))), name(About::Task(7)));
        assert_eq!(name(About::Mail(Some(7))), name(About::Mail(Some(7))));
    }

    #[test]
    fn outside_of_an_app_there_are_none() {
        // The tests are no app: to ask would end them.
        assert!(center().is_none());
    }
}

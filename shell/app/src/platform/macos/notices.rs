//! macOS notifications through UNUserNotificationCenter (N10): the Swift app's `ArcActivityWatcher`
//! delegate (banner and sound also while Earendel is in front, a click opens its conversation, «Open» on
//! a confirmation), the permission and alert style for «Test notification», and the delivered list.
//! UNUserNotificationCenter needs an app bundle: outside one (`cargo run`, tests) nothing is called.

use crate::platform::{NoticeRequest, NoticeSettings};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSObject, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNNotification, UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNNotificationSound, UNMutableNotificationContent, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use std::ptr::NonNull;
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::Duration;

/// The category of a confirmation's notification, with its «Open» button.
const CONFIRMATION: &str = "earendel.confirmation";
const WAIT: Duration = Duration::from_secs(10);

type OnOpen = Box<dyn Fn(Option<String>) + Send + Sync>;

pub struct Ivars {
    on_open: OnOpen,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "EarendelNoticeDelegate"]
    #[ivars = Ivars]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        // Shown also while Earendel is in front: the chat on screen may be another one.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _center: &UNUserNotificationCenter, _n: &UNNotification, handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
            handler.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, handler: &block2::DynBlock<dyn Fn()>) {
            let info = response.notification().request().content().userInfo();
            let chat = info
                .objectForKey(&NSString::from_str("chat_id"))
                .and_then(|o| o.downcast::<NSString>().ok())
                .map(|s| s.to_string());
            (self.ivars().on_open)(chat);
            handler.call(());
        }
    }
);

static DELEGATE: OnceLock<Retained<Delegate>> = OnceLock::new();

/// A bundle identifier: without one UNUserNotificationCenter raises.
pub fn available() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

fn center() -> Option<Retained<UNUserNotificationCenter>> {
    available().then(UNUserNotificationCenter::currentNotificationCenter)
}

/// The delegate and the confirmation category; once, on the main thread at start.
pub fn install(on_open: OnOpen, open_title: &str) {
    let Some(center) = center() else { return };
    let delegate = DELEGATE.get_or_init(|| {
        let this = Delegate::alloc().set_ivars(Ivars { on_open });
        unsafe { msg_send![super(this), init] }
    });
    center.setDelegate(Some(ProtocolObject::from_ref(&**delegate)));
    set_categories(&center, open_title);
}

/// The confirmation's «Open» button in the app's language.
pub fn set_open_title(open_title: &str) {
    if let Some(center) = center() {
        set_categories(&center, open_title);
    }
}

fn set_categories(center: &UNUserNotificationCenter, open_title: &str) {
    let open = UNNotificationAction::actionWithIdentifier_title_options(&NSString::from_str("open"), &NSString::from_str(open_title), UNNotificationActionOptions::Foreground);
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &NSString::from_str(CONFIRMATION),
        &NSArray::from_retained_slice(&[open]),
        &NSArray::from_retained_slice(&[]),
        UNNotificationCategoryOptions::empty(),
    );
    center.setNotificationCategories(&NSSet::from_retained_slice(&[category]));
}

/// Asks macOS once (alert and sound); later calls answer at once. Blocks: never on the main thread.
pub fn authorize() -> Result<bool, String> {
    let center = center().ok_or("not an app bundle")?;
    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        let error = unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
        let _ = tx.send((granted.as_bool(), error));
    });
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &block);
    match rx.recv_timeout(WAIT) {
        Ok((granted, None)) => Ok(granted),
        Ok((_, Some(error))) => Err(error),
        Err(_) => Err("macOS did not answer".into()),
    }
}

/// The permission and how alerts show. Blocks.
pub fn settings() -> Option<NoticeSettings> {
    let center = center()?;
    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |s: NonNull<UNNotificationSettings>| {
        let s = unsafe { s.as_ref() };
        let _ = tx.send(NoticeSettings { status: s.authorizationStatus().0 as i64, alert_style: s.alertStyle().0 as i64, alerts: s.alertSetting().0 as i64 });
    });
    center.getNotificationSettingsWithCompletionHandler(&block);
    rx.recv_timeout(WAIT).ok()
}

/// One notification now. Blocks until macOS took it.
pub fn post(n: &NoticeRequest) -> Result<(), String> {
    let center = center().ok_or("not an app bundle")?;
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&n.title));
    content.setBody(&NSString::from_str(&n.body));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let mut keys = Vec::new();
    let mut values = Vec::new();
    if let Some(chat) = &n.chat {
        keys.push(NSString::from_str("chat_id"));
        values.push(NSString::from_str(chat));
    }
    if let Some(confirmation) = &n.confirmation {
        keys.push(NSString::from_str("confirmation"));
        values.push(NSString::from_str(confirmation));
        content.setCategoryIdentifier(&NSString::from_str(CONFIRMATION));
    }
    let key_refs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let value_refs: Vec<&NSString> = values.iter().map(|v| &**v).collect();
    let info = NSDictionary::<NSString, NSString>::from_slices(&key_refs, &value_refs);
    // SAFETY: a dictionary of strings is a valid property list for userInfo.
    unsafe { content.setUserInfo(Retained::cast_unchecked::<NSDictionary>(info).as_ref()) };
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&n.id), &content, None);
    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |error: *mut NSError| {
        let _ = tx.send(unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string()));
    });
    center.addNotificationRequest_withCompletionHandler(&request, Some(&block));
    match rx.recv_timeout(WAIT) {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(error),
        Err(_) => Err("macOS did not answer".into()),
    }
}

/// The ids of the notifications in the Notification Centre now. Blocks.
pub fn delivered() -> Vec<String> {
    let Some(center) = center() else { return Vec::new() };
    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |list: NonNull<NSArray<UNNotification>>| {
        let list = unsafe { list.as_ref() };
        let _ = tx.send(list.iter().map(|n| n.request().identifier().to_string()).collect::<Vec<_>>());
    });
    center.getDeliveredNotificationsWithCompletionHandler(&block);
    rx.recv_timeout(WAIT).unwrap_or_default()
}

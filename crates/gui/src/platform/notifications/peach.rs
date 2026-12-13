//! Mac message actions. GPUI exposes action IDs but drops text-input responses.
use crate::app::WhatsAppApp;
use gpui::{AnyWindowHandle, App, WeakEntity};
use objc2::{AnyThread, DefinedClass, define_class, msg_send, runtime::ProtocolObject};
use objc2_foundation::{NSArray, NSBundle, NSObject, NSObjectProtocol, NSSet, NSString, NSUUID};
use objc2_user_notifications::*;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    time::Duration,
};
use tokio::sync::mpsc;

const CATEGORY: &str = "peach.message";
const REPLY: &str = "peach.reply";
const READ: &str = "peach.read";
#[derive(Default)]
struct Burst {
    lines: VecDeque<String>,
    count: usize,
    through: String,
}
impl Burst {
    fn push(&mut self, body: &str, id: &str) {
        self.count += 1;
        if self.lines.len() == 3 {
            self.lines.pop_front();
        }
        self.lines.push_back(
            body.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(180)
                .collect(),
        );
        self.through = id.to_owned();
    }
    fn preview(&self, title: &str) -> (String, String) {
        let title = if self.count > 1 {
            format!("{title} · {} messages", self.count)
        } else {
            title.into()
        };
        (
            title,
            self.lines.iter().cloned().collect::<Vec<_>>().join("\n"),
        )
    }
}
thread_local! {
 static PENDING: RefCell<HashMap<String,Burst>>=RefCell::default();
 static SENT: RefCell<VecDeque<(String,String)>>=RefCell::default();
}
pub(super) fn clear() {
    PENDING.with_borrow_mut(HashMap::clear);
    SENT.with_borrow_mut(VecDeque::clear);
    if NSBundle::mainBundle().bundleIdentifier().is_some() {
        UNUserNotificationCenter::currentNotificationCenter().removeAllDeliveredNotifications();
    }
}
// A bounded collection window keeps continuous chats from starving alerts. Never
// replace a delivered request: macOS doesn't tell us when inline editing starts.
pub(crate) fn enqueue(
    tag: &str,
    title: &str,
    body: &str,
    id: &str,
    avatar: impl Fn() -> Option<std::sync::Arc<Vec<u8>>> + Send + Sync + 'static,
    cx: &mut App,
) -> bool {
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return false;
    }
    let first = PENDING.with_borrow_mut(|map| {
        let b = map.entry(tag.into()).or_default();
        b.push(body, id);
        b.count == 1
    });
    if first {
        let tag = tag.to_owned();
        let title = title.to_owned();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let Some(b) = PENDING.with_borrow_mut(|m| m.remove(&tag)) else {
                return;
            };
            let (title, body) = b.preview(&title);
            let key = format!("{tag}/{}", NSUUID::UUID().UUIDString());
            SENT.with_borrow_mut(|q| {
                if q.len() >= 256 {
                    q.pop_front();
                }
                q.push_back((key.clone(), b.through));
            });
            crate::platform::show_notification_with_avatar(&key, &title, &body, avatar);
        })
        .detach();
    }
    true
}
pub(super) fn configure(content: &UNMutableNotificationContent, key: &str) {
    if let Some((tag, _)) = key.split_once('/') {
        content.setThreadIdentifier(&NSString::from_str(tag));
        content.setCategoryIdentifier(&NSString::from_str(CATEGORY));
    }
    content.setSound(Some(&UNNotificationSound::soundNamed(&NSString::from_str(
        "Felt.wav",
    ))));
}

enum Action {
    Open,
    Reply(String),
    Read,
}
struct Events(mpsc::UnboundedSender<(String, Action)>);
define_class!(
    // SAFETY: NSObject permits subclassing; ivars hold only a thread-safe sender.
    #[unsafe(super(NSObject))]
    #[ivars=Events]
    struct PeachMessageDelegate;
    unsafe impl NSObjectProtocol for PeachMessageDelegate {}
    unsafe impl UNUserNotificationCenterDelegate for PeachMessageDelegate {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn received(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &block2::DynBlock<dyn Fn()>,
        ) {
            let key = response.notification().request().identifier().to_string();
            let id = response.actionIdentifier();
            let action = match id.to_string().as_str() {
                REPLY => response
                    .downcast_ref::<UNTextInputNotificationResponse>()
                    .map(|r| Action::Reply(r.userText().to_string())),
                READ => Some(Action::Read),
                // SAFETY: framework constant available on supported macOS versions.
                _ if &*id == unsafe { UNNotificationDefaultActionIdentifier } => Some(Action::Open),
                _ => None,
            };
            if let Some(action) = action {
                let _ = self.ivars().0.send((key, action));
            }
            done.call(());
        }
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present(
            &self,
            _center: &UNUserNotificationCenter,
            _notice: &UNNotification,
            done: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }
    }
);

const DEMO: &str = "peach-demo";
pub(crate) fn demo(cx: &mut App) {
    for line in [
        "Alex: Coffee tomorrow?",
        "Sam: 10 works for me",
        "Alex: Try Reply — this is a local test.",
    ] {
        enqueue(DEMO, "Weekend plans · Test", line, "demo", || None, cx);
    }
}

pub(crate) fn install(view: WeakEntity<WhatsAppApp>, window: AnyWindowHandle, cx: &mut App) {
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    if std::env::var_os("PEACHSAPP_TEST_NOTIFICATION").is_some() {
        demo(cx);
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let s = NSString::from_str;
    let auth = UNNotificationActionOptions::AuthenticationRequired;
    let reply = UNTextInputNotificationAction::actionWithIdentifier_title_options_textInputButtonTitle_textInputPlaceholder(
        &s(REPLY), &s("Reply"), auth, &s("Send"), &s("Message"),
    );
    let read = UNNotificationAction::actionWithIdentifier_title_options(
        &s(READ),
        &s("Mark as read"),
        auth,
    );
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &s(CATEGORY),
        &NSArray::from_retained_slice(&[reply.into_super(), read]),
        &NSArray::new(),
        UNNotificationCategoryOptions::empty(),
    );
    center.setNotificationCategories(&NSSet::from_retained_slice(&[category]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let this = PeachMessageDelegate::alloc().set_ivars(Events(tx));
    // SAFETY: NSObject's designated initializer, after setting the Rust ivars.
    let delegate: objc2::rc::Retained<PeachMessageDelegate> =
        unsafe { msg_send![super(this), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    cx.spawn(async move |cx| {
        // The notification center retains its delegate weakly.
        let _keep_alive = delegate;
        while let Some((key, action)) = rx.recv().await {
            cx.update(|cx| {
                cx.dismiss_system_notification(&key);
                // Never resolve test actions against a WhatsApp conversation.
                if key.starts_with("peach-demo/") {
                    if matches!(action, Action::Reply(_)) {
                        super::show_notification_with_avatar(
                            DEMO,
                            "PeachsApp · Test",
                            "Reply received locally. Nothing was sent.",
                            || None,
                        );
                    }
                    return;
                }
                let tag = key
                    .strip_prefix("oxidezap-chat-")
                    .and_then(|_| key.split_once('/'))
                    .map_or(key.as_str(), |(tag, _)| tag);
                if matches!(action, Action::Open) {
                    cx.activate(true);
                    let _ = window.update(cx, |_, window, cx| {
                        window.activate_window();
                        let _ = view
                            .update(cx, |app, cx| app.open_system_notification(tag, window, cx));
                    });
                    return;
                }
                let reply = match action {
                    Action::Reply(text) if text.trim().is_empty() => return,
                    Action::Reply(text) => Some(text),
                    _ => None,
                };
                let through = SENT.with_borrow_mut(|q| {
                    let pos = q.iter().position(|(k, _)| k == &key)?;
                    q.remove(pos).map(|(_, id)| id)
                });
                let ok = through.is_some_and(|id| {
                    view.update(cx, |app, cx| {
                        app.message_action(tag, id, reply.as_deref(), cx)
                    })
                    .unwrap_or(false)
                });
                if !ok {
                    super::show_notification_with_avatar(
                        tag,
                        "PeachsApp",
                        if reply.is_some() {
                            "Reply not sent. Open the chat to try again."
                        } else {
                            "Could not mark as read. Open the chat to try again."
                        },
                        || None,
                    );
                }
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_banners_share_a_thread_not_a_request() {
        for key in ["chat/first", "chat/second"] {
            let content = UNMutableNotificationContent::new();
            configure(&content, key);
            assert_eq!(content.threadIdentifier().to_string(), "chat");
            assert_eq!(content.categoryIdentifier().to_string(), CATEGORY);
            assert!(content.sound().is_some());
        }
    }

    #[test]
    fn burst_preserves_senders_and_bounds_read_at_last_preview() {
        let mut b = Burst::default();
        b.push("A: hi", "1");
        assert_eq!(b.preview("Team"), ("Team".into(), "A: hi".into()));
        b.push("B: one", "2");
        b.push("A: two", "3");
        b.push("B: three", "4");
        assert_eq!(
            b.preview("Team"),
            (
                "Team · 4 messages".into(),
                "B: one\nA: two\nB: three".into()
            )
        );
        assert_eq!(b.through, "4");
    }
}

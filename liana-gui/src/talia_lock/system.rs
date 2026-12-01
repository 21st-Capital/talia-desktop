//! Talia: what the lock hears from the Mac and from Talia's window (decided
//! 2026-12-01).
//!
//! - Talia's window gaining and losing focus: iced's window events
//!   `Focused` and `Unfocused`, read by the GUI's own event subscription.
//! - The Mac going to sleep or its screen locking: notifications observed
//!   once when Talia starts, from the main thread:
//!   - `com.apple.screenIsLocked`, `com.apple.screenIsUnlocked` and
//!     `com.apple.screensaver.didstart`, on the distributed center, through
//!     CoreFoundation with `CFNotificationSuspensionBehaviorDeliverImmediately`:
//!     AppKit holds distributed notifications back while an app is not the
//!     active one, and these must reach Talia when it is in the background
//!     too;
//!   - `NSWorkspaceWillSleepNotification`,
//!     `NSWorkspaceScreensDidSleepNotification` and
//!     `NSWorkspaceSessionDidResignActiveNotification` (another user
//!     switched in), and `NSWorkspaceSessionDidBecomeActiveNotification`, on
//!     `NSWorkspace`'s own notification center.
//!
//!   Each observer only sends the event on a broadcast channel; an iced
//!   subscription hands it to the GUI at once.
//! - Belt and braces for sleep: the one-second tick compares the wall clock
//!   with the Mac's steady clock, which stands still while the Mac sleeps.
//!   A gap means the Mac slept, whether or not a notification came.
use std::{sync::OnceLock, time::Instant};

use iced::{futures::SinkExt, Subscription};
use tokio::sync::broadcast;

/// Something the lock reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    WindowFocused,
    WindowUnfocused,
    /// The Mac went to sleep, its screen locked or another user took it.
    MacLocked,
    /// The Mac's screen was unlocked again.
    MacUnlocked,
    /// A second went by: a window left in the background is covered once
    /// its time is up.
    Tick,
}

fn channel() -> &'static broadcast::Sender<Event> {
    static CHANNEL: OnceLock<broadcast::Sender<Event>> = OnceLock::new();
    CHANNEL.get_or_init(|| broadcast::channel(16).0)
}

/// Hands an event to the GUI. Safe from any thread.
pub fn post(event: Event) {
    let _ = channel().send(event);
}

/// The Mac's events, as they come.
pub fn subscription() -> Subscription<Event> {
    Subscription::run(events)
}

fn events() -> impl iced::futures::Stream<Item = Event> {
    iced::stream::channel(16, async move |mut output| {
        let mut events = channel().subscribe();
        loop {
            match events.recv().await {
                Ok(event) => {
                    if output.send(event).await.is_err() {
                        break;
                    }
                }
                // Too many at once: what matters is that one came.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    if output.send(Event::MacLocked).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

/// Starts listening to the Mac, once. Called from the main thread when
/// Talia starts.
pub fn watch() {
    #[cfg(target_os = "macos")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(mac::observe);
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::{
        ffi::{c_void, CStr},
        ptr,
    };

    use block2::RcBlock;
    use objc2::{
        msg_send,
        rc::Retained,
        runtime::{AnyClass, AnyObject},
    };
    use objc2_foundation::NSString;

    use super::{post, Event};

    fn class(name: &[u8]) -> Option<&'static AnyClass> {
        CStr::from_bytes_with_nul(name).ok().and_then(AnyClass::get)
    }

    type CfRef = *const c_void;
    type CfCallback = extern "C" fn(CfRef, *mut c_void, CfRef, CfRef, CfRef);

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFNotificationCenterGetDistributedCenter() -> CfRef;
        fn CFNotificationCenterAddObserver(
            center: CfRef,
            observer: CfRef,
            callback: CfCallback,
            name: CfRef,
            object: CfRef,
            suspension_behavior: isize,
        );
    }

    /// `CFNotificationSuspensionBehaviorDeliverImmediately`.
    const DELIVER_IMMEDIATELY: isize = 4;

    /// The observer the distributed center knows Talia by.
    static OBSERVER: u8 = 0;

    pub(super) extern "C" fn screen_locked(_: CfRef, _: *mut c_void, _: CfRef, _: CfRef, _: CfRef) {
        post(Event::MacLocked);
    }

    pub(super) extern "C" fn screen_unlocked(
        _: CfRef,
        _: *mut c_void,
        _: CfRef,
        _: CfRef,
        _: CfRef,
    ) {
        post(Event::MacUnlocked);
    }

    /// Observes `name` on the distributed center, delivered at once even
    /// while Talia is not the active app.
    ///
    /// # Safety
    /// CoreFoundation's distributed center, from the main thread.
    unsafe fn add_distributed(name: &str, callback: CfCallback) {
        let center = CFNotificationCenterGetDistributedCenter();
        if center.is_null() {
            return;
        }
        // An NSString is a CFString; it is kept for as long as Talia runs.
        let name = NSString::from_str(name);
        CFNotificationCenterAddObserver(
            center,
            &OBSERVER as *const u8 as CfRef,
            callback,
            Retained::as_ptr(&name) as CfRef,
            ptr::null(),
            DELIVER_IMMEDIATELY,
        );
        std::mem::forget(name);
    }

    pub fn observe() {
        // SAFETY: CoreFoundation's distributed center and AppKit's shared
        // workspace, which live for as long as the process.
        unsafe {
            add_distributed("com.apple.screenIsLocked", screen_locked);
            add_distributed("com.apple.screensaver.didstart", screen_locked);
            add_distributed("com.apple.screenIsUnlocked", screen_unlocked);
            if let Some(class) = class(b"NSWorkspace\0") {
                let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
                if !workspace.is_null() {
                    let center: *mut AnyObject = msg_send![workspace, notificationCenter];
                    add(center, "NSWorkspaceWillSleepNotification", Event::MacLocked);
                    add(
                        center,
                        "NSWorkspaceScreensDidSleepNotification",
                        Event::MacLocked,
                    );
                    add(
                        center,
                        "NSWorkspaceSessionDidResignActiveNotification",
                        Event::MacLocked,
                    );
                    add(
                        center,
                        "NSWorkspaceSessionDidBecomeActiveNotification",
                        Event::MacUnlocked,
                    );
                }
            }
        }
    }

    /// Posts `name` on NSWorkspace's center, inside this process only.
    #[cfg(test)]
    pub fn post_in_workspace(name: &str) {
        // SAFETY: as in `observe`; the notification stays in this process.
        unsafe {
            let Some(class) = class(b"NSWorkspace\0") else {
                return;
            };
            let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
            let center: *mut AnyObject = msg_send![workspace, notificationCenter];
            let name = NSString::from_str(name);
            let _: () = msg_send![center, postNotificationName: &*name, object: workspace];
        }
    }

    /// Observes `name` on `center` for as long as Talia runs.
    ///
    /// # Safety
    /// `center` is null or a notification center.
    unsafe fn add(center: *mut AnyObject, name: &str, event: Event) {
        if center.is_null() {
            return;
        }
        let name = NSString::from_str(name);
        let block = RcBlock::new(move |_notification: *mut AnyObject| post(event));
        // The center copies the block and keeps the observer it returns
        // until it is removed, which it never is.
        let _observer: *mut AnyObject = msg_send![
            center,
            addObserverForName: &*name,
            object: ptr::null::<AnyObject>(),
            queue: ptr::null::<AnyObject>(),
            usingBlock: &*block
        ];
    }
}

/// The wall clock in milliseconds and the steady clock, read together.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub wall_ms: i64,
    pub steady: Instant,
}

impl Now {
    pub fn current() -> Self {
        Self {
            wall_ms: super::record::now_ms(),
            steady: Instant::now(),
        }
    }

    pub fn pair(&self) -> (i64, Instant) {
        (self.wall_ms, self.steady)
    }

    #[cfg(test)]
    pub fn plus_secs(&self, seconds: u64) -> Self {
        Self {
            wall_ms: self.wall_ms + seconds as i64 * 1000,
            steady: self.steady + std::time::Duration::from_secs(seconds),
        }
    }
}

/// The Mac slept between two ticks when the wall clock moved on further
/// than the steady clock, which stands still during sleep.
#[derive(Debug, Clone, Copy)]
pub struct SleepWatch {
    last: Now,
}

/// A gap this long is sleep, not a busy moment.
const SLEEP_GAP_MS: i64 = 20_000;

impl SleepWatch {
    pub fn new(now: Now) -> Self {
        Self { last: now }
    }

    pub fn slept(&mut self, now: Now) -> bool {
        let wall = now.wall_ms.saturating_sub(self.last.wall_ms);
        let steady = now
            .steady
            .saturating_duration_since(self.last.steady)
            .as_millis() as i64;
        self.last = now;
        wall - steady >= SLEEP_GAP_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_gap_between_the_clocks_is_sleep() {
        let start = Now::current();
        let mut watch = SleepWatch::new(start);
        // A second on both clocks: awake.
        assert!(!watch.slept(start.plus_secs(1)));
        // Ten minutes on the wall clock, a second on the steady one: slept.
        let woke = Now {
            wall_ms: start.wall_ms + 601_000,
            steady: start.steady + Duration::from_secs(2),
        };
        assert!(watch.slept(woke));
        // A clock set back is not sleep.
        let back = Now {
            wall_ms: woke.wall_ms - 3_600_000,
            steady: woke.steady + Duration::from_secs(1),
        };
        assert!(!watch.slept(back));
    }

    /// Reads the stream until `wanted` comes, for two seconds at most.
    async fn sees(wanted: Event, post_it: impl FnOnce()) -> bool {
        use iced::futures::StreamExt;
        // One at a time: each test sees only what it posted.
        static SERIAL: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
        let _serial = SERIAL.get_or_init(Default::default).lock().await;
        let mut stream = Box::pin(events());
        // Let the stream subscribe before the event is posted.
        let _ = tokio::time::timeout(Duration::from_millis(50), stream.next()).await;
        post_it();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while let Ok(Some(event)) = tokio::time::timeout_at(deadline, stream.next()).await {
            if event == wanted {
                return true;
            }
        }
        false
    }

    /// The Cocoa observer, end to end: a workspace notification posted in
    /// this process (none goes to the rest of the Mac) reaches the stream.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_screen_sleep_notice_reaches_the_lock() {
        assert!(
            sees(Event::MacLocked, || {
                watch();
                mac::post_in_workspace("NSWorkspaceScreensDidSleepNotification");
            })
            .await
        );
    }

    /// What the distributed center calls when the screen locks or unlocks
    /// reaches the stream.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn the_screen_lock_callbacks_reach_the_lock() {
        let null = std::ptr::null();
        assert!(
            sees(Event::MacUnlocked, || {
                mac::screen_unlocked(null, std::ptr::null_mut(), null, null, null)
            })
            .await
        );
    }

    #[tokio::test]
    async fn the_macs_events_reach_the_subscription_stream() {
        assert!(sees(Event::MacLocked, || post(Event::MacLocked)).await);
    }
}

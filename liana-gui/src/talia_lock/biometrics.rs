//! Talia: Touch ID, through macOS's LocalAuthentication (decided 2026-12-01).
//!
//! Behind a small trait, so the lock's rules are tested with a stand-in.
//! The vault's lock asks with `DeviceOwnerAuthentication`: Touch ID, with
//! the Mac's own login password as the system's fallback, as the iPhone
//! app's Face ID falls back to the phone's passcode. Touch ID's own failures
//! and lock-outs are handled by macOS. Turning Touch ID on proves the sensor
//! itself (`DeviceOwnerAuthenticationWithBiometrics`, with no "Use
//! Password…" button): the Mac's password is no proof of Touch ID.
use std::{future::Future, pin::Pin, sync::Arc};

use super::{
    record::{PromptEnd, Prompts},
    system::Now,
};

/// What macOS is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Touch ID, or the Mac's login password.
    TouchIdOrMacPassword,
    /// Touch ID only.
    TouchIdOnly,
}

/// What macOS answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacAnswer {
    Passed,
    /// Turned down, cancelled or failed.
    Refused,
    /// This Mac cannot ask now: no Touch ID, or no password to fall back on.
    Unavailable,
}

pub type Answer = Pin<Box<dyn Future<Output = MacAnswer> + Send>>;

pub trait Biometrics: Send + Sync {
    /// Whether this Mac can use Touch ID now.
    fn available(&self) -> bool;
    /// Asks macOS. `reason` completes macOS's own sentence: "Talia Desktop
    /// is trying to <reason>."
    fn ask(&self, reason: String, policy: Policy) -> Answer;
}

/// Talia's own prompts on screen, and how the last one ended. While one is
/// up, Talia's window losing the focus to it is not the person leaving
/// (`record::away_is_up`). Process-wide in the app; per test thread in
/// tests, so tests running side by side do not see each other's prompts.
#[derive(Debug, Default)]
struct PromptLog {
    open: usize,
    last_end: Option<PromptEnd>,
}

#[cfg(not(test))]
fn with_log<T>(f: impl FnOnce(&mut PromptLog) -> T) -> T {
    use std::sync::{Mutex, OnceLock};
    static LOG: OnceLock<Mutex<PromptLog>> = OnceLock::new();
    let mut log = LOG
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    f(&mut log)
}

#[cfg(test)]
fn with_log<T>(f: impl FnOnce(&mut PromptLog) -> T) -> T {
    thread_local! {
        static LOG: std::cell::RefCell<PromptLog> = Default::default();
    }
    LOG.with(|log| f(&mut log.borrow_mut()))
}

/// Talia's own prompts now.
pub fn prompts() -> Prompts {
    with_log(|log| Prompts {
        open: log.open > 0,
        last_end: log.last_end,
    })
}

/// A prompt of Talia's own, counted for as long as it is held.
pub struct PromptHeld {
    passed: bool,
}

impl PromptHeld {
    pub fn start() -> Self {
        with_log(|log| log.open += 1);
        Self { passed: false }
    }

    /// The person passed it.
    pub fn passed(&mut self) {
        self.passed = true;
    }
}

impl Drop for PromptHeld {
    fn drop(&mut self) {
        let now = Now::current();
        let passed = self.passed;
        with_log(|log| {
            log.open = log.open.saturating_sub(1);
            log.last_end = Some(PromptEnd {
                wall_ms: now.wall_ms,
                steady: now.steady,
                passed,
            });
        });
    }
}

/// This computer's Touch ID.
pub fn system() -> Arc<dyn Biometrics> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(mac::TouchId)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Arc::new(NoTouchId)
    }
}

/// A computer without Touch ID: never available.
#[cfg(not(target_os = "macos"))]
struct NoTouchId;

#[cfg(not(target_os = "macos"))]
impl Biometrics for NoTouchId {
    fn available(&self) -> bool {
        false
    }

    fn ask(&self, _reason: String, _policy: Policy) -> Answer {
        Box::pin(async { MacAnswer::Unavailable })
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::{ffi::CStr, ptr, sync::Mutex};

    use block2::RcBlock;
    use objc2::{
        msg_send,
        rc::Retained,
        runtime::{AnyClass, AnyObject, Bool},
    };
    use objc2_foundation::NSString;
    use tokio::sync::oneshot;

    use super::{Answer, Biometrics, MacAnswer, Policy, PromptHeld};

    #[link(name = "LocalAuthentication", kind = "framework")]
    extern "C" {}

    /// `LAPolicyDeviceOwnerAuthenticationWithBiometrics`.
    const POLICY_TOUCH_ID: isize = 1;
    /// `LAPolicyDeviceOwnerAuthentication`.
    const POLICY_OWNER: isize = 2;

    pub struct TouchId;

    /// An `LAContext`, kept until macOS answers. LocalAuthentication may be
    /// used from any thread.
    struct Context(Retained<AnyObject>);
    // SAFETY: LAContext is documented as usable from any thread; it is only
    // held here, then released.
    unsafe impl Send for Context {}

    fn context() -> Option<Context> {
        let class = CStr::from_bytes_with_nul(b"LAContext\0")
            .ok()
            .and_then(AnyClass::get)?;
        // SAFETY: `+[LAContext new]` returns a new, retained context.
        let context: Option<Retained<AnyObject>> = unsafe { msg_send![class, new] };
        context.map(Context)
    }

    fn can_evaluate(context: &Context, policy: isize) -> bool {
        // SAFETY: `-canEvaluatePolicy:error:` takes an LAPolicy (NSInteger)
        // and an optional NSError out-pointer, left null.
        unsafe {
            msg_send![
                &*context.0,
                canEvaluatePolicy: policy,
                error: ptr::null_mut::<*mut AnyObject>()
            ]
        }
    }

    /// Starts the prompt; the answer comes on the channel. `None` when this
    /// Mac cannot ask now.
    fn start(policy: isize, reason: &str) -> Option<(Context, oneshot::Receiver<bool>)> {
        let context = context()?;
        if !can_evaluate(&context, policy) {
            return None;
        }
        if policy == POLICY_TOUCH_ID {
            // Talia: proving Touch ID offers no "Use Password…": the Mac's
            // password is no proof of the sensor (decided 2026-12-01).
            let empty = NSString::from_str("");
            // SAFETY: `localizedFallbackTitle` is an NSString property;
            // empty hides the button.
            unsafe {
                let _: () = msg_send![&*context.0, setLocalizedFallbackTitle: &*empty];
            }
        }
        let (sender, answer) = oneshot::channel();
        let sender = Mutex::new(Some(sender));
        let reply = RcBlock::new(move |success: Bool, _error: *mut AnyObject| {
            if let Some(sender) = sender.lock().ok().and_then(|mut s| s.take()) {
                let _ = sender.send(success.as_bool());
            }
        });
        let reason = NSString::from_str(reason);
        // SAFETY: `-evaluatePolicy:localizedReason:reply:` copies the block
        // and calls it once, on a queue of its own.
        unsafe {
            let _: () = msg_send![
                &*context.0,
                evaluatePolicy: policy,
                localizedReason: &*reason,
                reply: &*reply
            ];
        }
        Some((context, answer))
    }

    impl Biometrics for TouchId {
        fn available(&self) -> bool {
            context().is_some_and(|context| can_evaluate(&context, POLICY_TOUCH_ID))
        }

        fn ask(&self, reason: String, policy: Policy) -> Answer {
            let policy = match policy {
                Policy::TouchIdOrMacPassword => POLICY_OWNER,
                Policy::TouchIdOnly => POLICY_TOUCH_ID,
            };
            Box::pin(async move {
                let mut held = PromptHeld::start();
                let Some((context, answer)) = start(policy, &reason) else {
                    return MacAnswer::Unavailable;
                };
                let passed = answer.await.unwrap_or(false);
                drop(context);
                if passed {
                    held.passed();
                }
                drop(held);
                if passed {
                    MacAnswer::Passed
                } else {
                    MacAnswer::Refused
                }
            })
        }
    }
}

/// A stand-in for tests.
#[cfg(test)]
pub struct Fake {
    pub available: bool,
}

#[cfg(test)]
impl Biometrics for Fake {
    fn available(&self) -> bool {
        self.available
    }

    fn ask(&self, _reason: String, _policy: Policy) -> Answer {
        let answer = if self.available {
            MacAnswer::Passed
        } else {
            MacAnswer::Unavailable
        };
        Box::pin(async move { answer })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asking whether this Mac has Touch ID needs nobody and shows nothing;
    /// it checks the call into LocalAuthentication itself.
    #[test]
    fn asking_about_touch_id_shows_nothing() {
        let _ = system().available();
        assert!(!prompts().open);
    }

    #[test]
    fn a_prompt_is_counted_while_held_and_its_end_kept() {
        assert!(!prompts().open);
        let mut held = PromptHeld::start();
        assert!(prompts().open);
        held.passed();
        drop(held);
        let prompts = prompts();
        assert!(!prompts.open);
        assert!(prompts.last_end.unwrap().passed);
        let refused = PromptHeld::start();
        drop(refused);
        assert!(!super::prompts().last_end.unwrap().passed);
    }
}

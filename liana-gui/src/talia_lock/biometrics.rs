//! Talia: Touch ID, through macOS's LocalAuthentication (decided 2026-12-01).
//!
//! Behind a small trait, so the lock's rules are tested with a stand-in.
//! The vault's lock asks with `DeviceOwnerAuthentication`: Touch ID, with
//! the Mac's own login password as the system's fallback, as the iPhone
//! app's Face ID falls back to the phone's passcode. Touch ID's own failures
//! and lock-outs are handled by macOS. Turning Touch ID on proves the sensor
//! itself (`DeviceOwnerAuthenticationWithBiometrics`): the Mac's password is
//! no proof of Touch ID.
use std::{
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

/// What macOS is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Touch ID, or the Mac's login password.
    TouchIdOrMacPassword,
    /// Touch ID only.
    TouchIdOnly,
}

pub type Answer = Pin<Box<dyn Future<Output = bool> + Send>>;

pub trait Biometrics: Send + Sync {
    /// Whether this Mac can use Touch ID now.
    fn available(&self) -> bool;
    /// Asks macOS; `true` when the person passed. `reason` completes
    /// macOS's own sentence: "Talia Desktop is trying to <reason>."
    fn ask(&self, reason: String, policy: Policy) -> Answer;
}

/// Prompts of Talia's own on screen. While one is, Talia's window losing
/// focus to it is not the person leaving.
static PROMPTS_OPEN: AtomicUsize = AtomicUsize::new(0);

pub fn prompt_open() -> bool {
    PROMPTS_OPEN.load(Ordering::SeqCst) > 0
}

/// Counts a prompt for as long as it is held.
pub struct PromptHeld(());

impl PromptHeld {
    pub fn start() -> Self {
        PROMPTS_OPEN.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Drop for PromptHeld {
    fn drop(&mut self) {
        PROMPTS_OPEN.fetch_sub(1, Ordering::SeqCst);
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

/// A computer without Touch ID: never available, never passes.
#[cfg(not(target_os = "macos"))]
struct NoTouchId;

#[cfg(not(target_os = "macos"))]
impl Biometrics for NoTouchId {
    fn available(&self) -> bool {
        false
    }

    fn ask(&self, _reason: String, _policy: Policy) -> Answer {
        Box::pin(async { false })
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

    use super::{Answer, Biometrics, Policy, PromptHeld};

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

    /// Starts the prompt; the answer comes on the channel.
    fn start(policy: isize, reason: &str) -> Option<(Context, oneshot::Receiver<bool>)> {
        let context = context()?;
        if !can_evaluate(&context, policy) {
            return None;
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
                let held = PromptHeld::start();
                let Some((context, answer)) = start(policy, &reason) else {
                    return false;
                };
                let passed = answer.await.unwrap_or(false);
                drop(context);
                drop(held);
                passed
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
        let passed = self.available;
        Box::pin(async move { passed })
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
        assert!(!prompt_open());
    }
}

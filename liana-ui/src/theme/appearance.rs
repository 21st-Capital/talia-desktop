//! Talia: Light and Dark, and the person's choice between them (decided
//! 2026-12-01), as the iPhone app's Settings > General > Theme offers it:
//! System, Light or Dark. System follows the computer's appearance.
//!
//! The choice and the computer's appearance live here, so the window's theme
//! and the few pieces that are pictures rather than styles (the logo) read
//! the same answer.
use std::sync::atomic::{AtomicU8, Ordering};

/// Which palette is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    Dark,
    Light,
}

/// What the person chose in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Appearance {
    /// The computer's own appearance, and its changes while the app runs.
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    /// In the order the phone shows them.
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    /// How it is saved.
    pub fn code(&self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn from_code(code: &str) -> Option<Appearance> {
        Appearance::ALL.into_iter().find(|a| a.code() == code)
    }

    fn to_u8(self) -> u8 {
        match self {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        }
    }

    fn from_u8(v: u8) -> Appearance {
        match v {
            1 => Appearance::Light,
            2 => Appearance::Dark,
            _ => Appearance::System,
        }
    }
}

static CHOICE: AtomicU8 = AtomicU8::new(0);
/// The computer's appearance: 0 dark, 1 light. Dark until it is known, as
/// Talia was before it had a light scheme.
static SYSTEM: AtomicU8 = AtomicU8::new(0);

/// The person's choice.
pub fn get() -> Appearance {
    Appearance::from_u8(CHOICE.load(Ordering::Relaxed))
}

pub fn set(appearance: Appearance) {
    CHOICE.store(appearance.to_u8(), Ordering::Relaxed);
}

/// The computer's appearance, as last told.
pub fn system() -> Scheme {
    if SYSTEM.load(Ordering::Relaxed) == 1 {
        Scheme::Light
    } else {
        Scheme::Dark
    }
}

pub fn set_system(scheme: Scheme) {
    SYSTEM.store(u8::from(scheme == Scheme::Light), Ordering::Relaxed);
}

/// The scheme to draw now.
pub fn scheme() -> Scheme {
    match get() {
        Appearance::System => system(),
        Appearance::Light => Scheme::Light,
        Appearance::Dark => Scheme::Dark,
    }
}

/// Whether the light scheme is drawn now.
pub fn is_light() -> bool {
    scheme() == Scheme::Light
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip() {
        for a in Appearance::ALL {
            assert_eq!(Appearance::from_code(a.code()), Some(a));
        }
        assert_eq!(Appearance::from_code("sepia"), None);
    }
}

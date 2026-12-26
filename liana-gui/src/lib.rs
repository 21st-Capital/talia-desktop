pub mod app;
pub mod args;
pub mod backup;
pub mod bbqr;
pub mod daemon;
#[cfg(feature = "debugger")]
pub mod debug;
pub mod delete;
pub mod dir;
pub mod download;
pub mod export;
pub mod gui;
pub mod hw;
pub use liana_i18n::{self as i18n, t};
pub mod installer;
pub mod launcher;
pub mod loader;
pub mod logger;
pub mod node;
pub mod services;
pub mod signer;
pub mod talia_camera;
pub mod talia_coldcard;
pub mod talia_krux;
/// Talia: a lock on each vault, Touch ID or a password (decided 2026-12-01).
pub mod talia_lock;
pub mod talia_servers;
pub mod update_notice;
pub mod utils;
pub mod view;
pub mod window;

/// Talia: a small update has a third number, "16.8.1" (decided 2026-12-26).
pub const VERSION: &str = match env!("CARGO_PKG_VERSION_PATCH").as_bytes() {
    b"0" => LIANA_VERSION,
    _ => env!("CARGO_PKG_VERSION"),
};

/// What Liana Connect and a backup are told: two numbers, as Liana does.
pub const LIANA_VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR")
);

#[cfg(test)]
mod tests {
    #[test]
    fn gui_version() {
        let gui_major: u32 = env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap();
        let lianad_major: u32 = lianad::VERSION.split('.').next().unwrap().parse().unwrap();
        assert!(gui_major >= lianad_major);
    }

    /// The version shown is the one an update notice is compared with.
    #[test]
    fn version_shown() {
        assert_eq!(
            crate::VERSION,
            crate::update_notice::Version::running().to_string()
        );
        assert_eq!(crate::LIANA_VERSION.split('.').count(), 2);
    }
}

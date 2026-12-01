#[cfg(target_os = "linux")]
use iced::window::settings::PlatformSpecific;
use iced::{Settings, Size};

use crate::{
    app::settings::global::{GlobalSettings, WindowConfig},
    dir::LianaDirectory,
};
use liana_ui::{component::text, font, image};

/// Create iced application Settings.
pub fn create_app_settings(app_id: &str) -> Settings {
    Settings {
        id: Some(app_id.to_string()),
        antialiasing: false,
        default_text_size: text::P1_SIZE.into(),
        default_font: font::REGULAR,
        fonts: font::load(),
        vsync: true,
    }
}

/// Talia: the computer's appearance, read from macOS itself (decided
/// 2026-12-01): at start, so the first frame is already in the right scheme,
/// and when the person picks System, since the window may have been held to
/// Light or Dark until then and its own events then speak for the window, not
/// the computer. `None` where it cannot be read; iced's own report of the
/// system theme takes over there.
pub fn system_scheme() -> Option<liana_ui::theme::Scheme> {
    #[cfg(target_os = "macos")]
    {
        use liana_ui::theme::Scheme;
        // The key is only there while the computer is dark.
        let out = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let dark = out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "Dark";
        Some(if dark { Scheme::Dark } else { Scheme::Light })
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Talia: whether the computer asks for less motion (macOS: Accessibility,
/// Display, "Reduce motion"), read from macOS itself (decided 2026-12-01).
/// Pages, steps and dialogs then appear at once, as they always did.
/// `false` where it cannot be read: the motions are a fade over a few pixels.
pub fn reduce_motion() -> bool {
    #[cfg(target_os = "macos")]
    {
        use objc2::{
            msg_send,
            runtime::{AnyClass, AnyObject},
        };
        let Some(class) = std::ffi::CStr::from_bytes_with_nul(b"NSWorkspace\0")
            .ok()
            .and_then(AnyClass::get)
        else {
            return false;
        };
        // SAFETY: `+[NSWorkspace sharedWorkspace]` returns the shared
        // workspace object, and `accessibilityDisplayShouldReduceMotion` is
        // a BOOL property of it; both may be asked from any thread.
        unsafe {
            let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
            if workspace.is_null() {
                return false;
            }
            msg_send![workspace, accessibilityDisplayShouldReduceMotion]
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Load initial window size from global settings, or use default.
pub fn load_initial_size(liana_directory: &LianaDirectory, default_size: Option<Size>) -> Size {
    let global_config_path = GlobalSettings::path(liana_directory);
    if let Some(WindowConfig { width, height }) =
        GlobalSettings::load_window_config(&global_config_path)
    {
        Size { width, height }
    } else {
        default_size.unwrap_or(iced::window::Settings::default().size)
    }
}

/// Create iced window Settings.
#[allow(unused_mut)]
pub fn create_window_settings(app_id: &str, initial_size: Size) -> iced::window::Settings {
    let mut window_settings = iced::window::Settings {
        size: initial_size,
        icon: Some(image::liana_app_icon()),
        position: iced::window::Position::Default,
        min_size: Some(Size {
            width: 1000.0,
            height: 650.0,
        }),
        exit_on_close_request: false,
        ..Default::default()
    };

    #[cfg(target_os = "linux")]
    {
        window_settings.platform_specific = PlatformSpecific {
            application_id: app_id.to_string(),
            ..Default::default()
        };
    }

    window_settings
}

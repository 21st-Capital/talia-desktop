#[cfg(target_os = "linux")]
use iced::window::settings::PlatformSpecific;
use iced::{window::Position, Point, Settings, Size};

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

/// Talia: the middle of the screen for a window of this size (decided
/// 2026-12-28). A window larger than the screen starts at its top left
/// corner, so the bar it is moved by is always in reach.
pub fn centred(window: Size, screen: Size) -> Point {
    Point::new(
        ((screen.width - window.width) / 2.0).max(0.0),
        ((screen.height - window.height) / 2.0).max(0.0),
    )
}

/// Talia: where the window opens (decided 2026-12-28). Windows puts a window
/// that names no place wherever its own cascade has got to, off to one side,
/// so there the app asks for the middle of the screen. macOS centres such a
/// window itself, and on Linux the desktop places it.
fn opening_position() -> Position {
    if cfg!(target_os = "windows") {
        Position::SpecificWith(centred)
    } else {
        Position::Default
    }
}

/// Create iced window Settings.
#[allow(unused_mut, unused_variables)]
pub fn create_window_settings(app_id: &str, initial_size: Size) -> iced::window::Settings {
    let mut window_settings = iced::window::Settings {
        size: initial_size,
        icon: Some(image::liana_app_icon()),
        position: opening_position(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_opens_in_the_middle_of_the_screen() {
        let screen = Size::new(1920.0, 1080.0);
        assert_eq!(
            centred(Size::new(1024.0, 768.0), screen),
            Point::new(448.0, 156.0)
        );
        // As wide as the screen, or wider and taller (saved on a larger
        // one): its title bar stays on the screen.
        assert_eq!(
            centred(Size::new(1920.0, 1000.0), screen),
            Point::new(0.0, 40.0)
        );
        assert_eq!(
            centred(Size::new(2560.0, 1400.0), screen),
            Point::new(0.0, 0.0)
        );
    }
}

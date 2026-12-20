#![windows_subsystem = "windows"]

use std::{error::Error, io::Write};

use tracing::error;
extern crate serde;
extern crate serde_json;

use liana::miniscript::bitcoin::Network;
use liana_ui::theme;

use liana_gui::{
    app::settings::global::GlobalSettings,
    args::{args_to_config, parse_args},
    dir::LianaDirectory,
    gui::LianaGUI,
    logger::parse_log_level,
    node::bitcoind::delete_all_bitcoind_locks_for_process,
    window::{create_app_settings, create_window_settings, load_initial_size},
    VERSION,
};
use liana_i18n as i18n;

const APP_ID: &str = "talia-desktop";

fn main() -> Result<(), Box<dyn Error>> {
    use Network::{Bitcoin, Regtest, Signet, Testnet4};

    let _ = rustls::crypto::ring::default_provider().install_default();

    let args = parse_args(
        std::env::args().collect(),
        VERSION,
        // NOTE: this is only related to networks we allow to pass as
        // a CLI arg, it does not handle here which network are selectable
        // in the GUI istself.
        &[Bitcoin, Testnet4, Signet, Regtest],
        None,
    )?;

    let config = args_to_config(&args, None, "Talia Desktop".into())?;
    let log_level = parse_log_level()?;
    // Talia: Talia's own settings copied beside Liana's files before
    // anything reads them, so Liana saving its files next drops nothing of
    // Talia's (decided 2026-12-20).
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(liana_gui::app::settings::talia_copy::keep_copies(
            &config.liana_directory,
        )),
        Err(e) => log::warn!("Talia's settings copies not checked: {e}"),
    }
    // The language the client chose, else the computer's; English or German
    // only (decided 2026-11-14), anything else runs in English.
    i18n::init(
        GlobalSettings::load_locale(&GlobalSettings::path(&config.liana_directory)).offered(),
    );
    // Talia: Light, Dark or the computer's own appearance (decided
    // 2026-12-01), known before the first frame.
    theme::appearance::set(GlobalSettings::load_appearance(&GlobalSettings::path(
        &config.liana_directory,
    )));
    if let Some(scheme) = liana_gui::window::system_scheme() {
        theme::appearance::set_system(scheme);
    }
    // Talia: balances hidden as they were left (decided 2026-12-02).
    liana_ui::component::amount::set_amounts_hidden(GlobalSettings::load_amounts_hidden(
        &GlobalSettings::path(&config.liana_directory),
    ));

    setup_panic_hook(&config.liana_directory);

    // Talia: the window's name on Linux, which the desktop matches to
    // talia-desktop.desktop for the name and icon in the dock (decided
    // 2026-12-08). Other systems do not use it.
    let settings = create_app_settings(APP_ID);
    let initial_size = load_initial_size(&config.liana_directory, None);
    let window_settings = create_window_settings(APP_ID, initial_size);

    if let Err(e) = iced::application(
        move || {
            LianaGUI::new(
                (config.clone(), log_level, VERSION),
                #[cfg(feature = "debugger")]
                &[],
            )
        },
        LianaGUI::update,
        LianaGUI::view,
    )
    .title(LianaGUI::title)
    .theme(|_: &_| theme::Theme::current())
    .scale_factor(LianaGUI::scale_factor)
    .subscription(LianaGUI::subscription)
    .settings(settings)
    // Required for the canvas spinner ring to render smoothly; iced has no
    // per-widget antialiasing toggle, so it must be enabled application-wide.
    .antialiasing(true)
    .window(window_settings)
    .run()
    {
        log::error!("{}", e);
        Err(format!("Failed to launch UI: {e}").into())
    } else {
        Ok(())
    }
}

// A panic in any thread should stop the main thread, and print the panic.
fn setup_panic_hook(liana_directory: &LianaDirectory) {
    let bitcoind_dir = liana_directory.bitcoind_directory();
    std::panic::set_hook(Box::new(move |panic_info| {
        // Talia: the poller of an engine the app already let go of, when its node
        // went away, ends on its own; the vault is open without the node
        // (decided 2026-11-30).
        if liana_gui::daemon::embedded::is_retired_poller() {
            error!(
                "The poller of a stopped engine gave up on its node: {}",
                panic_info
            );
            return;
        }
        error!("Panic occurred");
        if let Err(e) = delete_all_bitcoind_locks_for_process(bitcoind_dir.clone()) {
            error!("Failed to delete internal bitcoind locks: {}", e);
        }
        let file = panic_info
            .location()
            .map(|l| l.file())
            .unwrap_or_else(|| "'unknown'");
        let line = panic_info
            .location()
            .map(|l| l.line().to_string())
            .unwrap_or_else(|| "'unknown'".to_string());

        let bt = backtrace::Backtrace::new();
        let info = panic_info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic_info.payload().downcast_ref::<String>().cloned());
        error!(
            "panic occurred at line {} of file {}: {:?}\n{:?}",
            line, file, info, bt
        );

        std::io::stdout().flush().expect("Flushing stdout");
        std::process::exit(1);
    }));
}

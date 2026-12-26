use std::str::FromStr;

use iced::{
    alignment,
    widget::{column, row, Column, Space},
    Alignment, Length,
};

use liana::miniscript::bitcoin::Network;
use liana_ui::{
    component::{
        badge::{self, Tile},
        button::{
            self, btn_cancel, btn_change_email, btn_icon_edit, btn_primary, btn_resend_token,
            btn_save, btn_send_token, btn_start_rescan, BtnWidth,
        },
        card,
        checkbox::labelled_radio,
        form,
        panels::setting::{header, SectionKind},
        scrollable, separation,
        text::{new, short_email},
        third_party_node_warning,
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Container, Element, ProgressBar, Row, SpaceExt},
};
use lianad::config::BitcoindRpcAuth;

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        view::{
            dashboard,
            message::{
                ConnectFormMessage, Message, ServerChoice, SettingsEditMessage, SettingsMessage,
            },
            settings::SETTING_MSG,
        },
    },
    node::{
        bitcoind::{RpcAuthType, RpcAuthValues},
        electrum::validate_domain_checkbox,
    },
    t, talia_servers,
};

pub fn bitcoind_settings<'a>(
    cache: &'a Cache,
    warning: Option<&'a Error>,
    settings: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let header = header(
        Some(SETTING_MSG),
        Some(SectionKind::Server.title()),
        Some(SettingsMessage::EditBitcoindSettings.into()),
    );
    let content = liana_ui::component::panels::setting::page(header, settings);

    dashboard(&Menu::Settings, cache, warning, content)
}

/// The button that goes on with the change of a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    Save,
    SendCode,
    SignIn,
}

/// Talia: the vault's server is being changed (decided 2026-12-26): the kinds
/// of server it can use, and the form of the picked one. `confirm` is the
/// button that goes on, and whether it can be pressed.
pub fn change_server<'a>(
    choices: &[ServerChoice],
    choice: ServerChoice,
    form: Element<'a, Message>,
    leaves_connect: bool,
    looks_for_history: bool,
    (confirm, can_confirm): (Confirm, bool),
    processing: bool,
) -> Element<'a, Message> {
    let title = row![
        badge::tile(Tile::Bitcoin),
        new::h3_semi(t!("settings-change-server"))
    ]
    .spacing(HSpacing::L)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let kinds = choices
        .iter()
        .fold(Column::new().spacing(VSpacing::S), |col, kind| {
            let label = match kind {
                ServerChoice::Public => t!("settings-server-public"),
                ServerChoice::Electrum => t!("settings-server-own-electrum"),
                ServerChoice::BitcoinCore => t!("settings-server-own-core"),
                ServerChoice::LianaConnect => "Liana Connect".to_string(),
            };
            col.push(labelled_radio(
                label,
                *kind == choice,
                Message::Settings(SettingsMessage::ChooseServer(*kind)),
            ))
        });
    let note = |text: String| new::caption(text).style(theme::text::secondary);
    let joins_connect = choice == ServerChoice::LianaConnect;
    let notes = (leaves_connect || looks_for_history || joins_connect).then(|| {
        Column::new()
            .spacing(VSpacing::S)
            .push(joins_connect.then(|| note(t!("settings-server-joins-connect"))))
            .push(joins_connect.then(|| note(t!("settings-server-connect-is"))))
            .push(leaves_connect.then(|| note(t!("settings-server-leaves-connect"))))
            .push(looks_for_history.then(|| note(t!("settings-server-looks-for-history"))))
    });
    let working = processing.then(|| note(t!("common-connecting-ellipsis")));
    let edit = |msg| Message::Settings(SettingsMessage::ElectrumSettings(msg));
    let cancel = btn_cancel((!processing).then(|| edit(SettingsEditMessage::Cancel)));
    let go_on = (can_confirm && !processing).then(|| edit(SettingsEditMessage::Confirm));
    let confirm = match confirm {
        Confirm::Save => btn_save(go_on, true),
        Confirm::SendCode => btn_send_token(go_on),
        Confirm::SignIn => btn_primary(None, t!("btn-login"), BtnWidth::M, go_on),
    };
    let actions = row![working, Space::fill_width(), cancel, confirm]
        .spacing(HSpacing::M)
        .align_y(Alignment::Center);

    let content = column![
        title,
        separation().width(Length::Fill),
        kinds,
        separation().width(Length::Fill),
        form,
        notes,
        actions
    ]
    .spacing(VSpacing::L);
    card::simple(content).width(Length::Fill).into()
}

/// The public servers Talia lists for this network, picked with one click. A
/// listed server's certificate is always checked (decided 2026-11-30).
pub fn public_form<'a>(
    network: Network,
    picked: Option<&'static str>,
) -> Element<'a, SettingsEditMessage> {
    talia_servers::servers(network)
        .iter()
        .fold(Column::new().spacing(VSpacing::S), |col, server| {
            col.push(labelled_radio(
                talia_servers::host(server),
                picked == Some(*server),
                SettingsEditMessage::FieldEdited("public_server", server.to_string()),
            ))
        })
        .into()
}

pub fn electrum_form<'a>(
    addr: &form::Value<String>,
    validate_domain: bool,
) -> Element<'a, SettingsEditMessage> {
    let address = form::Form::new_trimmed("127.0.0.1:50001", addr, |value| {
        SettingsEditMessage::FieldEdited("address", value)
    })
    .warning(t!("settings-valid-address"));
    let checkbox = validate_domain_checkbox(
        addr,
        validate_domain,
        SettingsEditMessage::ValidateDomainEdited,
    );
    let notes =
        new::small_caption(t!("installer-electrum-address-notes")).style(theme::text::secondary);
    column![
        new::b3(t!("common-address-label")),
        address,
        checkbox,
        notes,
        third_party_node_warning()
    ]
    .spacing(VSpacing::XS)
    .into()
}

/// Where signing in to Liana Connect is at.
pub enum ConnectPage<'a> {
    /// A sign-in kept on this computer, or another email.
    Account {
        accounts: &'a [String],
        account: Option<&'a str>,
        email: &'a form::Value<String>,
    },
    /// The code from the email.
    Code {
        email: &'a str,
        code: &'a form::Value<String>,
    },
    SignedIn {
        email: &'a str,
        has_copy: bool,
    },
}

pub fn connect_form<'a>(
    page: ConnectPage<'a>,
    processing: bool,
) -> Element<'a, ConnectFormMessage> {
    match page {
        ConnectPage::Account {
            accounts,
            account,
            email,
        } => {
            let kept = (!accounts.is_empty()).then(|| {
                accounts
                    .iter()
                    .fold(Column::new().spacing(VSpacing::S), |col, kept| {
                        col.push(labelled_radio(
                            short_email(kept, 60),
                            account == Some(kept.as_str()),
                            ConnectFormMessage::Pick(Some(kept.clone())),
                        ))
                    })
                    .push(labelled_radio(
                        t!("btn-connect-another-email"),
                        account.is_none(),
                        ConnectFormMessage::Pick(None),
                    ))
            });
            let another = account.is_none().then(|| {
                let field = if processing {
                    form::Form::new_disabled(t!("common-email"), email)
                } else {
                    form::Form::new_trimmed(
                        t!("common-email"),
                        email,
                        ConnectFormMessage::EmailEdited,
                    )
                    .on_submit(ConnectFormMessage::Submit)
                };
                field.warning(t!("installer-email-invalid"))
            });
            column![kept, another].spacing(VSpacing::L).into()
        }
        ConnectPage::Code { email, code } => {
            let sent = new::caption(t!("account-code-sent-to", email = short_email(email, 60)));
            let field = if processing {
                form::Form::new_disabled(t!("common-token"), code)
            } else {
                form::Form::new_trimmed(t!("common-token"), code, ConnectFormMessage::CodeEdited)
                    .on_submit(ConnectFormMessage::Submit)
            };
            let ask = |msg| (!processing).then_some(msg);
            let others = row![
                btn_change_email(ask(ConnectFormMessage::ChangeEmail)),
                btn_resend_token(ask(ConnectFormMessage::ResendCode)),
            ]
            .spacing(HSpacing::M);
            column![sent, field, others].spacing(VSpacing::M).into()
        }
        ConnectPage::SignedIn { email, has_copy } => {
            let email = short_email(email, 60);
            if has_copy {
                return new::caption(format!("{} {}", t!("installer-connected-to"), email)).into();
            }
            let no_copy = new::caption(t!("settings-server-connect-no-copy", email = email));
            let another =
                btn_change_email((!processing).then_some(ConnectFormMessage::ChangeEmail));
            column![no_copy, another].spacing(VSpacing::M).into()
        }
    }
}

pub fn bitcoind_form<'a>(
    addr: &form::Value<String>,
    rpc_auth_vals: &RpcAuthValues,
    selected_auth_type: &RpcAuthType,
) -> Element<'a, SettingsEditMessage> {
    let auth_type = [RpcAuthType::CookieFile, RpcAuthType::UserPass]
        .iter()
        .fold(
            row![new::b3(t!("installer-rpc-auth"))]
                .spacing(HSpacing::XL)
                .align_y(Alignment::Center),
            |row, auth_type| {
                row.push(labelled_radio(
                    auth_type,
                    auth_type == selected_auth_type,
                    SettingsEditMessage::BitcoindRpcAuthTypeSelected(*auth_type),
                ))
            },
        );
    let auth_fields = match selected_auth_type {
        RpcAuthType::CookieFile => {
            let cookie_path = form::Form::new_trimmed(
                &t!("settings-cookie-file-path"),
                &rpc_auth_vals.cookie_path,
                |value| SettingsEditMessage::FieldEdited("cookie_file_path", value),
            )
            .warning(t!("settings-valid-filesystem-path"));
            column![cookie_path]
        }
        RpcAuthType::UserPass => {
            let user =
                form::Form::new_trimmed(&t!("installer-user"), &rpc_auth_vals.user, |value| {
                    SettingsEditMessage::FieldEdited("user", value)
                })
                .warning(t!("settings-valid-user"));
            let password = form::Form::new_trimmed(
                &t!("installer-password"),
                &rpc_auth_vals.password,
                |value| SettingsEditMessage::FieldEdited("password", value),
            )
            .warning(t!("settings-valid-password"));
            column![row![user, password].spacing(HSpacing::M)]
        }
    };
    let address_label = new::b3(t!("settings-socket-address"));
    let address_input = form::Form::new_trimmed(&t!("settings-socket-address"), addr, |value| {
        SettingsEditMessage::FieldEdited("socket_address", value)
    })
    .warning(t!("settings-valid-address"));
    let address =
        column![address_label, address_input, third_party_node_warning()].spacing(VSpacing::XS);
    column![auth_type, auth_fields, address]
        .spacing(VSpacing::L)
        .into()
}

pub fn bitcoind<'a>(
    network: Network,
    config: Option<&lianad::config::BitcoindConfig>,
    blockheight: i32,
    is_running: Option<bool>,
    can_edit: bool,
) -> Element<'a, SettingsEditMessage> {
    let node_info = node_info(network, blockheight);

    let mut rows = vec![];
    if let Some(config) = config {
        match &config.rpc_auth {
            BitcoindRpcAuth::CookieFile(path) => {
                rows.push((
                    t!("settings-cookie-file-path"),
                    path.to_str().unwrap().to_string(),
                ));
            }
            BitcoindRpcAuth::UserPass(user, password) => {
                rows.push((t!("installer-user"), user.clone()));
                rows.push((t!("installer-password"), password.clone()));
            }
        }
        rows.push((t!("settings-socket-address"), config.addr.to_string()));
    }

    let mut col_fields = Column::new();
    for (k, v) in rows {
        let t = if k == t!("installer-password") {
            "*".to_string().repeat(v.len())
        } else {
            v.clone()
        };
        let label = new::b5_bold(k).width(Length::FillPortion(1));
        let value = Container::new(scrollable::horizontal_thin(column![
            Space::with_height(VSpacing::S),
            new::caption(t)
        ]))
        .align_x(alignment::Horizontal::Right)
        .padding(10)
        .width(Length::FillPortion(3));
        let copy = button::btn_copy(Some(SettingsEditMessage::Clipboard(v.to_string())));
        col_fields = col_fields.push(
            row![label, value, Space::with_width(HSpacing::M), copy].align_y(Alignment::Center),
        );
    }
    let fields = column![node_info, col_fields].spacing(VSpacing::L);

    let running = is_running.map(is_running_label);
    let title = row![
        badge::tile(Tile::Bitcoin),
        new::h3_semi("Bitcoin Core"),
        running
    ]
    .spacing(HSpacing::L)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let edit = can_edit.then_some(btn_icon_edit(Some(SettingsEditMessage::Select)));
    let header = row![title, edit].align_y(Alignment::Center);

    let content = column![header, separation().width(Length::Fill), fields].spacing(VSpacing::L);

    card::simple(content).width(Length::Fill).into()
}

pub fn electrum<'a>(
    network: Network,
    config: Option<&lianad::config::ElectrumConfig>,
    blockheight: i32,
    is_running: Option<bool>,
    can_edit: bool,
) -> Element<'a, SettingsEditMessage> {
    let node_info = node_info(network, blockheight);

    let rows: Vec<_> = config
        .map(|config| (t!("common-address-label"), config.addr.to_string()))
        .into_iter()
        .collect();

    let mut col_fields = Column::new();
    for (k, v) in rows {
        let label = new::b5_bold(k).width(Length::Fill);
        let value = new::caption(v.clone());
        let copy = button::btn_copy(Some(SettingsEditMessage::Clipboard(v.to_string())));
        col_fields = col_fields.push(
            row![label, value, Space::with_width(HSpacing::M), copy].align_y(Alignment::Center),
        );
    }
    let fields = column![node_info, col_fields].spacing(VSpacing::L);

    let running = is_running.map(is_running_label);
    let title = row![
        badge::tile(Tile::Bitcoin),
        new::h3_semi("Electrum"),
        running
    ]
    .spacing(HSpacing::L)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let edit = btn_icon_edit(can_edit.then_some(SettingsEditMessage::Select));
    let header = row![title, edit].align_y(Alignment::Center);

    let content = column![header, separation().width(Length::Fill), fields].spacing(VSpacing::L);

    card::simple(content).width(Length::Fill).into()
}

/// Talia: a vault on Liana Connect, whose server can be changed like any
/// other's (decided 2026-12-26).
pub fn liana_connect<'a>(network: Network, blockheight: i32) -> Element<'a, SettingsEditMessage> {
    let title = row![
        badge::tile(Tile::Bitcoin),
        new::h3_semi("Liana Connect"),
        // Without a height nothing is known of it yet.
        (blockheight != 0).then(|| is_running_label(true))
    ]
    .spacing(HSpacing::L)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let edit = btn_icon_edit(Some(SettingsEditMessage::Select));
    let header = row![title, edit].align_y(Alignment::Center);
    let info = chain_info(network, blockheight)
        .map(|info| column![separation().width(Length::Fill), info].spacing(VSpacing::L));
    let content = column![header, info].spacing(VSpacing::L);

    card::simple(content).width(Length::Fill).into()
}

/// What the node says of its chain, and a line under it.
fn node_info<'a>(network: Network, blockheight: i32) -> Option<Element<'a, SettingsEditMessage>> {
    chain_info(network, blockheight).map(|info| {
        column![info, separation().width(Length::Fill)]
            .spacing(VSpacing::L)
            .into()
    })
}

fn chain_info<'a>(network: Network, blockheight: i32) -> Option<Element<'a, SettingsEditMessage>> {
    (blockheight != 0).then(|| {
        let network_info = row![
            badge::tile(Tile::Network),
            column![
                new::caption(t!("settings-network")).style(theme::text::secondary),
                new::b5_bold(network.to_string())
            ]
        ]
        .spacing(HSpacing::L)
        .width(Length::FillPortion(1));
        let blockheight_info = row![
            badge::tile(Tile::Block),
            column![
                new::caption(t!("settings-block-height")).style(theme::text::secondary),
                new::b5_bold(blockheight.to_string())
            ]
        ]
        .spacing(HSpacing::L)
        .width(Length::FillPortion(1));
        row![network_info, blockheight_info].into()
    })
}

pub fn is_running_label<'a, T: 'a>(running: bool) -> Row<'a, T> {
    if running {
        let dot = icon::dot_icon().size(5).style(theme::text::success);
        let label = new::small_caption(t!("settings-running")).style(theme::text::success);
        row![dot, label].align_y(Alignment::Center)
    } else {
        let dot = icon::dot_icon().size(5).style(theme::text::error);
        let label = new::small_caption(t!("settings-not-running")).style(theme::text::error);
        row![dot, label].align_y(Alignment::Center)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn rescan<'a>(
    year: &form::Value<String>,
    month: &form::Value<String>,
    day: &form::Value<String>,
    scan_progress: Option<f64>,
    success: bool,
    processing: bool,
    can_edit: bool,
    invalid_date: bool,
    past_possible_height: bool,
    future_date: bool,
) -> Element<'a, SettingsEditMessage> {
    let title = new::h3_semi(t!("settings-blockchain-rescan")).width(Length::Fill);
    let success_msg =
        success.then_some(new::caption(t!("settings-rescan-success")).style(theme::text::success));
    let header = row![badge::tile(Tile::Block), title, success_msg]
        .spacing(HSpacing::L)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let body = if let Some(p) = scan_progress {
        let progress_bar = ProgressBar::new(0.0..=1.0, p as f32).length(Length::Fill);
        let progress = new::caption(t!(
            "settings-rescanning",
            progress = format!("{:.2}", p * 100.0)
        ));
        column![progress_bar, progress].width(Length::Fill)
    } else {
        let year_label = new::b3(t!("settings-year"));
        let year_input = form::Form::new_trimmed("2022", year, |value| {
            SettingsEditMessage::FieldEdited("rescan_year", value)
        });
        let month_label = new::b3(t!("settings-month"));
        let month_input = form::Form::new_trimmed("12", month, |value| {
            SettingsEditMessage::FieldEdited("rescan_month", value)
        });
        let day_label = new::b3(t!("settings-day"));
        let day_input = form::Form::new_trimmed("31", day, |value| {
            SettingsEditMessage::FieldEdited("rescan_day", value)
        });
        let date = row![
            year_label,
            year_input,
            month_label,
            month_input,
            day_label,
            day_input
        ]
        .align_y(Alignment::Center)
        .spacing(HSpacing::M);
        let invalid_date_error = invalid_date
            .then_some(new::caption(t!("settings-date-invalid")).style(theme::text::error));
        let past_possible_height_error = past_possible_height
            .then_some(new::caption(t!("settings-date-before-prune")).style(theme::text::error));
        let future_date_error = future_date
            .then_some(new::caption(t!("settings-date-future")).style(theme::text::error));
        let can_start = can_edit
            && !invalid_date
            && !processing
            && (is_ok_and(&u32::from_str(&year.value), |&v| v > 0)
                && is_ok_and(&u32::from_str(&month.value), |&v| v > 0 && v <= 12)
                && is_ok_and(&u32::from_str(&day.value), |&v| v > 0 && v <= 31));
        let start = btn_start_rescan(
            processing,
            can_start.then_some(SettingsEditMessage::Confirm),
        );
        let start = row![Space::fill_width(), start];
        column![
            date,
            invalid_date_error,
            past_possible_height_error,
            future_date_error,
            start
        ]
        .spacing(VSpacing::S)
    };

    let content = column![header, separation().width(Length::Fill), body].spacing(VSpacing::L);

    card::simple(content).width(Length::Fill).into()
}

fn is_ok_and<T, E>(res: &Result<T, E>, f: impl FnOnce(&T) -> bool) -> bool {
    if let Ok(v) = res {
        f(v)
    } else {
        false
    }
}

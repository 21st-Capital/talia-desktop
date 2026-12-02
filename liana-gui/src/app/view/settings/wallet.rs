use std::collections::{HashMap, HashSet};

use iced::{
    widget::{column, row, tooltip::Position, Column, Space},
    Alignment, Length,
};

use liana::{
    descriptors::{LianaDescriptor, LianaPolicy},
    miniscript::bitcoin::bip32::Fingerprint,
};
use liana_ui::{
    component::{
        button::{btn_copy, btn_update},
        card, form,
        list::STANDARD_ENTRY_WIDTH,
        panels::setting::{descriptor_card, header, SectionKind},
        text::new,
        timeline, tooltip_custom,
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Container, Element, Row, SpaceExt},
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        settings::ProviderKey,
        view::{
            dashboard,
            message::{Message, SettingsMessage},
            settings::SETTING_MSG,
            warning::warn,
        },
    },
    hw::HardwareWallet,
    t,
    view::hw::{device_list_entry, HwRowMode},
};

/// The room of eight mono characters at the body size.
const FINGERPRINT_WIDTH: f32 = 76.0;
/// The copy button beside a fingerprint, so the key label's title starts
/// where its fields start.
const COPY_BUTTON_WIDTH: f32 = 46.0;
/// Talia: the Device column, compact so the labels keep most of the row
/// (decided 2026-12-01): the device's tile, its name over its action.
const DEVICE_WIDTH: f32 = 196.0;
/// A field's height, for a fixed label that sits where a field would.
const FIELD_HEIGHT: f32 = 40.0;

/// Talia: what holds a key, for its row on Settings > Vault (decided
/// 2026-12-01), as the app shows a key's device elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyHolder {
    /// The client's signing device, its model where the vault keeps it.
    Device(Option<liana_ui::component::device::Model>),
    /// The key is kept on this computer.
    ThisComputer,
    /// 21st Capital's: its label is fixed, and it has no device to choose.
    Ours,
}

/// The Device column of a key's row: the device's tile, its name, and for
/// the client's own device "Replace", or "Choose" while none is set.
fn key_holder<'a>(fg: Fingerprint, holder: KeyHolder) -> Element<'a, Message> {
    use liana_ui::component::{
        badge::{self, Tile},
        button::btn_text_link,
        device::{glyph, Glyph},
    };
    let (tile, name, action): (Element<'a, Message>, String, Option<String>) = match holder {
        KeyHolder::Device(Some(model)) => (
            badge::tile_holding_compact(glyph::glyph(Glyph::Model(model), false)).into(),
            model.name().to_string(),
            Some(t!("btn-replace")),
        ),
        KeyHolder::Device(None) => (
            badge::tile_compact(Tile::DeviceMuted).into(),
            t!("settings-key-device-not-set"),
            Some(t!("settings-key-device-choose")),
        ),
        KeyHolder::ThisComputer => (
            badge::tile_compact(Tile::KeyHot).into(),
            t!("keys-this-computer"),
            None,
        ),
        KeyHolder::Ours => (
            badge::tile_compact(Tile::KeyService).into(),
            t!("keys-ours-name"),
            None,
        ),
    };
    let name = new::caption(name).style(if matches!(holder, KeyHolder::Device(None)) {
        theme::text::secondary
    } else {
        theme::text::primary
    });
    let action = action.map(|label| {
        btn_text_link(
            label,
            Some(Message::Settings(SettingsMessage::ChooseKeyDevice(fg))),
        )
    });
    row![tile, column![name, action].spacing(2).width(Length::Fill)]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center)
        .width(DEVICE_WIDTH)
        .into()
}

/// Talia: "Which device holds your key?" for one key, from Settings > Vault
/// (decided 2026-12-01): the same list "Replace device" opens, in a dialog
/// titled with the key's label. Picking a model makes it the key's device.
pub fn key_device_dialog<'a>(
    cache: &Cache,
    label: String,
    open: Option<liana_ui::component::device::Brand>,
) -> Element<'a, Message> {
    use liana_ui::component::{device, dialog, scrollable};
    let list = device::picker(t!("devices-which-key"), &device::MODELS, open, |choice| {
        Message::Device(crate::app::view::DeviceMessage::Guide(choice.into()))
    });
    // The list scrolls in a short window, so "Cancel" stays in view.
    let room = (cache.pane_size.get().height - DIALOG_ROOM).max(MIN_LIST_HEIGHT);
    dialog::dialog_with_body(
        label,
        Some(
            Container::new(scrollable::vertical_thin(list))
                .max_height(room)
                .into(),
        ),
        vec![dialog::neutral(t!("btn-cancel"), Some(Message::Close))],
    )
}

/// What a dialog needs around its list: its padding, title, gaps and
/// button, and a margin to the window's edges.
const DIALOG_ROOM: f32 = 240.0;
const MIN_LIST_HEIGHT: f32 = 200.0;

#[allow(clippy::too_many_arguments)]
pub fn wallet_settings<'a>(
    cache: &'a Cache,
    warning: Option<&'a Error>,
    descriptor: &'a LianaDescriptor,
    wallet_alias: &'a form::Value<String>,
    keys_aliases: &'a [(Fingerprint, form::Value<String>)],
    provider_keys: &'a HashMap<Fingerprint, ProviderKey>,
    holders: &'a HashMap<Fingerprint, KeyHolder>,
    encrypted_backup_privacy_mode: bool,
    processing: bool,
    updated: bool,
) -> Element<'a, Message> {
    let header = header(
        Some(SETTING_MSG),
        Some(SectionKind::Wallet.title()),
        Some(SettingsMessage::EditWalletSettings.into()),
    );

    // ------------------------- Descriptor card -------------------------
    let descriptor_card = descriptor_card(
        descriptor.to_string(),
        Some(Message::Clipboard(descriptor.to_string())),
        Some((encrypted_backup_privacy_mode, |privacy_mode| {
            SettingsMessage::EncryptedBackupPrivacyMode(privacy_mode).into()
        })),
        Message::Settings(SettingsMessage::ExportEncryptedDescriptor),
        Message::Settings(SettingsMessage::RegisterWallet),
    );

    // --------------------------- Policy card ---------------------------
    // Talia: the vault graph of this vault's own policy, as on the setup
    // screens; a shape the graph cannot draw keeps the sentences (decided
    // 2026-11-30).
    // The graph lives in one container, its own dark ground, and fills it
    // (decided 2026-11-30).
    let policy = descriptor.policy();
    let policy_card = match spending_policy(cache, &policy, keys_aliases, provider_keys) {
        Some(body) => liana_ui::component::timeline::ground_card(body),
        None => {
            card::simple(display_policy(policy, keys_aliases, provider_keys)).width(Length::Fill)
        }
    };

    // -------------------------- Aliases card ---------------------------
    let w_alias_title = new::h3_semi(t!("settings-wallet-alias")).into();
    let w_alias_input = form::Form::new(&t!("settings-alias"), wallet_alias, move |msg| {
        Message::Settings(SettingsMessage::WalletAliasEdited(msg))
    })
    .warning(t!("settings-alias-too-long"))
    .into();

    let k_alias_title = new::h3_semi(t!("settings-fingerprint-aliases")).into();

    fn key_alias_entry<'a>(
        fg: &'a Fingerprint,
        name: &'a form::Value<String>,
        holder: Option<KeyHolder>,
    ) -> Element<'a, Message> {
        let fg = *fg;
        // Talia: a fingerprint is mono and can be copied, with the copy
        // button the Descriptor card uses (decided 2026-11-30).
        let fingerprint =
            new::mono(liana_ui::component::keys::fingerprint(fg)).width(FINGERPRINT_WIDTH);
        let copy = btn_copy(Some(Message::Clipboard(fg.to_string())));
        // Talia: 21st Capital's keys keep their fixed label, as text
        // where a field would be (decided 2026-12-01).
        let alias: Element<'a, Message> = if holder == Some(KeyHolder::Ours) {
            Container::new(new::caption(name.value.clone()))
                .height(FIELD_HEIGHT)
                .padding([0, 10])
                .center_y(FIELD_HEIGHT)
                .width(Length::Fill)
                .into()
        } else {
            form::Form::new(&t!("settings-alias"), name, move |msg| {
                Message::Settings(SettingsMessage::FingerprintAliasEdited(fg, msg))
            })
            .warning(t!("settings-correct-alias"))
            .into()
        };
        let device = holder.map(|holder| key_holder(fg, holder));
        row![fingerprint, copy, alias, device]
            .spacing(HSpacing::S)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
    }

    // Each column says what it holds (decided 2026-11-30): the fingerprint
    // over the fingerprints and their copy buttons, the key label over the
    // names, and the device holding each key (decided 2026-12-01).
    let column_titles = row![
        Container::new(new::caption(t!("settings-key-fingerprint")).style(theme::text::secondary))
            .width(FINGERPRINT_WIDTH + HSpacing::S.pixels() as f32 + COPY_BUTTON_WIDTH),
        new::caption(t!("settings-key-label"))
            .style(theme::text::secondary)
            .width(Length::Fill),
        (!holders.is_empty()).then(|| {
            new::caption(t!("settings-key-device"))
                .style(theme::text::secondary)
                .width(DEVICE_WIDTH)
        }),
    ]
    .spacing(HSpacing::S)
    .align_y(Alignment::Center)
    .into();

    let mut col_content: Vec<Element<'a, Message>> = vec![
        w_alias_title,
        w_alias_input,
        // A clear gap between the vault's name and its keys' names
        // (decided 2026-11-30).
        Space::with_height(VSpacing::M.pixels() as f32).into(),
        k_alias_title,
        column_titles,
    ];

    for (fg, name) in keys_aliases.iter() {
        col_content.push(key_alias_entry(fg, name, holders.get(fg).copied()));
    }

    let update_msg =
        (!processing && wallet_alias.valid).then_some(Message::Settings(SettingsMessage::Save));
    let updated_label = updated.then_some(
        row![
            icon::circle_check_icon().style(theme::text::success),
            new::caption(t!("settings-updated")).style(theme::text::success)
        ]
        .align_y(Alignment::Center),
    );
    let last_row =
        row![Space::fill_width(), updated_label, btn_update(update_msg)].align_y(Alignment::Center);

    col_content.push(last_row.into());

    let alias_card = card::simple(
        Column::from_vec(col_content)
            .spacing(VSpacing::S)
            .width(Length::Fill),
    )
    .width(Length::Fill);

    let content = liana_ui::component::panels::setting::page(
        header,
        vec![
            descriptor_card.into(),
            policy_card.into(),
            alias_card.into(),
        ],
    );

    dashboard(&Menu::Settings, cache, warning, content)
}

/// One spending path as the Spending Policy card shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PolicyLane {
    pub name: String,
    pub threshold: usize,
    /// The keys by name: the vault's own first, 21st Capital's last.
    pub keys: Vec<String>,
    /// The wait of a later path, in blocks; None for the path that always
    /// spends.
    pub timelock: Option<u16>,
}

/// The vault's paths from its real policy: the keys that always spend, then
/// each later layer, soonest first. A key is named by its name in this vault,
/// ours as the app names them; the Rescue Key's layer is "Rescue", any other
/// later layer keeps a neutral name.
pub fn policy_lanes(
    policy: &LianaPolicy,
    aliases: &HashMap<Fingerprint, String>,
    cosigners: &[Fingerprint],
    rescue: &[Fingerprint],
) -> Vec<PolicyLane> {
    let names =
        |keys: HashMap<Fingerprint, HashSet<liana::miniscript::bitcoin::bip32::DerivationPath>>| {
            let mut keys: Vec<Fingerprint> = keys.into_keys().collect();
            // Ours last; the others in a steady order.
            let ours = |fp: &Fingerprint| rescue.contains(fp) || cosigners.contains(fp);
            keys.sort_by_key(|fp| (ours(fp), *fp));
            keys.iter()
                .map(|fp| {
                    if rescue.contains(fp) {
                        t!("installer-talia-rescue-key")
                    } else if cosigners.contains(fp) {
                        t!("installer-talia-cosigner")
                    } else {
                        aliases
                            .get(fp)
                            .filter(|name| !name.is_empty())
                            .cloned()
                            .unwrap_or_else(|| fp.to_string())
                    }
                })
                .collect::<Vec<String>>()
        };
    let (threshold, keys) = policy.primary_path().thresh_origins();
    let keys = names(keys);
    let mut lanes = vec![PolicyLane {
        name: if keys.len() > 1 {
            t!("installer-talia-lane-primary-keys")
        } else {
            t!("installer-talia-lane-primary-key")
        },
        threshold,
        keys,
        timelock: None,
    }];
    let is_rescue = |path: &liana::descriptors::PathInfo| {
        crate::app::talia_rescue::is_rescue_layer(path.thresh_origins().1.into_keys(), rescue)
    };
    let others = policy
        .recovery_paths()
        .values()
        .filter(|path| !is_rescue(path))
        .count();
    let mut number = 0;
    for (timelock, path) in policy.recovery_paths() {
        let (threshold, keys) = path.thresh_origins();
        let name = if is_rescue(path) {
            t!("installer-talia-lane-rescue")
        } else if others == 1 {
            t!("common-later-layer")
        } else {
            number += 1;
            t!("policy-later-layer-number", number = number)
        };
        lanes.push(PolicyLane {
            name,
            threshold,
            keys: names(keys),
            timelock: Some(*timelock),
        });
    }
    lanes
}

/// A wait in whole months, when it is long enough to say so.
fn wait_months(timelock: u16) -> Option<u32> {
    let months = (u32::from(timelock) * 10 + 43_830 / 2) / 43_830;
    (months >= 2).then_some(months)
}

/// Talia: the Spending Policy card: the vault graph, then a line per path
/// with what it needs, when it opens and whether it is open now for a coin
/// (decided 2026-11-30). None when the graph cannot draw this vault.
fn spending_policy<'a>(
    cache: &'a Cache,
    policy: &LianaPolicy,
    keys_aliases: &'a [(Fingerprint, form::Value<String>)],
    provider_keys: &'a HashMap<Fingerprint, ProviderKey>,
) -> Option<Element<'a, Message>> {
    let aliases: HashMap<Fingerprint, String> = keys_aliases
        .iter()
        .map(|(fp, name)| (*fp, name.value.clone()))
        .collect();
    let (cosigners, rescue) = crate::app::talia_cosign::our_keys().unwrap_or_default();
    let mut rescue = rescue.unwrap_or_default();
    // Known without the network too: a last layer, at the longest wait, held
    // by a provider's keys alone is the Rescue Key's.
    if let Some(path) = policy.recovery_paths().get(&u16::MAX) {
        let keys: Vec<Fingerprint> = path.thresh_origins().1.into_keys().collect();
        if keys.iter().all(|fp| provider_keys.contains_key(fp)) {
            rescue.extend(keys);
        }
    }
    let lanes = policy_lanes(policy, &aliases, &cosigners, &rescue);

    let graph = timeline::vault_graph(
        lanes
            .iter()
            .map(|lane| timeline::VaultLane {
                name: lane.name.clone(),
                threshold: lane.threshold,
                keys: lane.keys.clone(),
                opens: lane.timelock.map(|timelock| match wait_months(timelock) {
                    Some(months) => t!("policy-graph-after-months", months = months),
                    None => t!(
                        "policy-graph-after",
                        wait = expire_message_units(u32::from(timelock)).join(", ")
                    ),
                }),
            })
            .collect(),
        t!("policy-graph-footnote"),
    )?;

    let tip = cache.blockheight().max(0) as u32;
    let open_now = |timelock: u16| {
        cache.coins().iter().any(|coin| {
            coin.spend_info.is_none()
                && coin.block_height.is_some()
                && crate::daemon::model::remaining_sequence(coin, tip, timelock) == 0
        })
    };
    let lines = lanes
        .iter()
        .fold(Column::new().spacing(VSpacing::SM), |lines, lane| {
            let needs = if lane.keys.len() == 1 {
                t!("psbt-talia-layers-alone", name = lane.keys[0].clone())
            } else {
                t!(
                    "psbt-talia-layers-any",
                    k = lane.threshold,
                    n = lane.keys.len()
                )
            };
            let when = match lane.timelock {
                None => t!("policy-lane-always"),
                Some(timelock) => match wait_months(timelock) {
                    Some(months) => t!("policy-lane-opens-after-months", months = months),
                    None => t!(
                        "policy-lane-opens-after",
                        wait = expire_message_units(u32::from(timelock)).join(", ")
                    ),
                },
            };
            let open = lane
                .timelock
                .filter(|timelock| open_now(*timelock))
                .map(|_| {
                    new::small_caption(t!("policy-lane-open-now")).style(theme::text::success)
                });
            lines.push(
                column![
                    new::b5_bold(lane.name.clone()),
                    new::caption(format!("{needs} · {when}")).style(theme::text::secondary),
                    open,
                ]
                .spacing(VSpacing::XS),
            )
        });

    let title = new::h3_semi(t!("policy-wallet-policy"));
    Some(column![title, graph, lines].spacing(VSpacing::SM).into())
}

fn display_policy<'a>(
    policy: LianaPolicy,
    keys_aliases: &'a [(Fingerprint, form::Value<String>)],
    provider_keys: &'a HashMap<Fingerprint, ProviderKey>,
) -> Element<'a, Message> {
    let (primary_threshold, primary_keys) = policy.primary_path().thresh_origins();
    let recovery_paths = policy.recovery_paths();

    // The iteration over an HashMap keys can have a different order at each refresh
    let mut primary_keys: Vec<Fingerprint> = primary_keys.into_keys().collect();
    primary_keys.sort();

    let primary_signatures = new::b5_bold(t!("policy-signatures", count = primary_threshold));
    let primary_by = if primary_keys.len() > 1 {
        new::caption(t!("policy-out-of-by", count = primary_keys.len()))
    } else {
        new::caption(t!("policy-by"))
    };
    let primary_signers = signers_row(&primary_keys, keys_aliases);
    let primary_path = row![
        primary_signatures,
        primary_by,
        primary_signers,
        new::caption(t!("policy-primary-path"))
    ]
    .spacing(HSpacing::S)
    .wrap();

    // Each path wraps inside the card instead of running out of it at the
    // right (decided 2026-11-30).
    let rescue = crate::app::talia_rescue::rescue_keys();
    let mut paths = column![primary_path].spacing(VSpacing::S);
    for (i, (sequence, recovery_path)) in recovery_paths.iter().enumerate() {
        let (threshold, recovery_keys) = recovery_path.thresh_origins();

        // The iteration over an HashMap keys can have a different order at each refresh
        let mut recovery_keys: Vec<Fingerprint> = recovery_keys.into_keys().collect();
        recovery_keys.sort();

        let signatures = new::b5_bold(t!("policy-signatures", count = threshold));
        let by = if recovery_keys.len() > 1 {
            new::caption(t!("policy-out-of-by", count = recovery_keys.len()))
        } else {
            new::caption(t!("policy-by"))
        };
        let signers = signers_row(&recovery_keys, keys_aliases);
        let duration = new::b5_bold(t!(
            "policy-block-duration",
            blocks = sequence,
            duration = expire_message_units(*sequence as u32).join(", ")
        ));
        // Talia: "Rescue" for the Rescue Key's layer only; any other later
        // layer keeps a neutral name (decided 2026-11-30).
        let rescue_layer = rescue.as_deref().is_some_and(|rescue| {
            crate::app::talia_rescue::is_rescue_layer(recovery_keys.iter().copied(), rescue)
        });
        let path_name = new::caption(
            // If max timelock and all keys are from provider, then it's a safety net path.
            if rescue_layer
                || (*sequence == u16::MAX
                    && recovery_keys
                        .iter()
                        .all(|fg| provider_keys.contains_key(fg)))
            {
                t!("policy-safety-net-path")
            } else {
                t!("policy-recovery-path", number = i + 1)
            },
        );

        paths = paths.push(
            row![
                signatures,
                by,
                signers,
                new::caption(t!("policy-inactive-for")),
                duration,
                path_name
            ]
            .spacing(HSpacing::S)
            .wrap(),
        );
    }

    let title = new::h3_semi(t!("policy-wallet-policy"));

    column![title, paths].spacing(VSpacing::S).into()
}

fn signers_row<'a>(
    keys: &[Fingerprint],
    keys_aliases: &'a [(Fingerprint, form::Value<String>)],
) -> Row<'a, Message> {
    keys.iter()
        .enumerate()
        .fold(Row::new().spacing(HSpacing::S), |row, (i, k)| {
            let content: Element<'a, Message> = if let Some(alias) = keys_aliases
                .iter()
                .find(|(fg, a)| fg == k && !a.value.is_empty())
                .map(|(_, f)| &f.value)
            {
                tooltip_custom(
                    new::caption(k.to_string()),
                    new::b5_bold(alias),
                    Position::Bottom,
                )
                .into()
            } else {
                new::b5_bold(format!("[{k}]")).into()
            };
            if i + 1 < keys.len() {
                row.push(content).push(new::caption(t!("common-and")))
            } else {
                row.push(content)
            }
        })
}

/// returns y,m,d
fn expire_message_units(sequence: u32) -> Vec<String> {
    let mut n_minutes = sequence * 10;
    let n_years = n_minutes / 525960;
    n_minutes -= n_years * 525960;
    let n_months = n_minutes / 43830;
    n_minutes -= n_months * 43830;
    let n_days = n_minutes / 1440;

    #[allow(clippy::nonminimal_bool)]
    if n_years != 0 || n_months != 0 || n_days != 0 {
        let mut units = Vec::new();
        if n_years != 0 {
            units.push(t!("duration-years-compact", count = n_years));
        }
        if n_months != 0 {
            units.push(t!("duration-months-compact", count = n_months));
        }
        if n_days != 0 {
            units.push(t!("duration-days-compact", count = n_days));
        }
        units
    } else {
        n_minutes -= n_days * 1440;
        let n_hours = n_minutes / 60;
        n_minutes -= n_hours * 60;
        let mut units = Vec::new();
        if n_hours != 0 {
            units.push(t!("duration-hours-compact", count = n_hours));
        }
        if n_minutes != 0 {
            units.push(t!("duration-minutes-compact", count = n_minutes));
        }
        units
    }
}

const REGISTER_DEVICE_CARD_WIDTH: f32 = STANDARD_ENTRY_WIDTH + 2.0 * card::SIMPLE_PADDING as f32;

#[allow(clippy::too_many_arguments)]
pub fn register_wallet_modal<'a>(
    warning: Option<&Error>,
    hws: &'a [HardwareWallet],
    processing: bool,
    chosen_hw: Option<usize>,
    registered: &'a HashSet<Fingerprint>,
    picked: crate::view::device::Picked,
    facts: &liana_ui::component::device::Facts,
    krux: &'a crate::talia_krux::Krux,
    ended: crate::view::device::Ended,
    step: crate::view::device::KeyStep<'a>,
) -> Element<'a, Message> {
    let warning = warning.map(|w| warn(Some(w)));
    let back = match step {
        // Talia: the client's keys first (decided 2026-11-30).
        crate::view::device::KeyStep::Keys(choices) => {
            let list = crate::view::device::key_list(t!("register-which-key"), choices, |fp| {
                Message::Device(crate::app::view::DeviceMessage::Key(fp))
            });
            return column![warning, card::simple(list)]
                .width(REGISTER_DEVICE_CARD_WIDTH)
                .into();
        }
        crate::view::device::KeyStep::Device { back } => back,
    };
    // Talia: the model is asked first. Then its own device registering
    // shows its own step (decided 2026-11-30).
    let signers = crate::view::device::station(
        hws,
        |i, hw| crate::view::device::phase(hw, processing && Some(i) == chosen_hw, ended),
        move |i, hw| {
            device_list_entry(
                hw,
                HwRowMode::Registration {
                    chosen: Some(i) == chosen_hw,
                    processing,
                    complete: hw
                        .fingerprint()
                        .map(|f| registered.contains(&f))
                        .unwrap_or(false)
                        || if let HardwareWallet::Supported { registered, .. } = hw {
                            registered == &Some(true)
                        } else {
                            false
                        },
                    descriptor: None,
                    device_must_support_taproot: false,
                },
                move || Message::SelectHardwareWallet(i),
            )
        },
        picked,
        t!("devices-which-using"),
        liana_ui::component::device::Job::Register,
        facts.clone(),
        |answer| Message::Device(crate::app::view::DeviceMessage::Guide(answer)),
        // A Krux loads the vault from a code, and keeps it only on its
        // memory card.
        Some(
            krux.view(
                Some((
                    liana_ui::component::device::art::Screen::QrRegister,
                    facts.clone(),
                )),
                crate::talia_krux::load_steps(),
                Some(t!("krux-save-to-card")),
                None,
            )
            .map(Message::Krux),
        ),
    );

    let title = crate::view::device::any_picked(hws, picked)
        .then(|| new::h3_semi(t!("settings-select-device")).width(Length::Fill));
    // Back to the keys, when there was a choice of key.
    let back = crate::view::device::back_to_keys(back, picked).then(|| {
        liana_ui::component::button::btn_text_link(
            t!("btn-back"),
            Some(Message::Device(crate::app::view::DeviceMessage::Back)),
        )
    });
    let devices = column![title, signers, back]
        .spacing(VSpacing::S)
        .width(Length::Fill);

    column![warning, card::simple(devices)]
        .width(REGISTER_DEVICE_CARD_WIDTH)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana::descriptors::PathInfo;
    use liana::miniscript::{
        bitcoin::{
            bip32::{DerivationPath, Xpriv, Xpub},
            secp256k1, Network,
        },
        descriptor::DescriptorPublicKey,
    };
    use std::collections::BTreeMap;
    use std::str::FromStr;

    /// A key from a fixed test seed.
    fn key(seed: u8) -> (DescriptorPublicKey, Fingerprint) {
        key_at(seed, "<0;1>")
    }

    /// The same key at other paths, for a later layer that uses it again.
    fn key_at(seed: u8, paths: &str) -> (DescriptorPublicKey, Fingerprint) {
        let secp = secp256k1::Secp256k1::new();
        let master = Xpriv::new_master(Network::Testnet, &[seed; 32]).unwrap();
        let fp = master.fingerprint(&secp);
        let path = DerivationPath::from_str("m/48'/1'/0'/2'").unwrap();
        let xpub = Xpub::from_priv(&secp, &master.derive_priv(&secp, &path).unwrap());
        let s = format!("[{fp}/48'/1'/0'/2']{xpub}/{paths}/*");
        (DescriptorPublicKey::from_str(&s).unwrap(), fp)
    }

    /// The Spending Policy card's lanes come from the vault's real policy:
    /// its own keys by name and ours last, "Rescue" for the Rescue Key's
    /// layer only, a neutral name for any other later layer.
    #[test]
    fn the_spending_policy_is_the_vaults_own() {
        let (ledger, bitbox, cosigner, heir, rescue) = (key(1), key(2), key(4), key(5), key(3));
        let aliases = HashMap::from([
            (ledger.1, "Your Ledger".to_string()),
            (bitbox.1, "Your BitBox".to_string()),
            (heir.1, "Anna".to_string()),
        ]);
        let ours = ([cosigner.1], [rescue.1]);
        let lanes = |primary: PathInfo, later: Vec<(u16, PathInfo)>| {
            let policy =
                LianaPolicy::new(primary, later.into_iter().collect::<BTreeMap<_, _>>()).unwrap();
            policy_lanes(&policy, &aliases, &ours.0, &ours.1)
        };
        let two_of = |keys: &[&(DescriptorPublicKey, Fingerprint)]| {
            PathInfo::Multi(2, keys.iter().map(|k| k.0.clone()).collect())
        };
        let single = |k: &(DescriptorPublicKey, Fingerprint)| PathInfo::Single(k.0.clone());
        let cosigner_name = t!("installer-talia-cosigner");
        let rescue_key = t!("installer-talia-rescue-key");

        // 2 of 3 with our co-signer, and the Rescue Key.
        let shape = lanes(
            two_of(&[&cosigner, &ledger, &bitbox]),
            vec![(65_535, single(&rescue))],
        );
        assert_eq!(shape.len(), 2);
        assert_eq!(shape[0].threshold, 2);
        assert_eq!(shape[0].timelock, None);
        assert_eq!(shape[0].keys.len(), 3);
        assert_eq!(shape[0].keys[2], cosigner_name, "ours is last");
        assert!(shape[0].keys[..2].contains(&"Your Ledger".to_string()));
        assert_eq!(shape[1].name, t!("installer-talia-lane-rescue"));
        assert_eq!(shape[1].keys, vec![rescue_key.clone()]);
        assert_eq!(shape[1].timelock, Some(65_535));

        // 2 of 2 with an heir and the Rescue Key: the heir's layer is no rescue.
        let shape = lanes(
            two_of(&[&ledger, &cosigner]),
            vec![(35_000, single(&heir)), (65_535, single(&rescue))],
        );
        assert_eq!(shape[1].name, t!("common-later-layer"));
        assert_eq!(shape[1].keys, vec!["Anna".to_string()]);
        assert_eq!(shape[2].name, t!("installer-talia-lane-rescue"));

        // One key and the Rescue Key.
        let shape = lanes(single(&ledger), vec![(65_535, single(&rescue))]);
        assert_eq!(shape[0].name, t!("installer-talia-lane-primary-key"));
        assert_eq!(shape[0].keys, vec!["Your Ledger".to_string()]);

        // A 2 of 2 that widens to 2 of 3 with our co-signer: a later layer,
        // not a rescue, although one of our keys is in it.
        let shape = lanes(
            two_of(&[&ledger, &bitbox]),
            vec![(
                26_000,
                two_of(&[&key_at(1, "<2;3>"), &key_at(2, "<2;3>"), &cosigner]),
            )],
        );
        assert_eq!(shape[1].name, t!("common-later-layer"));
        assert_eq!(shape[1].threshold, 2);
        assert_eq!(shape[1].keys[2], cosigner_name);

        // Two later layers that are no rescue are told apart by number; a
        // key without a name shows its fingerprint.
        let unnamed = key(9);
        let shape = lanes(
            two_of(&[&ledger, &bitbox]),
            vec![(26_000, single(&heir)), (39_000, single(&unnamed))],
        );
        assert_eq!(shape[1].name, t!("policy-later-layer-number", number = 1));
        assert_eq!(shape[2].name, t!("policy-later-layer-number", number = 2));
        assert_eq!(shape[2].keys, vec![unnamed.1.to_string()]);
    }

    #[test]
    fn a_long_wait_is_said_in_months() {
        assert_eq!(wait_months(65_535), Some(15));
        assert_eq!(wait_months(35_064), Some(8));
        // Days, not months: said in the short units.
        assert_eq!(wait_months(432), None);
    }
}

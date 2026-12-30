# Liana UI Guidelines

UI conventions for the whole repo. Both `liana-gui` and `liana-business/business-installer` are Iced apps
built on the shared **`liana-ui`** crate. `liana-ui` is the design system: reference it, do not hand-roll or
re-define widgets, colors, or layout primitives. If something is missing, add it to `liana-ui`, not to a
consumer. This doc points at liana-ui and the app scaffolds rather than copying code, so it does not drift.

Paths are under `liana-ui/src/` unless noted.

## Core idioms

- **Layout macros.** Build a static child set with the `row!` / `column!` macros (re-exported via
  `liana_ui::widget::*`). They accept `Option<Element>` args at any position, and `None` is dropped, so a
  fixed set of children lives inside the macro: `row![a, b, opt_c]`, never `row![].push(a).push_maybe(opt_c)`
  and never `Row::new()` / `Column::new()` for a fixed set. Only genuinely dynamic building uses `.push`: a
  loop reassigning `x = x.push(...)`, a `.fold(col, |c, x| c.push(x))`, or `Vec::push`. Flatten deep view
  bodies into named `let` bindings first.
- **Spacing.** Use the shared scales from `liana_ui::spacing`: `VSpacing` for vertical gaps and
  `HSpacing` for horizontal gaps. `VSpacing::M` is the standard business-installer stack/list
  spacing. Use the
  `SpaceExt` helpers (`widget/mod.rs`): `Space::with_width(100)`,
  `Space::with_height(50)`, `Space::fill_width()`, `Space::fill_height()`. Never
  `Space::new().width(Length::Fixed(100.0))` or `.width(Length::Fill)`. Consumer view code should
  not use raw numeric vertical stack spacing or vertical `Space::with_height(..)` values unless the
  value is geometry-specific and named locally.
- **Lengths.** Do not spell raw `Length::Fixed(..)` / `Length::Fill` in new view code unless the API
  requires a `Length` value and there is no existing helper or named constant. Prefer direct numeric
  arguments when the method accepts `impl Into<Length>` (`.width(LOGIN_WIDTH)`, not
  `.width(Length::Fixed(LOGIN_WIDTH))`), shared width enums (`BtnWidth`, `EntryWidth`, `ModalWidth`,
  `PillWidth`), and named `Length` constants for reusable dimensions. For `Space`, always use `SpaceExt`.
- **Typography.** One type scale, `component/text/scale.rs` (decided 2026-11-30), the iPhone app's
  sizes: `HERO` 40 (the balance, a payment's amount, the amount being sent), `TITLE` 22 (a page's or
  dialog's title), `HEADING` 17 (section and card headings, row headlines, buttons), `BODY` 15
  (sentences, fields, values, the menu), `SMALL` 13 (second lines, eyebrows, chips, compact buttons),
  `CAPTION` 12 (footnotes). Mono uses `HEADING` (the groups of four compared with a signing device),
  `BODY` (a value of its own) and `SMALL` (inside a field or a list). Every `text::new::*` and legacy
  role resolves to one of these steps, and so does every size set by hand (`scale::BODY`, never a
  number). Pick a role by its step: `d0` hero; `d2` a page's title; `h3_semi` a heading; `b5_bold` a
  row's headline; `caption` a sentence; `small_caption` a second line; `mono_large` / `mono` /
  `mono_small`. A sentence is never set in a title role (`b1`, `b2`). Icons beside text use
  `scale::ICON` (18), `ICON_SMALL` (14) or `ICON_LARGE` (24). Do not size text by hand.
- **Colour roles** (decided 2026-11-30). One accent green (`color::GREEN`: links, the selected menu
  row, what is positive or done), one red (`color::RED`: what deletes, an error, coins going out),
  one gold (`color::ORANGE`: notices, warnings, a test network, every second group of an address),
  off-white (`color::OFF_WHITE`) for balances and headlines, white for body text, `GREY_2` for quiet
  text and `GREY_3` for the quietest. There is no second gold and no blue.
- **Rhythm.** Spacing steps are 4, 8, 12, 16, 20, 24, 30, 40 (`VSpacing`). Every page of the app starts
  `view::PAGE_TOP` (40) under the top of the page, is 14 parts of 16 of the room right of the menu,
  and every page, its rows and its fields fill that column: no page caps its own width (decided
  2026-11-30). Dialogs and tooltips keep their own widths.
- **Styling and color.** Style through the theme, never a hardcoded hex or `Color`:
  `theme::text::{primary,secondary,tertiary,...}`, `theme::card::*`, `theme::button::*`, `theme::pill::*`,
  `theme::badge::*`, `theme::container::*`. Applied as a closure: `.style(theme::text::secondary)`.
- **Message generic.** Extracted components are generic over the message type:
  `fn x<'a, M: Clone + 'static>(..) -> Element<'a, M>` (iced widgets are invariant in `'a`).

## Component reference (`component/<name>.rs`)

Use these; do not build equivalents.

- **button**: consumer code uses semantic helpers only: `btn_save`, `btn_cancel`, `btn_ok`,
  `btn_reload`, feature-specific `btn_*` helpers, `list_entry(content, accent, width, msg)`, `icon_btn`,
  `btn_copy/edit/remove/delete`, `subtle_link`. `primary/secondary/tertiary/destructive/flat/transparent`,
  `btn_primary`, `btn_secondary`, `btn_tertiary`, `btn_destructive`, `btn_flat`, and generic
  `btn_*(icon, label, width, msg)` constructors are liana-ui internals. If a consumer needs a new button,
  add a named helper in `component::button` first, then use that helper. Widths: `BtnWidth`, `EntryWidth`.
- **text::new**: the typography roles above.
- **card**: `simple`, `modal`, `invalid`, `soft_warning`, `success`, `flat`, `section`, `warning`, `info`,
  `error`, `list_entry`. Card padding comes from the `CardPadding` enum (`Standard` for list entries,
  `Soft` for modals and banners), never a raw number.
- **pill**: consumer code uses semantic helpers only: status / key / lifecycle pills, `key_kind`, `path_*`,
  `fingerprint`, `coin_sequence`, feature-specific helpers. `pill`, `pill_with_icon`, `compact_pill`,
  `compact_metric`, and direct `PillWidth` + `theme::pill::*` composition are liana-ui internals. If a
  consumer needs a new pill, add a named helper in `component::pill` first, then use that helper.
- **list**: `list_entry_row(tile, body, trailing, accent, width, msg)`, `list_entry_row_static`,
  `list_entry_chevron`, and the `entry_*` constructors
  (`entry_wallet/key/path/set_key/organization/section/register/device_list/action/collapsible/action_accent/no_devices`,
  `account_entry`, `account_select_entry`, `entry_paste_xpub`); helpers `right_chevron`,
  `breadcrumb_chevron`, `key_count`, `entry_accent`. Status enums `Entry*`, `DeviceStatus`.
- **modal**: `modal_view(title, back, close, width, content)` (and `modal_view_with_theme`); width
  `ModalWidth`.
- **loading**: `layout(content, warning)` is the daemon loading page. `centered(content, footer)`
  keeps the content at the vertical center whatever the footer holds, and `progress(label, value,
  footer)` puts a caption and a progress bar in it. Daemon startup and the Bitcoin Core upgrade
  both use `progress`, so their bars sit at the same place.
- **badge**: icon badges, `tile(Tile::..)`, `avatar(initials)`.
- **checkbox**: `checkbox_button`, `radio_button`, `labelled_checkbox`, `labelled_radio`,
  `toggler_button` (sized by `TogglerSize`).
- **combobox**: `combobox`, `editable_combobox`, `email_entry`; `State`, `Tag`.
- **form**: `Form::new / new_disabled / new_trimmed / new_amount_btc`, `.label`, `.padding`; `Value`;
  `FormSize`.
- **amount**: `amount(..)`, `amount_with_font(..)`, `amount_with_fiat(..)`. All of them write the amount
  as `btc_plain` does (decided 2026-11-30): one weight, no digit grouping, no dimmed zeros.
- **tab**: `tab_header(items, active, on_select)`; `Dot`.
- **timeline**: `spending_timeline(Template::..)`, the installer's wallet-template diagram.
- **Talia shared pieces** (decided 2026-11-30, the iPhone app's shapes; each module's header says how
  to use it):
  - **text::new::mono / mono_small / mono_large**: the monospace face (`font::MONO`, Fira Mono) for
    every address, transaction ID, outpoint and key fingerprint. Never draw those in the text face.
  - **ledger**: the one history row. `ledger::row(ledger::Entry::new(direction).note(..).amount(..), msg)`,
    grouped by day with `ledger::grouped(ledger::group_by_day(items, time), row)`. Home, Transactions and
    Drafts use it; a row never reads "(No label)".
  - **notice**: `notice::banner(icon, sentence, trailing_buttons, on_press)`, the gold notice.
  - **dialog**: `dialog::dialog(title, short_line, vec![dialog::destructive(..), dialog::neutral(..)])`
    (or `dialog_with_body`). Title is the question, buttons stacked at full width, white forward button on
    top, red only on the one that deletes. Use it inside `Modal::new(page, dialog)`.
  - **status**: `status::status_text(label, Tone::..)`, a status as coloured text instead of a pill.
  - **empty**: `empty::empty_state(line)`, the one grey line of a page with nothing on it.
  - **list::entry_titled**: `entry_titled(Tile::.., title, Some(line), width, msg)`, the phone's menu row.
  - **panels::home::balance_hero** and `amount::btc_plain`: the centred balance, one weight. `btc_plain`
    writes an amount as the phone does, with no trailing zeros ("0.0015 BTC"), and is the default for
    every amount that is read. `amount::btc_exact` keeps all eight decimals and is only for a figure
    compared with a signing device or typed into a field: the Confirm card, a draft's page, the amount
    card's own text.
  - **Fields**: `theme::text_input::FIELD_RADIUS` is the one corner of every field (text fields, the
    address field, the feerate box); read it through `field_radius(theme)` / `field_fill(theme, base)`.
  - **button::btn_forward / btn_beside_forward / btn_wide_destructive**: the page's one white forward
    button at the full width of its column, the quiet second button under it, and the red one that
    deletes. This is the one full-width button: `dialog::action_button` draws these same three from a
    `dialog::Action`, so call the `button::` helpers on a page and pass `dialog::Action`s to a dialog.
    `btn_window_action(label, msg)` is the single white action of a small window, at its right end (the
    scanners' "Scan again"). `btn_text_link` is the green link with no box
    ("Use all", "See all", "Save address"). `btn_icon_remove` is the small bin that asks before removing.
    After a failure, `btn_retry` is the one white action when trying again is all the page offers;
    `btn_try_again` is the neutral "Try again" on a page whose white button is another step (a draft
    that could not save itself).
  - **panels::spend** (Send in the iPhone's shape): `recipient_card` (address field, note, the amount
    card with "Use all"), `priority_card` (High / Medium / Slow / Custom with time, rate and price),
    `fold_row` (what is rarely needed, under its own row: "Coin Control"), `add_row`, `confirm_card`
    with `ConfirmLine`, `verify_address` (the "VERIFY ADDRESS" capitals over `address::address_chunks`;
    the groups of four are drawn in that one place) and `eyebrow` (the small capitals over a group). `Form::hero()` is the amount card's figure.
  - **address** (the iPhone's two ways to draw an address): `address::address_chunks(addr)`, the large
    mono groups of four, off-white and gold in turn, for a page about one address;
    `address::address_digits(addr, dimmed)`, the whole address in a list with its digits in gold
    (`address::digit_runs` and `address::chunks` are the cuts behind them).
  - **qr**: `qr::branded(&data, size)`, the white QR tile with the Talia mark, for a code a person or a
    phone scans. Build the data with `qr::branded_data(text)`. Codes a signing device reads stay plain.
  - **segmented**: `segmented::segmented(&[(key, label), ..], &active, on_select)`, the pill control for
    one of a few choices of the same kind (a file type: "PDF" or "CSV").
  - **pill::address_chip**: the chip in front of an address in a list: "0 TX", as only addresses never
    paid are listed. No used address of the vault is shown, copied, put in a QR code or sent to a
    signing device anywhere (`app::used_addresses`).
  - **panels::receive**: `address_hero(Hero { .. })`, the QR tile with the address, its note and
    "Verify on signing device" (Receive and an address's own page); `address_row(chip, addr, note,
    dimmed, msg)` and `address_list(heading, rows, footer)`, the list of addresses. A row has no copy
    button: it opens the address's page.
  - **button**: `btn_verify_address`, `btn_new_address`, `btn_all_addresses`, `btn_back_to(list, msg)`.
  - **device** (decided 2026-11-30, the iPhone app's device-first screens): the signing device wherever
    a window adds a key, signs, registers the vault or checks an address. `device::picker(question,
    &device::MODELS, open_brand, on_choice)` is "Which device?", a LIST two levels deep (a row per brand,
    a brand with several products opens its models; never a grid) shown only while the device is not
    known; `device::guide(Guide::new(model, job, state))` is that device's numbered steps with the
    iPhone's drawing of it. Both follow what the device is DOING (`device::State`: not seen, locked,
    pairing, app closed, ready, working, done, refused): the drawing shows the page the device is on,
    the steps tick with it, and a change of state changes the scene at once; within a state a scene
    may play (the press hints, the review's pages), and it never shows a later state's page (a model
    without a drawing gets the same card in words); `device::steps(model, lines, reminder)` is the card of a device walked through its own
    menus (a Krux); `device::mark(model, muted)` is its outline in a row's tile, and every model has
    one. Names, drawings, steps and their words live in `device::model`; what a drawing plays and at
    what pace in `device::art::script` (pure, tested); the products' colours in `device::palette`, the
    one exception to theme colours. A drawing asks for its own next frame, so its clock runs only
    while it is on screen; `art::hold_at` stills every drawing for an offscreen picture. In
    `liana-gui`, `view::device::state_of` is the ONE place that reads a device's state from what
    Liana knows, `view::device::station` puts the pieces together for a window that works with
    a plugged-in device (the model is picked first, then only a device of that model counts), `talia_krux` is the Krux by QR codes both ways, and a key's device is kept
    in Talia's own settings (`KeySetting::device`). Never ask which fingerprint is which device.
  - **facts**: the "Details" card. `facts::card(Some(title), vec![facts::text(label, value).under(quiet_line),
    facts::mono(label, facts::short_txid(&id)).copy(msg), ..])`: a grey label at the left, the value at
    the right. An address, an ID or a fingerprint is a `mono` fact, shortened in the middle
    (`short_address`, `short_txid`) with the whole value behind its copy button. `card_with_footer` keeps
    a field under the rows (a note being edited); `facts::rows(..)` is the rows alone, for a card that
    already exists (a coin's unfolded row). Never a "Label: value" line of its own.
  - **keys**: the "Sign with the next key" list. `keys::list(title, Some(line), rows)` with one
    `keys::row(keys::Key::new(Tile::Device, name).text(model).mono(keys::fingerprint(fp)).state(..))` per
    key: `State::Signed` (green), `Waiting` (grey), `Ready(msg)` (the row is a button with a chevron),
    `Busy(text)` (gold) or `Idle`. `keys::heading(Progress { signed, needed, ours_next })` gives the title
    and the line in the phone's words. A key of 21st Capital is the caller's last row. The same row draws a
    timelocked layer (`Tile::Layer`, `Tile::LayerLocked`); `keys::kicker(label)` is the small heading over
    a group of rows.
  - **panels::transactions::hero**: the top of a transaction's page: `hero(Some(hero_kicker(kind, note)),
    amount, fiat, statuses)`. The amount is the largest thing on the page; "Sent", "Received" or "Draft"
    and the note are the quiet line over it; where it stands is coloured text under it, never a pill.
  - **panels::transactions::sent**: the page a transaction ends on once it is on its way (decided
    2026-12-30), never a dialog: the drawn tick, what happened, the amount and "Done" at the left, the
    receipt and "Track it" at the right, one column in a narrow window. What it says is decided in
    `app::talia_sent` (sent, sped up, cancel, refreshed, rescue); what is not known is left out.
    `component::pen_mark` is the tick the pen draws, on the page's own `motion::Scene`; a piece that
    settles in after it is wrapped in `motion::settle(scene, track, ..)`. `text::fit::hero` shrinks an
    amount to its column, and `qr::compact` is a small code without the mark. The link itself opens
    its page in the browser, with a small copy icon next to it (`button::web_link`), for each coin of a
    refresh too. The two columns are `panels::ending::Columns`.
  - **panels::vault_built**: the page a new vault's setup ends on (decided 2026-12-30), the iPhone
    app's "Vault built" page, one column in the middle of the window: `component::vault_mark` is the
    lock the vault's keys go into, then its name, what it is made of, a card with every key and "Open
    the vault". In a low window the button stands over the card, so it always shows. `vault_mark::Plan`
    is the page's clock. Only a vault built here ends on it; one that is added opens at once.
  - **dialog**, more shapes: `dialog_with_info(title, reason, body, actions)` puts a reason that needs a
    sentence behind an info dot beside the title; `dialog_wide` holds a list; a dialog with nothing to
    press yet (a request on its way) passes no actions. Its buttons are `button::btn_forward` and its
    companions (see above), so a page's white button and a dialog's match.
  - `modal::modal_no_devices_placeholder()`: no signing device connected is one grey line, never a
    large symbol.
  - `amount::sats_plain`: a network fee as the phone writes it, "1,830 sats".
  - **Words** (decided 2026-11-30): the catalogs say what the iPhone app says. "vault" (a "wallet" is
    someone else's), "coins", "note" (a "label" only names the BIP 329 file), "Network fee", "Priority",
    "draft" and "transaction" (never "PSBT" on its own), "ID", "signing device", "seed words", "Send" for
    broadcast, "Refresh" for resetting a timelock, "Rescue" in German too (the
    menu entry and its page are "Rescue", with the parachute, `icon::parachute_icon` / `Tile::Rescue`;
    a transaction through a later layer is a "Rescue" only on the Rescue Key's layer and a "Later
    layer" otherwise: `talia_rescue::layer_word`), a note is optional, time in words and never a count
    of blocks. A label over a value has no colon. German is formal, with "ss" and never "ß".
- **widget traits** (`widget/mod.rs`): `RowExt` / `ColumnExt::push_maybe` (dynamic building only), `SpaceExt`.

## Installer Layout

Installer page scaffolding is shared by `liana-ui::component::installer`. Each installer keeps a thin local
wrapper that enforces its own width policy and navigation message behavior:

- **liana-gui installer**: `layout()` in `liana-gui/src/installer/view/mod.rs`, with an 800px content width.
- **liana-business installer**: `layout()` and `layout_with_scrollable_list()` in
  `liana-business/business-installer/src/views/mod.rs`, with the standard list-entry width.
- **liana-gui app**: sidebar, dashboard, and menu scaffolding in `liana-gui/src/app/view/mod.rs`.
  The menu is navigation, not content (decided 2026-11-30), and it uses its whole height: under the
  logo every entry gets an equal share. `menu::MENU_LAYOUT` is how the entries are drawn: `Tiles` (the
  icon over its label, as the iPhone's tab bar; 112 wide), with `Rows` and `Groups` (the icon beside its
  label; 178 wide) kept for the render rig alone until one is chosen. One piece draws an entry,
  `button::menu_item(icon, label, shape, selected)`, with calm states: one weight and one off-white in
  every state, a faint ground under the pointer, the fill and the accent on the icon alone when selected;
  list rows are as calm. The round arrow in the middle of the menu's edge (`button::menu_toggle`,
  `Message::ToggleSidebar`) collapses the menu to its rail of icons (60 wide, each icon naming itself in
  a tooltip) and opens it again; it never hides the menu. The choice is `Cache::sidebar_collapsed`, kept
  in the global settings file. A window under 700 is the rail whatever was chosen, and has no arrow.
  A page that lays out by width (Send's two columns, `TWO_COLUMNS_FROM`) asks `view::content_width(cache)`,
  so it is right with the menu shown and hidden.

## liana-business specifics

Business-only concerns live in the code; read them there rather than duplicating: the org/wallet breadcrumb
flow and step counter (`business-installer/src/views/mod.rs`), modal priority
(`business-installer/src/state/...` plus `liana_ui::component::modal`), role-gated UI (`UserRole` from
`liana_connect::ws_business`), and the xpub-entry state machine (`business-installer/src/state/views/xpub`).
liana-gui has none of these.

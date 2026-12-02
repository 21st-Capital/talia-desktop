use iced::border::Dash;
use iced::widget::button::{Catalog, Status, Style, StyleFn};
use iced::{Background, Border, Color};

use super::{
    card::{CARD_RADIUS, OVERVIEW_RADIUS},
    gloss,
    palette::Button,
    Theme,
};

pub const BUTTON_RADIUS: f32 = 12.0;
/// Talia: the corners of a tab, and of the + after the tabs (decided
/// 2026-12-02).
const TAB_RADIUS: f32 = 10.0;
const TAB_ADD_RADIUS: f32 = 9.0;
/// On/off length of the auxiliary button's dashed border, in logical pixels.
const AUXILIARY_DASH: f32 = 6.0;

impl Catalog for Theme {
    type Class<'a> = StyleFn<'a, Self>;

    fn default<'a>() -> Self::Class<'a> {
        Box::new(primary)
    }

    fn style(&self, class: &Self::Class<'_>, status: Status) -> Style {
        self.fade_button(class(self, status))
    }
}

macro_rules! button_styles {
    ($($name:ident),* $(,)?) => {
        $(
            pub fn $name(theme: &Theme, status: Status) -> Style {
                button(theme, &theme.colors.buttons.$name, status, theme.button_border_width)
            }
        )*
    };
}

button_styles!(
    primary,
    secondary,
    feerate,
    feerate_unselected,
    destructive,
    container,
    container_border,
    transparent,
    remove,
    transparent_border,
    link,
    link_subtle,
    signing_devices,
    optional_section,
);

pub fn tertiary(theme: &Theme, status: Status) -> Style {
    button(theme, &theme.colors.buttons.tertiary, status, 1.0)
}

pub fn auxiliary(theme: &Theme, status: Status) -> Style {
    let mut style = button(theme, &theme.colors.buttons.auxiliary, status, 1.0);
    style.border.radius = CARD_RADIUS.into();
    style.border = style
        .border
        .dashes(Dash::new(AUXILIARY_DASH, AUXILIARY_DASH));
    style
}

pub fn list_entry(theme: &Theme, status: Status) -> Style {
    // Talia: a list row is a card, so it carries the card's finish and light edge.
    let mut style = glossed(
        theme,
        flat(
            &theme.colors.buttons.list_entry,
            status,
            theme.button_border_width,
        ),
        status,
        gloss::CARD,
        status == Status::Active,
    );
    if let Some(radius) = theme.colors.buttons.list_entry_radius {
        style.border.radius = radius.into();
    }
    if status == Status::Hovered {
        if let Some(width) = theme.colors.buttons.list_entry_hover_border_width {
            style.border.width = width;
        }
    }
    style
}

/// Talia: a button that draws nothing of its own, for a card or a notice
/// that is itself the thing to click (decided 2026-11-30).
pub fn bare(_theme: &Theme, _status: Status) -> Style {
    Style::default()
}

/// Talia: the vault overview's key rows (component::key_slot), the phone's
/// KeySlotRow (decided 2026-12-01). A filled row is the card's ground lifted
/// as the phone's see-through `surface` lifts it (off-white at 7% on dark,
/// white at 72% on paper), with the card's finish and the pane's edge.
fn slot_ground(theme: &Theme, status: Status) -> Color {
    let card = theme.colors.cards.simple.background;
    let g = &theme.colors.glass;
    if theme.is_light() {
        match status {
            Status::Hovered => g.row_hover,
            Status::Pressed => g.row_pressed,
            Status::Active | Status::Disabled => gloss::over(card, g.light, 0.72),
        }
    } else {
        let amount = match status {
            Status::Hovered => 0.12,
            Status::Pressed => 0.16,
            Status::Active | Status::Disabled => 0.07,
        };
        gloss::over(card, g.light, amount)
    }
}

pub fn key_slot_filled(theme: &Theme, status: Status) -> Style {
    let base = slot_ground(theme, status);
    Style {
        background: Some(gloss::fill(theme, base, gloss::CARD)),
        text_color: theme.colors.text.primary,
        border: Border {
            radius: OVERVIEW_RADIUS.into(),
            width: 1.0,
            color: gloss::edge(theme, base),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A chosen answer: the filled row framed in the selection green.
pub fn key_slot_chosen(theme: &Theme, status: Status) -> Style {
    let mut style = key_slot_filled(theme, status);
    style.border.width = 1.5;
    style.border.color = theme.colors.text.accent;
    style
}

/// One number of a row of answers ("Signatures needed 1 2 3"): a round glass
/// button.
pub fn step_number(theme: &Theme, status: Status) -> Style {
    let mut style = key_slot_filled(theme, status);
    style.border.radius = 100.0.into();
    style
}

/// A number the path cannot ask for: a grey dashed ring, as an option not
/// taken is drawn.
pub fn step_number_off(theme: &Theme, _status: Status) -> Style {
    let mut style = key_slot_inactive(theme, Status::Disabled);
    style.border.radius = 100.0.into();
    style.border = style.border.dashes(Dash::new(3.0, 3.0));
    style
}

/// The chosen number: framed in the selection green, its number in that green.
pub fn step_number_on(theme: &Theme, _status: Status) -> Style {
    let mut style = key_slot_chosen(theme, Status::Active);
    style.border.radius = 100.0.into();
    style.text_color = theme.colors.text.accent;
    style
}

/// The phone's dash, as its graph draws one: 5 on, 4 off.
const SLOT_DASH: (f32, f32) = (5.0, 4.0);

/// An outline row lifts under the pointer a little less than a filled one,
/// in a solid colour worked out from the card under it.
fn key_slot_dashed(theme: &Theme, status: Status, edge: Color) -> Style {
    let card = theme.colors.cards.simple.background;
    let g = &theme.colors.glass;
    let lift = |amount: f32, light: Color| {
        Some(Background::Color(if theme.is_light() {
            light
        } else {
            gloss::over(card, g.light, amount)
        }))
    };
    let background = match status {
        Status::Hovered => lift(0.05, g.row_hover),
        Status::Pressed => lift(0.09, g.row_pressed),
        Status::Active | Status::Disabled => None,
    };
    Style {
        background,
        text_color: edge,
        border: Border {
            radius: OVERVIEW_RADIUS.into(),
            width: 1.0,
            color: edge,
            ..Default::default()
        }
        .dashes(Dash::new(SLOT_DASH.0, SLOT_DASH.1)),
        ..Default::default()
    }
}

/// An empty slot the client fills: dashed in the selection green.
pub fn key_slot_add(theme: &Theme, status: Status) -> Style {
    key_slot_dashed(theme, status, theme.colors.text.accent)
}

/// An option not taken: dashed in grey.
pub fn key_slot_inactive(theme: &Theme, status: Status) -> Style {
    key_slot_dashed(theme, status, theme.colors.text.muted)
}

/// Talia: a row of the history (component::ledger), inside its day's card.
/// Under the pointer it lifts to the card's own hover colour, a palette token
/// in Light and Dark (decided 2026-12-01).
pub fn ledger_row(theme: &Theme, status: Status) -> Style {
    let background = match status {
        Status::Hovered => Some(Background::Color(theme.colors.glass.row_hover)),
        Status::Pressed => Some(Background::Color(theme.colors.glass.row_pressed)),
        Status::Active | Status::Disabled => None,
    };
    Style {
        background,
        text_color: theme.colors.text.primary,
        border: Border {
            radius: BUTTON_RADIUS.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn list_entry_unfolded(theme: &Theme, status: Status) -> Style {
    let status = match status {
        Status::Hovered => Status::Active,
        status => status,
    };
    list_entry(theme, status)
}

pub fn signing_devices_non_clickable(theme: &Theme, _status: Status) -> Style {
    button(
        theme,
        &theme.colors.buttons.signing_devices,
        Status::Active,
        theme.button_border_width,
    )
}

/// Talia: a menu row that is not the selected one (decided 2026-11-30).
/// Under the pointer it gets a faint flat ground and nothing else: no gloss,
/// no edge, no change of colour, so it never reads as a second selected row.
pub fn menu(theme: &Theme, status: Status) -> Style {
    let palette = &theme.colors.buttons.menu;
    let state = match status {
        Status::Hovered | Status::Pressed => &palette.hovered,
        _ => &palette.active,
    };
    Style {
        background: Some(Background::Color(state.background)),
        text_color: state.text,
        border: Border {
            radius: BUTTON_RADIUS.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Talia: the round arrow on the menu's edge (decided 2026-11-30). Its
/// states are the menu's: under the pointer its ground lifts a little and
/// the arrow brightens to the label's off-white; nothing jumps to a colour.
pub fn menu_toggle(theme: &Theme, status: Status) -> Style {
    let lit = matches!(status, Status::Hovered | Status::Pressed);
    let glass = &theme.colors.glass;
    Style {
        background: Some(Background::Color(if lit {
            glass.toggle_lit
        } else {
            glass.toggle
        })),
        text_color: if lit {
            glass.hero
        } else {
            theme.colors.text.secondary
        },
        border: Border {
            radius: 999.0.into(),
            width: 1.0,
            color: glass.toggle_rim,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn menu_pressed(theme: &Theme, _status: Status) -> Style {
    button(
        theme,
        &theme.colors.buttons.menu,
        Status::Pressed,
        theme.button_border_width,
    )
}

pub fn transparent_primary_text(theme: &Theme, status: Status) -> Style {
    let mut style = button(
        theme,
        &theme.colors.buttons.transparent,
        status,
        theme.button_border_width,
    );
    style.text_color = theme.colors.text.primary;
    style
}

pub fn breadcrumb(theme: &Theme, _status: Status) -> Style {
    let mut style = button(
        theme,
        &theme.colors.buttons.transparent,
        Status::Active,
        theme.button_border_width,
    );
    style.text_color = theme.colors.text.primary;
    style
}

fn round_button(theme: &Theme, p: &Button, status: Status, width: f32, radius: f32) -> Style {
    let mut btn = button(theme, p, status, width);
    btn.border.radius = radius.into();
    btn
}

/// Talia: the empty address field, a text field's box that is pressed
/// rather than typed in (decided 2026-11-30).
pub fn field(theme: &Theme, _status: Status) -> Style {
    let field = theme.colors.text_inputs.primary.active;
    Style {
        background: Some(super::text_input::field_fill(theme, field.background)),
        text_color: field.placeholder,
        border: Border {
            radius: super::text_input::field_radius(theme).into(),
            width: 1.0,
            color: field.border.unwrap_or(Color::TRANSPARENT),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Talia: a control inside a field (Paste, Scan, Replace): the accent green
/// alone, no circle and no fill, as on the iPhone (decided 2026-11-30). The
/// pointer over it lights it up; pressed, it dims.
pub fn field_control(theme: &Theme, status: Status) -> Style {
    let accent = theme.colors.text.accent;
    // Talia: on paper the pointer deepens the green instead (decided
    // 2026-12-01): a paler green would fade into the white field.
    let lit = if theme.is_light() {
        Color::BLACK
    } else {
        Color::WHITE
    };
    let toward = |c: Color, by: f32| Color {
        r: c.r + (lit.r - c.r) * by,
        g: c.g + (lit.g - c.g) * by,
        b: c.b + (lit.b - c.b) * by,
        a: c.a,
    };
    Style {
        background: None,
        text_color: match status {
            Status::Active => accent,
            Status::Hovered => toward(accent, if theme.is_light() { 0.3 } else { 0.45 }),
            Status::Pressed => Color { a: 0.6, ..accent },
            Status::Disabled => theme.colors.text_inputs.primary.active.placeholder,
        },
        ..Default::default()
    }
}

pub fn round_icon_btn(theme: &Theme, status: Status, radius: f32) -> Style {
    round_button(
        theme,
        &theme.colors.buttons.list_entry,
        status,
        theme.button_border_width,
        radius,
    )
}

/// Talia: the glass finish over a flat style. A button that cannot be pressed stays flat.
fn glossed(theme: &Theme, mut style: Style, status: Status, strength: f32, lip: bool) -> Style {
    if let (Some(Background::Color(base)), true) = (style.background, status != Status::Disabled) {
        style.background = Some(gloss::fill(theme, base, strength));
        if gloss::is_glass(theme, base) && (lip || style.border.color.a == 0.0) {
            style.border.color = gloss::edge(theme, base);
        }
    }
    style
}

fn button(theme: &Theme, p: &Button, status: Status, width: f32) -> Style {
    glossed(theme, flat(p, status, width), status, gloss::BUTTON, false)
}

fn flat(p: &Button, status: Status, width: f32) -> Style {
    match status {
        Status::Active => Style {
            background: Some(Background::Color(p.active.background)),
            text_color: p.active.text,
            border: if let Some(color) = p.active.border {
                Border {
                    radius: BUTTON_RADIUS.into(),
                    width,
                    color,
                    ..Default::default()
                }
            } else {
                Border {
                    ..Default::default()
                }
            },
            shadow: p.active.shadow,
            snap: false,
        },
        Status::Pressed => {
            if let Some(pressed) = p.pressed {
                Style {
                    background: Some(Background::Color(pressed.background)),
                    text_color: pressed.text,
                    border: if let Some(color) = pressed.border {
                        Border {
                            radius: BUTTON_RADIUS.into(),
                            width,
                            color,
                            ..Default::default()
                        }
                    } else {
                        Border {
                            ..Default::default()
                        }
                    },
                    shadow: pressed.shadow,
                    snap: false,
                }
            } else {
                flat(p, Status::Active, width)
            }
        }
        Status::Hovered => Style {
            background: Some(Background::Color(p.hovered.background)),
            text_color: p.hovered.text,
            border: if let Some(color) = p.hovered.border {
                Border {
                    radius: BUTTON_RADIUS.into(),
                    width,
                    color,
                    ..Default::default()
                }
            } else {
                Border {
                    ..Default::default()
                }
            },
            shadow: p.hovered.shadow,
            snap: false,
        },
        Status::Disabled => {
            if let Some(disabled) = p.disabled {
                Style {
                    background: Some(Background::Color(disabled.background)),
                    text_color: disabled.text,
                    border: if let Some(color) = disabled.border {
                        Border {
                            radius: BUTTON_RADIUS.into(),
                            width,
                            color,
                            ..Default::default()
                        }
                    } else {
                        Border {
                            ..Default::default()
                        }
                    },
                    shadow: disabled.shadow,
                    snap: false,
                }
            } else {
                let active: Style = flat(p, Status::Active, width);

                Style {
                    text_color: Color {
                        a: 0.5,
                        ..active.text_color
                    },
                    ..active
                }
            }
        }
    }
}

/// Talia: the window's tab strip, look B (decided 2026-12-02). Each style
/// reads only the button's own status; a status the strip never uses (a tab
/// is never disabled) draws as at rest.
fn tab_face(background: Color, text: Color, radius: f32) -> Style {
    Style {
        background: Some(Background::Color(background)),
        text_color: text,
        border: Border {
            radius: radius.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Talia: a tab that is not open: its name alone; under the pointer a faint
/// lift and the name brightens (decided 2026-12-02).
pub fn tab(theme: &Theme, status: Status) -> Style {
    let lit = matches!(status, Status::Hovered | Status::Pressed);
    let mut style = tab_face(
        if lit {
            theme.colors.glass.surface
        } else {
            Color::TRANSPARENT
        },
        if lit {
            theme.colors.glass.hero
        } else {
            theme.colors.text.secondary
        },
        TAB_RADIUS,
    );
    // The room of the open tab's edge, so a name does not move when its
    // tab opens.
    style.border.width = 1.0;
    style.border.color = Color::TRANSPARENT;
    style
}

/// Talia: the open tab: a small glass card with the gloss and the light
/// edge, a white card on paper in light (decided 2026-12-02).
pub fn tab_active(theme: &Theme, _status: Status) -> Style {
    let base = theme.colors.cards.simple.background;
    Style {
        background: Some(gloss::fill(theme, base, gloss::BUTTON)),
        text_color: theme.colors.glass.hero,
        border: Border {
            radius: TAB_RADIUS.into(),
            width: 1.0,
            color: if gloss::is_glass(theme, base) {
                gloss::edge(theme, base)
            } else {
                theme.colors.cards.simple.border.unwrap_or(base)
            },
            ..Default::default()
        },
        shadow: theme.colors.glass.shadow,
        snap: false,
    }
}

/// Talia: the X that closes the open tab (decided 2026-12-02). Round and
/// quiet; under the pointer its ground lifts and it brightens.
pub fn tab_close(theme: &Theme, status: Status) -> Style {
    close(theme, status, theme.colors.text.secondary)
}

/// Talia: the X on a tab that is not open, fainter (decided 2026-12-02).
pub fn tab_close_quiet(theme: &Theme, status: Status) -> Style {
    close(theme, status, theme.colors.text.muted)
}

fn close(theme: &Theme, status: Status, rest: Color) -> Style {
    match status {
        Status::Hovered | Status::Pressed => tab_face(
            theme.colors.glass.surface_raised,
            theme.colors.glass.hero,
            999.0,
        ),
        _ => tab_face(Color::TRANSPARENT, rest, 999.0),
    }
}

/// Talia: the + after the tabs, a small quiet tile (decided 2026-12-02).
pub fn tab_add(theme: &Theme, status: Status) -> Style {
    let lit = matches!(status, Status::Hovered | Status::Pressed);
    tab_face(
        if lit {
            theme.colors.glass.surface_raised
        } else {
            theme.colors.glass.surface
        },
        if lit {
            theme.colors.glass.hero
        } else {
            theme.colors.text.secondary
        },
        TAB_ADD_RADIUS,
    )
}

/// Talia: Split at the strip's right end: round, no ground until the
/// pointer is on it (decided 2026-12-02). Its two panes are drawn by
/// [`super::container::tab_split_pane`].
pub fn tab_split(theme: &Theme, status: Status) -> Style {
    let lit = matches!(status, Status::Hovered | Status::Pressed);
    tab_face(
        if lit {
            theme.colors.glass.surface
        } else {
            Color::TRANSPARENT
        },
        theme.colors.text.secondary,
        999.0,
    )
}

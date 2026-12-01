use std::fmt::Display;

use crate::{
    component::{text, tooltip::tooltip_custom},
    font, icon, theme,
    widget::{text_input, *},
};

use bitcoin::Denomination;
use iced::{Length, Padding};

#[derive(Debug, Clone)]
pub struct Value<T> {
    pub value: T,
    pub warning: Option<String>,
    pub valid: bool,
}

impl std::default::Default for Value<String> {
    fn default() -> Self {
        Self {
            value: "".to_string(),
            warning: None,
            valid: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum FormSize {
    Normal,
    Compact,
}

impl FormSize {
    const TEXT_SIZE: f32 = crate::component::text::scale::BODY as f32;
    const LINE_HEIGHT: f32 = 1.3;

    fn height(self) -> f32 {
        match self {
            FormSize::Normal => 40.0,
            FormSize::Compact => 32.0,
        }
    }

    fn padding(self) -> Padding {
        let v = (self.height() - Self::TEXT_SIZE * Self::LINE_HEIGHT) / 2.0;
        Padding {
            top: v,
            bottom: v,
            left: 10.0,
            right: 10.0,
        }
    }
}

fn default_styled<'a, M: 'a + Clone>(input: TextInput<'a, M>) -> TextInput<'a, M> {
    input
        .size(FormSize::TEXT_SIZE as u32)
        .padding(FormSize::Normal.padding())
        .style(theme::text_input::form)
}

pub struct Form<'a, Message> {
    input: TextInput<'a, Message>,
    warning: Option<String>,
    valid: bool,
    label: Option<Element<'a, Message>>,
    fee: bool,
}

impl<'a, Message: 'a> Form<'a, Message>
where
    Message: Clone,
{
    /// Creates a new [`Form`].
    ///
    /// It expects:
    /// - a placeholder
    /// - the current value
    /// - a function that produces a message when the [`Form`] changes
    pub fn new<F>(placeholder: impl Display, value: &Value<String>, on_change: F) -> Self
    where
        F: 'static + Fn(String) -> Message,
    {
        Self {
            input: default_styled(
                text_input::TextInput::new(placeholder, &value.value).on_input(on_change),
            ),
            warning: value.warning.clone(),
            valid: value.valid,
            label: None,
            fee: false,
        }
    }

    /// Creates a new [`Form`] that has a disabled input.
    ///
    /// It expects:
    /// - a placeholder
    /// - the current value
    pub fn new_disabled(placeholder: impl Display, value: &Value<String>) -> Self {
        Self {
            input: default_styled(text_input::TextInput::new(placeholder, &value.value)),
            warning: None, // no warning for disabled form
            valid: value.valid,
            label: None,
            fee: false,
        }
    }

    /// Creates a new [`Form`] that trims input values before applying the `on_change` function.
    ///
    /// It expects:
    /// - a placeholder
    /// - the current value
    /// - a function that produces a message when the [`Form`] changes
    pub fn new_trimmed<F>(placeholder: impl Display, value: &Value<String>, on_change: F) -> Self
    where
        F: 'static + Fn(String) -> Message,
    {
        Self {
            input: default_styled(
                text_input::TextInput::new(placeholder, &value.value)
                    .on_input(move |s| on_change(s.trim().to_string())),
            ),
            warning: value.warning.clone(),
            valid: value.valid,
            label: None,
            fee: false,
        }
    }

    /// Creates a new [`Form`] that restrict input values to valid btc amount before applying the
    /// `on_change` function.
    /// It expects:
    /// - a placeholder
    /// - the current value
    /// - a function that produces a message when the [`Form`] changes
    pub fn new_amount_btc<F>(
        placeholder: impl Display,
        value: &'a Value<String>,
        on_change: F,
    ) -> Self
    where
        F: 'static + Fn(String) -> Message + Clone,
    {
        let on_change_clone = on_change.clone();
        Self {
            input: default_styled(
                text_input::TextInput::new(placeholder, &value.value)
                    .on_input(move |s| {
                        // Talia: a comma is read as the point, as on the
                        // iPhone (decided 2026-11-30).
                        let s = s.replace(',', ".");
                        if bitcoin::Amount::from_str_in(&s, Denomination::Bitcoin).is_ok()
                        || s.is_empty()
                        // In order to allow the user to fix an invalid pasted value, we allow deletion
                        // even if the result is still invalid.
                        // Note that all invalid characters must be deleted before the user can enter
                        // new valid values.
                        || s.chars().count() < value.value.chars().count()
                        {
                            on_change(s)
                        } else {
                            on_change(value.value.clone())
                        }
                    })
                    .on_paste(move |pasted| {
                        // Keep the entire pasted content and perform any required checks or modifications
                        // in the on_change message handler.
                        on_change_clone(pasted)
                    }),
            ),
            warning: value.warning.clone(),
            valid: value.valid,
            label: None,
            fee: false,
        }
    }

    pub fn label(mut self, label: impl Display) -> Self {
        self.label = Some(text::new::b3(label).into());
        self
    }

    pub fn component_label(mut self, component: impl Into<Element<'a, Message>>) -> Self {
        self.label = Some(component.into());
        self
    }

    /// Sets the [`Form`] with a warning message
    pub fn warning(mut self, warning: impl Into<String>) -> Self {
        self.warning = Some(warning.into());
        self
    }

    /// Sets the [`Form`] with a warning message
    pub fn maybe_warning(mut self, warning: Option<impl Into<String>>) -> Self {
        self.warning = warning.map(Into::into);
        self
    }

    /// Sets the padding of the [`Form`].
    pub fn padding(mut self, units: u16) -> Self {
        self.input = self.input.padding(units);
        self
    }

    /// Sets the [`Form`] with a text size
    pub fn size(mut self, size: u32) -> Self {
        self.input = self.input.size(size);
        self
    }

    /// Switch this form from the default [`FormSize::Normal`] to
    /// [`FormSize::Compact`].
    pub fn compact(mut self) -> Self {
        self.input = self.input.padding(FormSize::Compact.padding());
        self
    }

    /// Apply the fee look: a transparent input wrapped in a tinted, shadowed box.
    /// Combine with [`compact`](Self::compact) for the fee input.
    pub fn fee(mut self) -> Self {
        self.input = self.input.style(theme::text_input::fee);
        self.fee = true;
        self
    }

    /// Talia: the figure of the amount card (decided 2026-11-30): the
    /// headline face at the balance's size, set to the right, with no box of
    /// its own because the card is its box.
    pub fn hero(mut self) -> Self {
        self.input = self
            .input
            .style(theme::text_input::hero)
            .font(font::MANROPE_BOLD)
            .size(crate::component::text::scale::HERO)
            .padding(0)
            .align_x(iced::alignment::Horizontal::Right);
        self
    }

    /// Sets the message that should be produced when the [`Form`] is
    /// focused and the enter key is pressed.
    pub fn on_submit(mut self, message: Message) -> Self {
        self.input = self.input.on_submit(message);
        self
    }

    /// Sets the message that should be produced when the [`Form`] is
    /// focused and the enter key is pressed, if `Some`.
    pub fn on_submit_maybe(mut self, on_submit: Option<Message>) -> Self {
        self.input = self.input.on_submit_maybe(on_submit);
        self
    }

    /// Sets the [`Id`] of the [`Form`] input.
    pub fn id(mut self, id: impl Into<text_input::Id>) -> Self {
        self.input = self.input.id(id);
        self
    }
}

impl<'a, Message: 'a + Clone> From<Form<'a, Message>> for Element<'a, Message> {
    fn from(form: Form<'a, Message>) -> Element<'a, Message> {
        form.into_container().into()
    }
}

impl<'a, Message: 'a + Clone> Form<'a, Message> {
    /// Converts the [`Form`] into a [`Container`].
    pub fn into_container(self) -> Container<'a, Message> {
        let styled_input = if !self.valid {
            self.input.style(theme::text_input::invalid)
        } else {
            self.input
        };
        let input: Element<'a, Message> = if self.fee {
            Container::new(styled_input)
                .style(theme::container::form_field)
                .width(Length::Fill)
                .into()
        } else {
            styled_input.into()
        };
        Container::new(
            Column::new()
                .push_maybe(self.label)
                .push(input)
                .push_maybe(if !self.valid {
                    self.warning
                        .map(|message| text::caption(message).style(theme::text::error))
                } else {
                    None
                })
                .width(Length::Fill)
                .spacing(5),
        )
        .width(Length::Fill)
    }
}

/// Talia: where a payment's address lands, as Talia for iPhone draws it
/// (decided 2026-11-30). The address is pasted or scanned and never typed:
/// one field box, with Paste, the address book and Scan inside it at its
/// right end while it is empty, and the address read only with Replace once
/// it is in. A long address is cut in the middle, only when it does not fit.
///
/// On the desktop the empty field can be clicked into (decided 2026-11-30):
/// a paste there (Cmd+V) is read like Paste, and anything typed is never
/// taken: it is handed to `typed` so the screen can say to paste instead.
pub struct AddressField<'a, Message> {
    value: &'a Value<String>,
    label: Option<String>,
    placeholder: String,
    warning: Option<String>,
    paste: (String, Message),
    contacts: Option<(String, Message)>,
    scan: Option<(String, Message)>,
    replace: (String, Message),
    keyboard: Option<Keyboard<'a, Message>>,
}

/// What the empty field does with the keyboard: a paste goes to `pasted`,
/// typing to `typed`; neither changes the field itself.
struct Keyboard<'a, Message> {
    typed: Box<dyn Fn(String) -> Message + 'a>,
    pasted: Box<dyn Fn(String) -> Message + 'a>,
}

/// The field's height: that of the text fields beside it (16 px text on a
/// 1.3 line, 10 px above and below).
const ADDRESS_FIELD_HEIGHT: f32 = 40.8;
/// The icons' size, as on the iPhone.
const ADDRESS_ICON_SIZE: u32 = 22;
/// An icon's click area.
const ADDRESS_CONTROL: f32 = 34.0;
/// The address's size: the mono face reads larger than the text face, so it
/// sits two steps under the 16 px of the fields (the iPhone: 13 under 15).
const ADDRESS_MONO_SIZE: f32 = crate::component::text::scale::SMALL as f32;
/// The face the address is set in: Menlo on the Mac, as on the iPhone.
#[cfg(target_os = "macos")]
const ADDRESS_FONT: iced::Font = iced::Font::with_name("Menlo");
#[cfg(not(target_os = "macos"))]
const ADDRESS_FONT: iced::Font = iced::Font::MONOSPACE;
/// A mono character's width over its size, rounded up so an address is cut
/// before it can touch Replace. Menlo's is 0.602; elsewhere the system's
/// mono face is not known, so there is more room.
#[cfg(target_os = "macos")]
const MONO_ADVANCE: f32 = 0.603;
#[cfg(not(target_os = "macos"))]
const MONO_ADVANCE: f32 = 0.62;

impl<'a, Message: 'a + Clone> AddressField<'a, Message> {
    /// `paste` and `replace` are each a control's name and its message.
    pub fn new(
        placeholder: impl Display,
        value: &'a Value<String>,
        paste: (impl Display, Message),
        replace: (impl Display, Message),
    ) -> Self {
        Self {
            value,
            label: None,
            placeholder: placeholder.to_string(),
            warning: None,
            paste: (paste.0.to_string(), paste.1),
            contacts: None,
            scan: None,
            replace: (replace.0.to_string(), replace.1),
            keyboard: None,
        }
    }

    pub fn label(mut self, label: impl Display) -> Self {
        self.label = Some(label.to_string());
        self
    }

    /// What the field says under itself when the address is not valid.
    pub fn warning(mut self, warning: impl Display) -> Self {
        self.warning = Some(warning.to_string());
        self
    }

    /// The Scan control, where there is a camera reader.
    pub fn scan(mut self, scan: Option<(impl Display, Message)>) -> Self {
        self.scan = scan.map(|(name, message)| (name.to_string(), message));
        self
    }

    /// The address book control, beside Paste.
    pub fn contacts(mut self, contacts: Option<(impl Display, Message)>) -> Self {
        self.contacts = contacts.map(|(name, message)| (name.to_string(), message));
        self
    }

    /// Lets the empty field be clicked into: `pasted` gets what a paste
    /// leaves in it, `typed` what typing would (never kept).
    pub fn keyboard(
        mut self,
        typed: impl Fn(String) -> Message + 'a,
        pasted: impl Fn(String) -> Message + 'a,
    ) -> Self {
        self.keyboard = Some(Keyboard {
            typed: Box::new(typed),
            pasted: Box::new(pasted),
        });
        self
    }
}

impl<'a, Message: 'a + Clone> From<AddressField<'a, Message>> for Element<'a, Message> {
    fn from(field: AddressField<'a, Message>) -> Element<'a, Message> {
        let invalid = !field.value.valid;
        let field_box: Element<'a, Message> = if field.value.value.is_empty() {
            let control = |glyph: iced::widget::Text<'a, theme::Theme>,
                           (name, message): (String, Message)| {
                tooltip_custom(
                    text::caption(name),
                    Button::new(
                        Container::new(glyph.size(ADDRESS_ICON_SIZE))
                            .center_x(Length::Fixed(ADDRESS_CONTROL))
                            .center_y(Length::Fixed(ADDRESS_CONTROL)),
                    )
                    .padding(0)
                    .style(theme::button::field_control)
                    .on_press(message),
                    iced::widget::tooltip::Position::Top,
                )
            };
            let paste = field.paste.1.clone();
            let controls = |row: Row<'a, Message>| {
                row.push(control(icon::clipboard_icon(), field.paste))
                    .push_maybe(
                        field
                            .contacts
                            .map(|contacts| control(icon::address_book_icon(), contacts)),
                    )
                    .push_maybe(field.scan.map(|scan| control(icon::scan_icon(), scan)))
                    .height(Length::Fill)
                    .align_y(iced::Alignment::Center)
            };
            match field.keyboard {
                Some(Keyboard { typed, pasted }) => {
                    let input = text_input::TextInput::new(&field.placeholder, "")
                        .on_input(typed)
                        .on_paste(pasted)
                        .size(text::P1_SIZE)
                        .padding(Padding {
                            top: 0.0,
                            bottom: 0.0,
                            left: 0.0,
                            right: 8.0,
                        })
                        .style(theme::text_input::fee)
                        .width(Length::Fill);
                    Container::new(controls(Row::new().push(input)))
                        .padding(Padding {
                            top: 0.0,
                            bottom: 0.0,
                            left: 10.0,
                            right: 4.0,
                        })
                        .width(Length::Fill)
                        .height(Length::Fixed(ADDRESS_FIELD_HEIGHT))
                        .style(if invalid {
                            theme::container::form_field_invalid
                        } else {
                            theme::container::form_field
                        })
                        .into()
                }
                // A click anywhere on the field pastes, as on the iPhone.
                None => Button::new(controls(
                    Row::new().push(
                        Container::new(
                            text::p1_regular(field.placeholder)
                                .style(theme::text::field_placeholder),
                        )
                        .width(Length::Fill),
                    ),
                ))
                .padding(Padding {
                    top: 0.0,
                    bottom: 0.0,
                    left: 10.0,
                    right: 4.0,
                })
                .width(Length::Fill)
                .height(Length::Fixed(ADDRESS_FIELD_HEIGHT))
                .style(theme::button::field)
                .on_press(paste)
                .into(),
            }
        } else {
            let address = field.value.value.as_str();
            let shown = iced::widget::responsive(move |size| {
                let fits = (size.width / (ADDRESS_MONO_SIZE * MONO_ADVANCE)).floor() as usize;
                Container::new(
                    iced::widget::Text::new(cut_in_the_middle(address, fits))
                        .font(ADDRESS_FONT)
                        .size(ADDRESS_MONO_SIZE)
                        .wrapping(iced::widget::text::Wrapping::None)
                        .style(theme::text::primary),
                )
                .center_y(Length::Fill)
                .into()
            });
            let replace = Button::new(
                text::p1_regular(field.replace.0)
                    .font(font::MEDIUM)
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .padding([0, 8])
            .style(theme::button::field_control)
            .on_press(field.replace.1);
            Container::new(
                Row::new()
                    .push(shown)
                    .push(replace)
                    .align_y(iced::Alignment::Center),
            )
            .padding(Padding {
                top: 0.0,
                bottom: 0.0,
                left: 10.0,
                right: 4.0,
            })
            .width(Length::Fill)
            .height(Length::Fixed(ADDRESS_FIELD_HEIGHT))
            .style(if invalid {
                theme::container::form_field_invalid
            } else {
                theme::container::form_field
            })
            .into()
        };
        Column::new()
            .push_maybe(field.label.map(text::new::b3))
            .push(field_box)
            .push_maybe(if invalid {
                // The value's own reason first ("paste instead of typing"),
                // else the field's.
                field
                    .value
                    .warning
                    .clone()
                    .or(field.warning)
                    .map(|message| text::caption(message).style(theme::text::error))
            } else {
                None
            })
            .width(Length::Fill)
            .spacing(5)
            .into()
    }
}

/// `text` whole when it has at most `fits` characters, else its two ends
/// around "…", `fits` characters in all.
fn cut_in_the_middle(text: &str, fits: usize) -> String {
    let count = text.chars().count();
    if count <= fits {
        return text.to_string();
    }
    let kept = fits.saturating_sub(1);
    let head = kept.div_ceil(2);
    let tail = kept - head;
    text.chars()
        .take(head)
        .chain(std::iter::once('…'))
        .chain(text.chars().skip(count - tail))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::cut_in_the_middle;

    #[test]
    fn an_address_that_fits_is_whole() {
        assert_eq!(cut_in_the_middle("tb1qabcdef", 10), "tb1qabcdef");
        assert_eq!(cut_in_the_middle("", 0), "");
    }

    #[test]
    fn a_long_address_keeps_both_ends() {
        assert_eq!(cut_in_the_middle("tb1qabcdefghij", 9), "tb1q…ghij");
        assert_eq!(cut_in_the_middle("tb1qabcdefghij", 8), "tb1q…hij");
        assert_eq!(cut_in_the_middle("tb1qabcdefghij", 1), "…");
        assert_eq!(cut_in_the_middle("tb1qabcdefghij", 0), "…");
    }

    #[test]
    fn text_that_is_not_ascii_is_cut_by_character() {
        assert_eq!(cut_in_the_middle("äöüßäöüß", 5), "äö…üß");
    }
}

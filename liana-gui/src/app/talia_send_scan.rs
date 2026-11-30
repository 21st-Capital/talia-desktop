//! Talia Desktop: reading a payment address on Send with the Mac's camera
//! (decided 2026-11-30), as Talia for iPhone's Send does.
//!
//! The camera and the reader are those of the vault import
//! (crate::talia_camera: Apple's AVFoundation films, Apple's Vision reads).
//! A code holding a bitcoin address, or a payment request ("bitcoin:" with
//! an amount and a label), fills the recipient's fields as if the client had
//! pasted them; the address is then checked by the field itself, network
//! included. Nothing is sent anywhere and no picture is kept.

use std::str::FromStr;

use iced::{
    widget::{column, image, Space},
    Alignment, Length, Subscription, Task,
};
use liana::miniscript::bitcoin::{address::NetworkUnchecked, Address, Amount, Denomination};
use liana_ui::{
    component::{button, modal, text::new},
    theme,
    widget::{modal::Modal, Container, Element},
};

use crate::{
    app::{message::Message, view},
    t,
    talia_camera::{self, Access, Event as CameraEvent},
};

/// The preview's size in the window.
const PREVIEW: (f32, f32) = (480.0, 270.0);

/// What the window's buttons ask for.
#[derive(Debug, Clone)]
pub enum Action {
    Close,
    Again,
    OpenSettings,
}

/// What comes back from the camera.
#[derive(Debug, Clone)]
pub enum Event {
    Access(Access),
    Camera(CameraEvent),
}

/// A payment read from a code: the address, and from a payment request its
/// amount (in BTC, as written) and label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    pub address: String,
    pub amount_btc: Option<String>,
    pub label: Option<String>,
}

enum Phase {
    Asking,
    Denied,
    NoCamera,
    Scanning { preview: Option<image::Handle> },
    Failed(String),
}

/// The scanner window over Send, for the recipient at `index`.
pub struct SendScan {
    pub index: usize,
    phase: Phase,
}

/// What the Send screen does after a message.
pub enum Outcome {
    Stay(Task<Message>),
    Closed,
    Read(Payment),
}

impl SendScan {
    pub fn open(index: usize) -> (Self, Task<Message>) {
        (
            Self {
                index,
                phase: Phase::Asking,
            },
            ask(),
        )
    }

    pub fn update(&mut self, message: Message) -> Outcome {
        match message {
            Message::View(view::Message::TaliaSendScan(action)) => match action {
                Action::Close => return Outcome::Closed,
                Action::OpenSettings => talia_camera::open_privacy_settings(),
                Action::Again => {
                    self.phase = Phase::Asking;
                    return Outcome::Stay(ask());
                }
            },
            Message::TaliaSendScan(Event::Access(access)) => {
                self.phase = match access {
                    Access::Granted => Phase::Scanning { preview: None },
                    Access::Denied => Phase::Denied,
                    Access::NoCamera => Phase::NoCamera,
                }
            }
            Message::TaliaSendScan(Event::Camera(CameraEvent::Failed(e))) => {
                self.phase = Phase::Failed(e)
            }
            Message::TaliaSendScan(Event::Camera(CameraEvent::Frame { preview, codes })) => {
                if let Phase::Scanning { preview: shown } = &mut self.phase {
                    *shown = Some(preview);
                    if let Some(code) = codes.first() {
                        return match read_payment(code) {
                            Some(payment) => Outcome::Read(payment),
                            None => {
                                self.phase = Phase::Failed(t!("talia-send-scan-not-address"));
                                Outcome::Stay(Task::none())
                            }
                        };
                    }
                }
            }
            _ => {}
        }
        Outcome::Stay(Task::none())
    }

    /// The camera, only while it is needed.
    pub fn subscription(&self) -> Subscription<Message> {
        if matches!(self.phase, Phase::Scanning { .. }) {
            Subscription::run(talia_camera::events)
                .map(|e| Message::TaliaSendScan(Event::Camera(e)))
        } else {
            Subscription::none()
        }
    }

    pub fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        let close = view::Message::TaliaSendScan(Action::Close);
        let body: Element<'a, view::Message> = match &self.phase {
            Phase::Asking => caption(t!("talia-scan-asking")),
            Phase::NoCamera => caption(t!("talia-scan-no-camera")),
            Phase::Denied => column![
                caption(t!("talia-scan-denied")),
                button::secondary(None, t!("talia-scan-open-settings"))
                    .on_press(view::Message::TaliaSendScan(Action::OpenSettings)),
            ]
            .spacing(15)
            .into(),
            Phase::Failed(e) => column![
                new::caption(e.clone()).style(theme::text::error),
                button::secondary(None, t!("talia-scan-again"))
                    .on_press(view::Message::TaliaSendScan(Action::Again)),
            ]
            .spacing(15)
            .into(),
            Phase::Scanning { preview } => {
                let picture: Element<'a, view::Message> = match preview {
                    Some(handle) => image::Image::new(handle.clone())
                        .width(Length::Fixed(PREVIEW.0))
                        .height(Length::Fixed(PREVIEW.1))
                        .into(),
                    None => Space::new()
                        .width(Length::Fixed(PREVIEW.0))
                        .height(Length::Fixed(PREVIEW.1))
                        .into(),
                };
                column![Container::new(picture).style(theme::card::simple)]
                    .align_x(Alignment::Center)
                    .width(Length::Fill)
                    .into()
            }
        };
        Modal::new(
            content,
            modal::modal_view(
                // "Hold the QR code up" only while the camera is on.
                Some(match self.phase {
                    Phase::Asking | Phase::Scanning { .. } => t!("talia-scan-title"),
                    _ => t!("talia-scan-qr"),
                }),
                None,
                Some(close.clone()),
                modal::ModalWidth::L,
                body,
            ),
        )
        .on_blur(Some(close))
        .into()
    }
}

fn ask() -> Task<Message> {
    Task::perform(talia_camera::authorize(), |access| {
        Message::TaliaSendScan(Event::Access(access))
    })
}

fn caption<'a>(text: String) -> Element<'a, view::Message> {
    new::caption(text).style(theme::text::secondary).into()
}

/// The payment a code holds: a bare address, or a payment request
/// (BIP 21: "bitcoin:<address>?amount=<BTC>&label=<text>"). None for
/// anything else, and for a request with a requirement this app does not
/// know ("req-"), as BIP 21 asks.
pub fn read_payment(code: &str) -> Option<Payment> {
    let code = code.trim();
    let (address, query) = match code.get(..8) {
        Some(scheme) if scheme.eq_ignore_ascii_case("bitcoin:") => {
            match code[8..].split_once('?') {
                Some((address, query)) => (address, Some(query)),
                None => (&code[8..], None),
            }
        }
        _ => (code, None),
    };
    // A code written in capitals (a payment request often is, to keep the
    // code small) holds a bech32 address that is lower case.
    let lower = address.to_ascii_lowercase();
    let address = if ["bc1", "tb1", "bcrt1"].iter().any(|p| lower.starts_with(p)) {
        lower
    } else {
        address.to_string()
    };
    Address::<NetworkUnchecked>::from_str(&address).ok()?;

    let mut payment = Payment {
        address,
        amount_btc: None,
        label: None,
    };
    for pair in query.unwrap_or("").split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = key.to_ascii_lowercase();
        if key.starts_with("req-") {
            return None;
        }
        let value = percent_decoded(value);
        match key.as_str() {
            "amount" => {
                Amount::from_str_in(&value, Denomination::Bitcoin).ok()?;
                payment.amount_btc = Some(value);
            }
            "label" if !value.is_empty() => payment.label = Some(value),
            _ => {}
        }
    }
    Some(payment)
}

/// "%20"-style escapes undone, and "+" read as a space; bytes that do not
/// make text are left out.
fn percent_decoded(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 3 <= bytes.len() {
            let byte = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            if let Some(byte) = byte {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDR: &str = "tb1qvt5s0v2uhuna2sjnn84ldu8m2r4m3rcclfw5ch";

    #[test]
    fn a_bare_address() {
        assert_eq!(
            read_payment(ADDR),
            Some(Payment {
                address: ADDR.into(),
                amount_btc: None,
                label: None
            })
        );
    }

    #[test]
    fn a_payment_request_with_amount_and_label() {
        let p = read_payment(&format!("bitcoin:{ADDR}?amount=0.0015&label=Rent%20Nov")).unwrap();
        assert_eq!(p.address, ADDR);
        assert_eq!(p.amount_btc.as_deref(), Some("0.0015"));
        assert_eq!(p.label.as_deref(), Some("Rent Nov"));
    }

    #[test]
    fn a_request_in_capitals_gives_the_lower_case_address() {
        let p = read_payment(&format!("BITCOIN:{}", ADDR.to_ascii_uppercase())).unwrap();
        assert_eq!(p.address, ADDR);
    }

    #[test]
    fn anything_else_is_not_a_payment() {
        assert_eq!(read_payment("hello"), None);
        assert_eq!(read_payment("bitcoin:"), None);
        assert_eq!(read_payment(&format!("bitcoin:{ADDR}?amount=lots")), None);
        assert_eq!(
            read_payment(&format!("bitcoin:{ADDR}?req-somethingnew=1")),
            None
        );
    }

    #[test]
    fn escapes_are_undone() {
        assert_eq!(percent_decoded("a%20b+c"), "a b c");
        assert_eq!(percent_decoded("100%"), "100%");
        assert_eq!(percent_decoded("%zz"), "%zz");
    }
}

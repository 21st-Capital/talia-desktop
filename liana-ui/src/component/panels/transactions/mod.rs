/// Talia: the page a transaction ends on (decided 2026-12-30).
pub mod sent;

use iced::{alignment::Horizontal, widget::column, Alignment, Length};

use crate::{
    component::{
        status::{status_text, Status},
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Element, Row},
};

/// Talia: the top of a transaction's page, as on the iPhone (decided
/// 2026-11-30): a quiet line saying what it is ("Sent · Rent Nov"), the
/// amount in the largest type on the page, its value in money, then where it
/// stands as lines of coloured text. It starts on the left like the balance
/// on Home (decided 2026-11-30). A self-transfer has no amount
/// to show: its name is the figure and its note the quiet line.
pub fn hero<'a, M: 'a>(
    kicker: Option<String>,
    figure: String,
    fiat: Option<String>,
    statuses: Vec<Status>,
) -> Element<'a, M> {
    let kicker = kicker.map(|kicker| new::caption_semi(kicker).style(theme::text::secondary));
    let figure = new::d0(figure)
        .style(theme::text::hero)
        .align_x(Horizontal::Left);
    let fiat = fiat.map(|fiat| new::b3(fiat).style(theme::text::secondary));
    let statuses = (!statuses.is_empty()).then(|| {
        statuses.into_iter().fold(
            Row::new().spacing(HSpacing::L).align_y(Alignment::Center),
            |row, status| row.push(status_text(status.text, status.tone)),
        )
    });
    column![kicker, figure, fiat, statuses]
        .spacing(VSpacing::XS)
        .align_x(Horizontal::Left)
        .width(Length::Fill)
        .into()
}

/// The kicker of [`hero`]: what the transaction is, then its note.
pub fn hero_kicker(kind: impl std::fmt::Display, note: Option<&str>) -> String {
    match note.map(str::trim).filter(|note| !note.is_empty()) {
        Some(note) => format!("{kind} · {note}"),
        None => kind.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kicker_never_reads_no_label() {
        assert_eq!(hero_kicker("Sent", Some("Rent Nov")), "Sent · Rent Nov");
        assert_eq!(hero_kicker("Sent", None), "Sent");
        assert_eq!(hero_kicker("Received", Some("  ")), "Received");
    }
}

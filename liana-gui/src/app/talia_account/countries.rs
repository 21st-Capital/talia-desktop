//! Country names for the Profile page, as Talia for iPhone has them (decided
//! 2026-11-30). The backend stores the English short name ("Germany"); a
//! person reads and types the name in the app's language. `shown` gives a
//! stored name in the app's language, `matches` searches the shown names
//! and the English ones, and `stored` turns what was typed or picked back
//! into the English name that is sent.
//!
//! The table is data, English and German side by side (the iPhone app's
//! catalog); other languages read the English name.

use liana_i18n::{current_locale, SupportedLocale};

/// (English, German), in the iPhone app's order.
const COUNTRIES: &[(&str, &str)] = &[
    ("Afghanistan", "Afghanistan"),
    ("Albania", "Albanien"),
    ("Algeria", "Algerien"),
    ("Andorra", "Andorra"),
    ("Angola", "Angola"),
    ("Antigua and Barbuda", "Antigua und Barbuda"),
    ("Argentina", "Argentinien"),
    ("Armenia", "Armenien"),
    ("Australia", "Australien"),
    ("Austria", "Österreich"),
    ("Azerbaijan", "Aserbaidschan"),
    ("Bahamas", "Bahamas"),
    ("Bahrain", "Bahrain"),
    ("Bangladesh", "Bangladesch"),
    ("Barbados", "Barbados"),
    ("Belarus", "Belarus"),
    ("Belgium", "Belgien"),
    ("Belize", "Belize"),
    ("Benin", "Benin"),
    ("Bhutan", "Bhutan"),
    ("Bolivia", "Bolivien"),
    ("Bosnia and Herzegovina", "Bosnien und Herzegowina"),
    ("Botswana", "Botswana"),
    ("Brazil", "Brasilien"),
    ("Brunei", "Brunei"),
    ("Bulgaria", "Bulgarien"),
    ("Burkina Faso", "Burkina Faso"),
    ("Burundi", "Burundi"),
    ("Cabo Verde", "Kap Verde"),
    ("Cambodia", "Kambodscha"),
    ("Cameroon", "Kamerun"),
    ("Canada", "Kanada"),
    ("Central African Republic", "Zentralafrikanische Republik"),
    ("Chad", "Tschad"),
    ("Chile", "Chile"),
    ("China", "China"),
    ("Colombia", "Kolumbien"),
    ("Comoros", "Komoren"),
    ("Congo", "Kongo"),
    ("Costa Rica", "Costa Rica"),
    ("Croatia", "Kroatien"),
    ("Cuba", "Kuba"),
    ("Cyprus", "Zypern"),
    ("Czechia", "Tschechien"),
    (
        "Democratic Republic of the Congo",
        "Demokratische Republik Kongo",
    ),
    ("Denmark", "Dänemark"),
    ("Djibouti", "Dschibuti"),
    ("Dominica", "Dominica"),
    ("Dominican Republic", "Dominikanische Republik"),
    ("Ecuador", "Ecuador"),
    ("Egypt", "Ägypten"),
    ("El Salvador", "El Salvador"),
    ("Equatorial Guinea", "Äquatorialguinea"),
    ("Eritrea", "Eritrea"),
    ("Estonia", "Estland"),
    ("Eswatini", "Eswatini"),
    ("Ethiopia", "Äthiopien"),
    ("Fiji", "Fidschi"),
    ("Finland", "Finnland"),
    ("France", "Frankreich"),
    ("Gabon", "Gabun"),
    ("Gambia", "Gambia"),
    ("Georgia", "Georgien"),
    ("Germany", "Deutschland"),
    ("Ghana", "Ghana"),
    ("Greece", "Griechenland"),
    ("Grenada", "Grenada"),
    ("Guatemala", "Guatemala"),
    ("Guinea", "Guinea"),
    ("Guinea-Bissau", "Guinea-Bissau"),
    ("Guyana", "Guyana"),
    ("Haiti", "Haiti"),
    ("Honduras", "Honduras"),
    ("Hungary", "Ungarn"),
    ("Iceland", "Island"),
    ("India", "Indien"),
    ("Indonesia", "Indonesien"),
    ("Iran", "Iran"),
    ("Iraq", "Irak"),
    ("Ireland", "Irland"),
    ("Israel", "Israel"),
    ("Italy", "Italien"),
    ("Ivory Coast", "Elfenbeinküste"),
    ("Jamaica", "Jamaika"),
    ("Japan", "Japan"),
    ("Jordan", "Jordanien"),
    ("Kazakhstan", "Kasachstan"),
    ("Kenya", "Kenia"),
    ("Kiribati", "Kiribati"),
    ("Kuwait", "Kuwait"),
    ("Kyrgyzstan", "Kirgisistan"),
    ("Laos", "Laos"),
    ("Latvia", "Lettland"),
    ("Lebanon", "Libanon"),
    ("Lesotho", "Lesotho"),
    ("Liberia", "Liberia"),
    ("Libya", "Libyen"),
    ("Liechtenstein", "Liechtenstein"),
    ("Lithuania", "Litauen"),
    ("Luxembourg", "Luxemburg"),
    ("Madagascar", "Madagaskar"),
    ("Malawi", "Malawi"),
    ("Malaysia", "Malaysia"),
    ("Maldives", "Malediven"),
    ("Mali", "Mali"),
    ("Malta", "Malta"),
    ("Marshall Islands", "Marshallinseln"),
    ("Mauritania", "Mauretanien"),
    ("Mauritius", "Mauritius"),
    ("Mexico", "Mexiko"),
    ("Micronesia", "Mikronesien"),
    ("Moldova", "Moldau"),
    ("Monaco", "Monaco"),
    ("Mongolia", "Mongolei"),
    ("Montenegro", "Montenegro"),
    ("Morocco", "Marokko"),
    ("Mozambique", "Mosambik"),
    ("Myanmar", "Myanmar"),
    ("Namibia", "Namibia"),
    ("Nauru", "Nauru"),
    ("Nepal", "Nepal"),
    ("Netherlands", "Niederlande"),
    ("New Zealand", "Neuseeland"),
    ("Nicaragua", "Nicaragua"),
    ("Niger", "Niger"),
    ("Nigeria", "Nigeria"),
    ("North Korea", "Nordkorea"),
    ("North Macedonia", "Nordmazedonien"),
    ("Norway", "Norwegen"),
    ("Oman", "Oman"),
    ("Pakistan", "Pakistan"),
    ("Palau", "Palau"),
    ("Palestine", "Palästina"),
    ("Panama", "Panama"),
    ("Papua New Guinea", "Papua-Neuguinea"),
    ("Paraguay", "Paraguay"),
    ("Peru", "Peru"),
    ("Philippines", "Philippinen"),
    ("Poland", "Polen"),
    ("Portugal", "Portugal"),
    ("Qatar", "Katar"),
    ("Romania", "Rumänien"),
    ("Russia", "Russland"),
    ("Rwanda", "Ruanda"),
    ("Saint Kitts and Nevis", "St. Kitts und Nevis"),
    ("Saint Lucia", "St. Lucia"),
    (
        "Saint Vincent and the Grenadines",
        "St. Vincent und die Grenadinen",
    ),
    ("Samoa", "Samoa"),
    ("San Marino", "San Marino"),
    ("Sao Tome and Principe", "São Tomé und Príncipe"),
    ("Saudi Arabia", "Saudi-Arabien"),
    ("Senegal", "Senegal"),
    ("Serbia", "Serbien"),
    ("Seychelles", "Seychellen"),
    ("Sierra Leone", "Sierra Leone"),
    ("Singapore", "Singapur"),
    ("Slovakia", "Slowakei"),
    ("Slovenia", "Slowenien"),
    ("Solomon Islands", "Salomonen"),
    ("Somalia", "Somalia"),
    ("South Africa", "Südafrika"),
    ("South Korea", "Südkorea"),
    ("South Sudan", "Südsudan"),
    ("Spain", "Spanien"),
    ("Sri Lanka", "Sri Lanka"),
    ("Sudan", "Sudan"),
    ("Suriname", "Suriname"),
    ("Sweden", "Schweden"),
    ("Switzerland", "Schweiz"),
    ("Syria", "Syrien"),
    ("Taiwan", "Taiwan"),
    ("Tajikistan", "Tadschikistan"),
    ("Tanzania", "Tansania"),
    ("Thailand", "Thailand"),
    ("Timor-Leste", "Osttimor"),
    ("Togo", "Togo"),
    ("Tonga", "Tonga"),
    ("Trinidad and Tobago", "Trinidad und Tobago"),
    ("Tunisia", "Tunesien"),
    ("Turkey", "Türkei"),
    ("Turkmenistan", "Turkmenistan"),
    ("Tuvalu", "Tuvalu"),
    ("Uganda", "Uganda"),
    ("Ukraine", "Ukraine"),
    ("United Arab Emirates", "Vereinigte Arabische Emirate"),
    ("United Kingdom", "Vereinigtes Königreich"),
    ("United States", "Vereinigte Staaten"),
    ("Uruguay", "Uruguay"),
    ("Uzbekistan", "Usbekistan"),
    ("Vanuatu", "Vanuatu"),
    ("Vatican City", "Vatikanstadt"),
    ("Venezuela", "Venezuela"),
    ("Vietnam", "Vietnam"),
    ("Yemen", "Jemen"),
    ("Zambia", "Sambia"),
    ("Zimbabwe", "Simbabwe"),
];

fn german() -> bool {
    current_locale() == SupportedLocale::De
}

fn in_language(entry: &(&'static str, &'static str), german: bool) -> &'static str {
    if german {
        entry.1
    } else {
        entry.0
    }
}

/// Lower case with accents and umlauts folded, for search and comparison
/// ("osterreich" finds "Österreich").
fn fold(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// A stored (English) country name in the app's language; any other text as
/// it is.
pub fn shown(stored: &str) -> String {
    shown_in(stored, german())
}

fn shown_in(stored: &str, german: bool) -> String {
    COUNTRIES
        .iter()
        .find(|c| c.0 == stored)
        .map(|c| in_language(c, german).to_string())
        .unwrap_or_else(|| stored.to_string())
}

/// Prefix matches first, then the names that contain the text, as shown
/// names, at most `limit`. The English name matches too, so "Germany" finds
/// "Deutschland".
pub fn matches(query: &str, limit: usize) -> Vec<String> {
    matches_in(query, limit, german())
}

fn matches_in(query: &str, limit: usize, german: bool) -> Vec<String> {
    let q = fold(query);
    if q.is_empty() {
        return Vec::new();
    }
    let mut rows: Vec<(String, [String; 2], &'static str)> = COUNTRIES
        .iter()
        .map(|c| {
            let shown = in_language(c, german);
            (fold(shown), [fold(shown), fold(c.0)], shown)
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let starts: Vec<&'static str> = rows
        .iter()
        .filter(|r| r.1.iter().any(|k| k.starts_with(&q)))
        .map(|r| r.2)
        .collect();
    let contains = rows
        .iter()
        .filter(|r| !starts.contains(&r.2) && r.1.iter().any(|k| k.contains(&q)))
        .map(|r| r.2);
    starts
        .iter()
        .copied()
        .chain(contains)
        .take(limit)
        .map(str::to_string)
        .collect()
}

/// The stored (English) name for a country typed or picked in the app's
/// language or in English, or `None` when it is none of the known ones.
pub fn stored(value: &str) -> Option<&'static str> {
    let v = fold(value);
    if v.is_empty() {
        return None;
    }
    COUNTRIES
        .iter()
        .find(|c| fold(c.0) == v || fold(c.1) == v)
        .map(|c| c.0)
}

/// Whether the value names one of the known countries.
pub fn is_known(value: &str) -> bool {
    stored(value).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_name_reads_in_the_language() {
        assert_eq!(shown_in("Germany", true), "Deutschland");
        assert_eq!(shown_in("Germany", false), "Germany");
        assert_eq!(shown_in("Atlantis", true), "Atlantis");
    }

    #[test]
    fn typed_names_go_back_to_english() {
        assert_eq!(stored("deutschland"), Some("Germany"));
        assert_eq!(stored(" Germany "), Some("Germany"));
        assert_eq!(stored("osterreich"), Some("Austria"));
        assert_eq!(
            stored("Vereinigte Arabische Emirate"),
            Some("United Arab Emirates")
        );
        assert_eq!(stored("Atlantis"), None);
        assert!(!is_known(""));
    }

    #[test]
    fn search_finds_prefixes_first_and_english_names_too() {
        assert_eq!(
            matches_in("ger", 5, false),
            vec!["Germany", "Algeria", "Niger", "Nigeria"]
        );
        assert_eq!(matches_in("germany", 5, true), vec!["Deutschland"]);
        assert!(matches_in("", 5, true).is_empty());
        assert_eq!(matches_in("a", 3, false).len(), 3);
    }

    #[test]
    fn german_names_keep_swiss_spelling() {
        assert!(COUNTRIES.iter().all(|c| !c.1.contains('ß')));
    }
}

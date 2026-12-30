use std::ops::RangeInclusive;

use crate::i18n::{Language, phrase, text};
use crate::view::cut::image_at;
use crate::view::time::Zone;

pub const UNKNOWN: &str = "—";
const KIB: f64 = 1024.0;
const MIB: f64 = KIB * 1024.0;
const GIB: f64 = MIB * 1024.0;
const TIB: f64 = GIB * 1024.0;
pub(crate) const SILENT_DB: f64 = -60.0;
pub const MINUS_INFINITY: &str = "\u{2212}\u{221e}";

const MONTHS_FR: [&str; 12] = [
    "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
    "déc.",
];
const MONTHS_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTHS_ES: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
];

pub fn dimensions(width: u32, height: u32) -> String {
    format!("{width}×{height}")
}

// A line may end at a space and after a slash: a number would lose its unit, or half of it.
pub fn unbroken(measure: &str) -> String {
    measure.replace(' ', "\u{a0}").replace('/', "/\u{2060}")
}

pub fn signed(value: i32) -> String {
    let sign = match value {
        1.. => "+",
        0 => "",
        _ => "\u{2212}",
    };
    format!("{sign}{}", value.unsigned_abs())
}

pub fn clock(total_seconds: f64) -> String {
    let seconds = total_seconds.max(0.0) as u64;
    let (hours, minutes, rest) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{rest:02}")
    } else {
        format!("{minutes:02}:{rest:02}")
    }
}

// Two cards or two screens of one model: a number tells them apart.
pub fn numbered(names: &[String]) -> Vec<String> {
    let count = |among: &[String], name| among.iter().filter(|other| *other == name).count();
    let told = names.iter().enumerate().map(|(index, name)| {
        if count(names, name) > 1 {
            format!("{name} #{}", count(&names[..=index], name))
        } else {
            name.clone()
        }
    });
    told.collect()
}

// Several things one after the other, as the language separates them.
pub fn joined(language: Language, things: &[String]) -> String {
    let separator = match language {
        Language::ZhCn => "\u{ff0c}",
        _ => ", ",
    };
    things.join(separator)
}

// What a screen reader says in one go, without the parts that have nothing to say.
pub fn read_together(language: Language, parts: &[&str]) -> String {
    let parts = parts.iter().filter(|part| !part.is_empty());
    let parts: Vec<String> = parts.map(|part| (*part).to_owned()).collect();
    joined(language, &parts)
}

pub fn two_sentences(language: Language, first: &str, second: &str) -> String {
    let stop = match language {
        Language::ZhCn => "\u{3002}",
        _ => ". ",
    };
    format!("{first}{stop}{second}")
}

// Names of a list, which Chinese does not separate as it does two parts of a sentence.
pub fn enumerated(language: Language, names: &[String]) -> String {
    let separator = match language {
        Language::ZhCn => "\u{3001}",
        _ => ", ",
    };
    names.join(separator)
}

// What was typed in a number field: nothing readable keeps the value shown before.
pub fn typed_number(typed: &str, range: &RangeInclusive<i32>) -> Option<i32> {
    let number: f64 = typed.trim().replace(',', ".").parse().ok()?;
    number
        .is_finite()
        .then(|| (number.round() as i32).clamp(*range.start(), *range.end()))
}

// A name keeps one space between its words.
pub fn typed_name(typed: &str) -> String {
    typed.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn track_number(index: usize) -> String {
    format!("{:02}", index + 1)
}

pub fn precise_time(seconds: f64, fps: f64) -> String {
    let hundredths = (image_at(seconds, fps) * 100.0).round() as u64;
    let whole = clock((hundredths / 100) as f64);
    format!("{whole}.{:02}", hundredths % 100)
}

// Hours and minutes may be left out, as in "1:02:03.45", "2:03,4" or "3".
pub fn typed_time(typed: &str) -> Option<f64> {
    let typed = typed.trim().replace(',', ".");
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let (whole, hundredths) = typed.split_once('.').unwrap_or((&typed, "0"));
    let parts: Vec<&str> = whole.split(':').collect();
    if parts.len() > 3 || !digits(hundredths) || !parts.iter().all(|part| digits(part)) {
        return None;
    }
    let hundredths: f64 = format!("0.{hundredths}").parse().ok()?;
    let parts = parts.iter().map(|part| part.parse::<f64>());
    let whole = parts.reduce(|all, part| Ok(all? * 60.0 + part?))?.ok()?;
    Some(whole + hundredths)
}

pub fn number(language: Language, value: f64, max_decimals: usize) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let (group, point) = match language {
        Language::Fr => ('\u{202f}', ','),
        Language::En | Language::ZhCn => (',', '.'),
        Language::Es => ('.', ','),
    };
    let (whole, decimals) = rounded_digits(value.abs(), max_decimals);
    // Spanish groups the digits from five of them on: https://github.com/unicode-org/cldr/blob/main/common/main/es.xml (minimumGroupingDigits)
    let grouped = language != Language::Es || whole.len() > 4;
    let mut shown = String::new();
    if value.is_sign_negative() {
        shown.push('-');
    }
    for (place, digit) in whole.chars().enumerate() {
        if grouped && place > 0 && (whole.len() - place).is_multiple_of(3) {
            shown.push(group);
        }
        shown.push(digit);
    }
    if !decimals.is_empty() {
        shown.push(point);
        shown.push_str(&decimals);
    }
    shown
}

fn rounded_digits(value: f64, max_decimals: usize) -> (String, String) {
    let exact = value.to_string();
    let (whole, decimals) = exact.split_once('.').unwrap_or((&exact, ""));
    let kept = decimals.len().min(max_decimals);
    let rounds_up = decimals
        .as_bytes()
        .get(kept)
        .is_some_and(|digit| *digit >= b'5');
    let mut digits = format!("0{whole}{}", &decimals[..kept]).into_bytes();
    if rounds_up {
        for digit in digits.iter_mut().rev() {
            if *digit < b'9' {
                *digit += 1;
                break;
            }
            *digit = b'0';
        }
    }
    let digits: String = digits.into_iter().map(char::from).collect();
    let (whole, decimals) = digits.split_at(digits.len() - kept);
    let whole = whole.trim_start_matches('0');
    (
        if whole.is_empty() { "0" } else { whole }.to_owned(),
        decimals.trim_end_matches('0').to_owned(),
    )
}

pub fn percent(language: Language, value: f64, decimals: usize) -> String {
    let value = number(language, value, decimals);
    phrase(language, "units.percent", &[("value", value.into())])
}

pub fn bytes(language: Language, value: u64, megabyte_decimals: usize) -> String {
    let value = value as f64;
    let (key, unit, decimals) = if value >= TIB {
        ("units.tb", TIB, 1)
    } else if value >= GIB {
        ("units.gb", GIB, 1)
    } else if value >= MIB {
        ("units.mb", MIB, megabyte_decimals)
    } else {
        ("units.kb", KIB, 0)
    };
    let shown = number(language, value / unit, decimals);
    phrase(language, key, &[("value", shown.into())])
}

pub fn decibels(linear: f64) -> f64 {
    if linear > 0.0 {
        20.0 * linear.log10()
    } else {
        f64::NEG_INFINITY
    }
}

pub fn decibel_label(language: Language, db: f64) -> String {
    if !db.is_finite() || db <= SILENT_DB {
        return MINUS_INFINITY.to_owned();
    }
    let shown = number(language, db, 1).replace('-', "\u{2212}");
    phrase(language, "units.db", &[("value", shown.into())])
}

pub fn relative_time(language: Language, zone: &Zone, ms: u64, now_ms: u64) -> String {
    let elapsed_ms = now_ms.saturating_sub(ms);
    let minutes = (elapsed_ms + 30_000) / 60_000;
    let hours = (minutes + 30) / 60;
    if minutes < 1 {
        text(language, "time.now")
    } else if minutes < 60 {
        phrase(language, "time.minutesAgo", &[("count", minutes.into())])
    } else if hours < 24 {
        phrase(language, "time.hoursAgo", &[("count", hours.into())])
    } else {
        day_and_month(language, zone, ms)
    }
}

pub fn day_and_month(language: Language, zone: &Zone, ms: u64) -> String {
    let local = zone.local(ms);
    let month = usize::from(local.month.clamp(1, 12)) - 1;
    match language {
        Language::Fr => format!("{} {}", local.day, MONTHS_FR[month]),
        Language::En => format!("{} {}", MONTHS_EN[month], local.day),
        Language::Es => format!("{} {}", local.day, MONTHS_ES[month]),
        Language::ZhCn => format!("{}月{}日", local.month, local.day),
    }
}

pub fn time_of_day(language: Language, zone: &Zone, ms: u64) -> String {
    let local = zone.local(ms);
    match language {
        Language::Fr | Language::Es | Language::ZhCn => {
            format!("{:02}:{:02}", local.hour, local.minute)
        }
        Language::En => {
            let half = if local.hour < 12 { "AM" } else { "PM" };
            let hour = (local.hour + 11) % 12 + 1;
            format!("{hour:02}:{:02} {half}", local.minute)
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    const LANGUAGES: [(Language, &str); 3] = [
        (Language::Fr, "fr"),
        (Language::En, "en"),
        (Language::Es, "es"),
    ];

    fn expected() -> Value {
        serde_json::from_str(include_str!("../../fixtures/formats.json")).expect("formats")
    }

    fn check(cases: &Value, shown: impl Fn(&[Value]) -> String) {
        let cases = cases.as_array().expect("cases");
        assert!(!cases.is_empty());
        for case in cases {
            let case = case.as_array().expect("case");
            let (text, input) = case.split_last().expect("expected text");
            assert_eq!(Value::from(shown(input)), *text, "{input:?}");
        }
    }

    #[test]
    fn a_typed_number_is_rounded_and_kept_in_its_range() {
        assert_eq!(typed_number(" 12,6 ", &(-1000..=1000)), Some(13));
        assert_eq!(typed_number("-5000", &(-1000..=1000)), Some(-1000));
        assert_eq!(typed_number("99", &(-20..=20)), Some(20));
        for unreadable in ["", "abc", "NaN", "inf"] {
            assert_eq!(typed_number(unreadable, &(-20..=20)), None);
        }
    }

    #[test]
    fn a_track_is_numbered_from_one_on_two_digits() {
        assert_eq!([0, 8, 9].map(track_number), ["01", "09", "10"]);
    }

    fn float(value: &Value) -> f64 {
        value.as_f64().expect("number")
    }

    fn integer(value: &Value) -> u64 {
        value.as_u64().expect("integer")
    }

    #[test]
    fn durations_are_shown_in_hours_minutes_and_seconds() {
        let expected = expected();
        check(&expected["clocks"], |input| clock(float(&input[0])));
        check(&expected["precise"], |input| {
            precise_time(float(&input[0]), float(&input[1]))
        });
    }

    #[test]
    fn numbers_and_sizes_follow_the_language() {
        let expected = expected();
        for (language, name) in LANGUAGES {
            let expected = &expected[name];
            check(&expected["numbers"], |input| {
                number(language, float(&input[0]), integer(&input[1]) as usize)
            });
            check(&expected["bytes"], |input| {
                bytes(language, integer(&input[0]), integer(&input[1]) as usize)
            });
        }
    }

    #[test]
    fn plurals_follow_the_language() {
        let expected = expected();
        for (language, name) in LANGUAGES {
            check(&expected[name]["plurals"], |input| {
                phrase(language, "time.minutesAgo", &[("count", input[0].clone())])
            });
        }
    }

    #[test]
    fn levels_are_shown_in_decibels_down_to_silence() {
        let expected = expected();
        for case in expected["decibels"].as_array().expect("decibels") {
            let shown = decibels(float(&case[0]));
            match case[1].as_f64() {
                Some(value) => assert!((shown - value).abs() < 1e-9, "{case}"),
                None => assert_eq!(shown, f64::NEG_INFINITY),
            }
        }
        for (language, name) in LANGUAGES {
            check(&expected[name]["decibel_labels"], |input| {
                decibel_label(language, decibels(float(&input[0])))
            });
        }
    }

    #[test]
    fn a_percentage_is_written_as_the_language_does() {
        assert_eq!(percent(Language::Fr, 42.0, 0), "42 %");
        assert_eq!(percent(Language::En, 42.0, 0), "42%");
        assert_eq!(percent(Language::Fr, 12.34, 1), "12,3 %");
        assert_eq!(percent(Language::Es, 12.34, 1), "12,3 %");
        assert_eq!(percent(Language::ZhCn, 12.34, 1), "12.3%");
    }

    #[test]
    fn simplified_chinese_uses_numeric_dates_and_a_24_hour_clock() {
        let language = Language::ZhCn;
        let zone = Zone::named("Romance Standard Time");
        let now = 1_797_685_509_000;
        assert_eq!(number(language, 1234.5, 1), "1,234.5");
        assert_eq!(time_of_day(language, &zone, now), "14:05");
        assert_eq!(day_and_month(language, &zone, now), "12月19日");
        assert_eq!(
            relative_time(language, &zone, now - 60_000, now),
            "1 分钟前"
        );
    }

    #[test]
    fn times_follow_the_language_and_the_zone() {
        let expected = expected();
        let paris = Zone::named("Romance Standard Time");
        let now = integer(&expected["now"]);
        for (language, name) in LANGUAGES {
            let expected = &expected[name];
            check(&expected["times"], |input| {
                time_of_day(language, &paris, integer(&input[0]))
            });
            check(&expected["relative"], |input| {
                relative_time(language, &paris, integer(&input[0]), now)
            });
        }
    }

    #[test]
    fn a_time_is_read_with_or_without_its_hours_and_minutes() {
        for (typed, seconds) in [
            ("1:02:03.45", 3723.45),
            (" 2:03,4 ", 123.4),
            ("3", 3.0),
            ("00:12.34", 12.34),
            ("75", 75.0),
        ] {
            assert_eq!(typed_time(typed), Some(seconds), "{typed}");
        }
        for typed in [
            "", ":", "1:", "1:2:3:4", "-3", "1.", ".5", "1e3", "inf", "1.2.3", "ici",
        ] {
            assert_eq!(typed_time(typed), None, "{typed}");
        }
    }
}

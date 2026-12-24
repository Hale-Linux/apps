//! What the small programs of Hale share: the window, the way they speak to the services, and
//! functions that treat the files of a person with care.

pub mod bus;
pub mod files;
pub mod follow;
pub mod frame;
pub mod haled;
pub mod looks;
pub mod portal;
#[cfg(feature = "testing")]
pub mod presses;
pub mod run;
pub mod stop;
#[cfg(feature = "testing")]
pub mod testing;
pub mod time;

use hale_ui::{Words, t};

/// A number with its thousands apart: `12.480` in Turkish, `12,480` in English.
pub fn number(n: usize) -> Words {
    let digits = n.to_string();
    let apart = |sign: char| {
        let mut all = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                all.push(sign);
            }
            all.push(c);
        }
        all
    };
    t(apart('.'), apart(','))
}

/// `one file` or `n files`, with the word of each language: `count(3, "dosya", "file", "files")`.
pub fn count(n: usize, tr: &str, one: &str, many: &str) -> Words {
    let words = number(n);
    t(format!("{} {tr}", words.tr), format!("{} {}", words.en, if n == 1 { one } else { many }))
}

/// Puts words of either language into a sentence, each `{}` in its turn.
pub fn with(tr: &str, en: &str, words: &[&Words]) -> Words {
    let fill = |pattern: &str, lang| {
        let mut all = String::new();
        let mut parts = pattern.split("{}");
        all.push_str(parts.next().unwrap_or_default());
        for (i, part) in parts.enumerate() {
            all.push_str(words.get(i).map_or("", |w| w.get(lang)));
            all.push_str(part);
        }
        all
    };
    t(fill(tr, hale_ui::Lang::Tr), fill(en, hale_ui::Lang::En))
}

/// A name from outside as it may be shown: no line breaks, nothing that turns the direction of the
/// text around, and not endless.
pub fn shown(name: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let clean: String = name.chars().map(|c| if odd(c) { '\u{fffd}' } else { c }).take(301).collect();
    if clean.chars().count() > 300 { clean.chars().take(300).chain(['…']).collect() } else { clean }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hale_ui::same;

    #[test]
    fn numbers_follow_each_language() {
        assert_eq!(number(12_480), t("12.480", "12,480"));
        assert_eq!(count(1, "dosya", "file", "files"), t("1 dosya", "1 file"));
        assert_eq!(count(1204, "dosya", "file", "files"), t("1.204 dosya", "1,204 files"));
        assert_eq!(with("{} içinde {}", "{} in {}", &[&same("a"), &t("b", "c")]), t("a içinde b", "a in c"));
        assert_eq!(with("{} {}", "x", &[&same("a")]), t("a ", "x"));
    }

    #[test]
    fn a_name_cannot_lie_about_itself() {
        assert_eq!(shown("photo\u{202e}gpj.exe\n"), "photo\u{fffd}gpj.exe\u{fffd}");
        assert_eq!(shown(&"a".repeat(1000)).chars().count(), 301);
        assert_eq!(shown("Tatil fotoğrafı 日本.jpg"), "Tatil fotoğrafı 日本.jpg");
    }
}

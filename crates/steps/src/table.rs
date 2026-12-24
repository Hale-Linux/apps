//! What people used on Windows or a Mac, and what does it here. The table is `data/used.json`.

use hale_ui::Words;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// An app that can be installed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Offer {
    /// Its name.
    pub name: String,
    /// What it is, when the name does not say it.
    #[serde(default)]
    pub line: Words,
}

/// A program that Hale brings along.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Own {
    /// Its name.
    pub name: Words,
    /// What starts it.
    pub program: String,
}

/// How it stands with something people used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The same program is here.
    Same,
    /// Another one does the job.
    Other,
    /// It works in the browser.
    Web,
    /// Hale brings something along that does it.
    Here,
    /// It does not run, and nothing takes its place.
    None,
}

/// Something people used.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Used {
    /// Names it.
    pub id: String,
    /// What it is called.
    pub name: Words,
    /// See [`Kind`].
    pub kind: Kind,
    /// The honest answer.
    pub line: Words,
    /// Other words somebody could look for.
    #[serde(default)]
    pub also: String,
    /// The apps, the best first.
    #[serde(default)]
    pub apps: Vec<String>,
    /// What is here already.
    pub run: Option<Own>,
    /// Where it is in the browser.
    pub web: Option<String>,
}

/// The whole table.
#[derive(Clone, Debug, Deserialize)]
pub struct Table {
    /// The apps by their id.
    pub apps: BTreeMap<String, Offer>,
    /// What people used.
    pub used: Vec<Used>,
}

/// Letters as somebody in a hurry types them: small, without marks.
fn plain(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| match c {
            'ı' => Some('i'),
            'ş' => Some('s'),
            'ğ' => Some('g'),
            'ç' => Some('c'),
            'ö' => Some('o'),
            'ü' => Some('u'),
            'â' => Some('a'),
            'î' => Some('i'),
            'û' => Some('u'),
            // What is left of İ when it becomes small.
            '\u{307}' => None,
            c => Some(c),
        })
        .collect()
}

impl Table {
    /// The one that is built in.
    pub fn read() -> Self {
        serde_json::from_str(include_str!("../data/used.json")).expect("a test reads it")
    }

    /// The lines that fit what is typed; those whose name begins with it come first.
    pub fn find(&self, typed: &str) -> Vec<usize> {
        let typed = plain(typed);
        let words: Vec<&str> = typed.split_whitespace().collect();
        let mut found: Vec<(u8, usize)> = Vec::new();
        for (i, u) in self.used.iter().enumerate() {
            let name = plain(&format!("{} {}", u.name.tr, u.name.en));
            let apps: Vec<&str> = u.apps.iter().filter_map(|a| self.apps.get(a)).map(|a| a.name.as_str()).collect();
            let own = u.run.as_ref().map(|r| format!("{} {}", r.name.tr, r.name.en)).unwrap_or_default();
            let all = plain(&format!("{name} {} {} {own}", u.also, apps.join(" ")));
            if words.iter().all(|w| all.contains(w)) {
                let first = words.first().copied().unwrap_or_default();
                let rank = match () {
                    () if name.starts_with(first) => 0,
                    () if name.split_whitespace().any(|n| n.starts_with(first)) => 1,
                    () => 2,
                };
                found.push((rank, i));
            }
        }
        found.sort_unstable();
        found.into_iter().map(|(_, i)| i).collect()
    }
}

/// Where apps are installed.
#[derive(Clone, Debug)]
pub struct Shelves(pub Vec<PathBuf>);

impl Shelves {
    /// The one for everybody and the one of this person.
    pub fn here() -> Self {
        let own = std::env::home_dir().map(|h| h.join(".local/share/flatpak/app"));
        Self([Some(Path::new("/var/lib/flatpak/app").into()), own].into_iter().flatten().collect())
    }

    /// Whether this app is installed.
    pub fn has(&self, id: &str) -> bool {
        self.0.iter().any(|s| s.join(id).join("current/active").exists())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_table_keeps_its_promises() {
        let t = Table::read();
        let ids: HashSet<_> = t.used.iter().map(|u| &u.id).collect();
        assert_eq!(ids.len(), t.used.len());
        for u in &t.used {
            assert!(!u.name.tr.is_empty() && !u.name.en.is_empty() && !u.line.tr.is_empty() && !u.line.en.is_empty());
            assert!(!format!("{:?}", u).contains('—'), "{}", u.id);
            assert!(u.apps.iter().all(|a| t.apps.contains_key(a)), "{}", u.id);
            let (apps, web) = (!u.apps.is_empty(), u.web.is_some());
            let fits = match u.kind {
                Kind::Same | Kind::Other => apps,
                Kind::Web => web && !apps,
                Kind::Here => true,
                Kind::None => !apps && !web,
            };
            assert!(fits, "{}", u.id);
            assert!(u.web.as_deref().is_none_or(hale_apps_common::portal::is_web), "{}", u.id);
        }
        let used: HashSet<_> = t.used.iter().flat_map(|u| &u.apps).collect();
        assert_eq!(used.len(), t.apps.len(), "no app without a use");
        for a in t.apps.keys() {
            assert!(
                a.split('.').count() >= 3 && a.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)),
                "{a}"
            );
        }
    }

    #[test]
    fn people_find_it_the_way_they_type() {
        let t = Table::read();
        let first = |typed: &str| t.find(typed).first().map(|i| t.used[*i].id.clone()).unwrap_or_default();
        for (typed, id) in [
            ("phot", "photoshop"),
            ("WORD", "word"),
            ("gorev", "taskmanager"),
            ("GÖREV YÖNETİCİSİ", "taskmanager"),
            ("ses kaydı", ""),
            ("hesap mak", "calculator"),
            ("telefon", "airdrop"),
            ("idrive", ""),
            ("whats", "whatsapp"),
            (".exe", "exe"),
        ] {
            assert_eq!(first(typed), id, "{typed}");
        }
        assert_eq!(t.find("").len(), t.used.len());
        assert_eq!(t.find("gimp").len(), 1);
    }
}

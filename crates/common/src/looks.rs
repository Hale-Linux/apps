//! Night or day, and whether anything may move, read from KDE's settings.

use hale_ui::{Cx, Mood};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

const SCHEME: (&str, &str) = ("General", "ColorScheme");
const WINDOW: (&str, &str) = ("Colors:Window", "BackgroundNormal");
const SPEED: (&str, &str) = ("KDE", "AnimationDurationFactor");

/// What the person chose for the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Looks {
    /// Night or day.
    pub mood: Mood,
    /// Nothing shall move.
    pub still: bool,
}

/// The files the settings of this person can stand in, the strongest first.
pub fn here() -> Vec<PathBuf> {
    files(&std::env::home_dir().unwrap_or_default(), |name| std::env::var_os(name))
}

fn files(home: &Path, env: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let own = env("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    let own = own.unwrap_or_else(|| home.join(".config"));
    let system = env("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/hale/xdg:/usr/share/hale/xdg:/etc/xdg".into());
    // The second is where Plasma keeps what a look brings along.
    let mut all = vec![own.join("kdeglobals"), own.join("kdedefaults/kdeglobals")];
    all.extend(std::env::split_paths(&system).filter(|p| p.is_absolute()).map(|p| p.join("kdeglobals")));
    all
}

impl Looks {
    /// Gives them to an open window.
    pub fn apply<M>(self, cx: &mut Cx<M>) {
        cx.set_mood(self.mood);
        cx.set_still(self.still);
    }

    /// What these files say, the strongest first.
    pub fn of(files: &[PathBuf]) -> Self {
        let texts: Vec<String> = files.iter().filter_map(|f| fs::read_to_string(f).ok()).collect();
        Self::read(&texts)
    }

    /// Reads settings, the strongest first.
    fn read(texts: &[String]) -> Self {
        let mut found = HashMap::new();
        for text in texts {
            for (key, value) in settings(text) {
                found.entry(key).or_insert(value);
            }
        }
        let mood = match found.get(&SCHEME).copied() {
            Some("HaleGunduz") => Mood::Day,
            Some("HaleGece") => Mood::Night,
            // Other colours than ours: dark or light, with the limit KDE itself uses.
            _ if found.get(&WINDOW).is_some_and(|c| is_bright(c)) => Mood::Day,
            _ => Mood::Night,
        };
        let still = found.get(&SPEED).and_then(|v| v.parse::<f32>().ok()) == Some(0.0);
        Looks { mood, still }
    }
}

/// The settings of a file this program needs.
fn settings(text: &str) -> Vec<((&'static str, &'static str), &str)> {
    let mut group = "";
    let mut all = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[') {
            group = name.trim_end_matches("[$i]").trim_end_matches(']');
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        // Options such as `[$i]` may follow the key.
        let key = key.split('[').next().unwrap_or_default().trim();
        let known = [SCHEME, WINDOW, SPEED].into_iter().find(|k| *k == (group, key));
        all.extend(known.map(|k| (k, value.trim())));
    }
    all
}

fn is_bright(colour: &str) -> bool {
    let parts: Vec<u32> = colour.split(',').filter_map(|p| p.trim().parse().ok()).collect();
    matches!(parts[..], [r, g, b, ..] if (r * 11 + g * 16 + b * 5) / 32 >= 192)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(texts: &[&str]) -> (Mood, bool) {
        let l = Looks::read(&texts.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>());
        (l.mood, l.still)
    }

    #[test]
    fn the_strongest_file_counts() {
        let day = "[General]\nColorScheme=HaleGunduz\n[KDE]\nAnimationDurationFactor=0\n";
        let night = "[General]\nColorScheme[$i]=HaleGece\n";
        assert_eq!(read(&[]), (Mood::Night, false));
        assert_eq!(read(&[day]), (Mood::Day, true));
        assert_eq!(read(&["[Icons]\nTheme=hale\n", night, day]), (Mood::Night, true));
        assert_eq!(
            read(&["[Other]\nColorScheme=HaleGunduz\n[KDE]\nAnimationDurationFactor=0.5"]),
            (Mood::Night, false)
        );
    }

    #[test]
    fn other_colours_are_dark_or_light() {
        let with = |c: &str| format!("[Colors:Window]\nBackgroundNormal={c}\n[General][$i]\nColorScheme=Breeze\n");
        assert_eq!(read(&[&with("239,240,241")]).0, Mood::Day);
        assert_eq!(read(&[&with("42,46,50")]).0, Mood::Night);
        assert_eq!(read(&[&with("white")]).0, Mood::Night);
    }

    #[test]
    fn settings_are_looked_for_where_kde_does() {
        let none = files(Path::new("/home/x"), |_| None);
        assert_eq!(none[0], Path::new("/home/x/.config/kdeglobals"));
        assert_eq!(none[1], Path::new("/home/x/.config/kdedefaults/kdeglobals"));
        assert_eq!(none.last().unwrap(), Path::new("/etc/xdg/kdeglobals"));
        let own = files(Path::new("/home/x"), |name| {
            Some(if name == "XDG_CONFIG_HOME" { "/c".into() } else { "/a:b:/d".into() })
        });
        let own: Vec<_> = own.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(own, ["/c/kdeglobals", "/c/kdedefaults/kdeglobals", "/a/kdeglobals", "/d/kdeglobals"]);
    }
}

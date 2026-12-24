//! A shell script cannot ask the toolkit for the colours of the brand, so data/icons/make.sh has them typed in. Here
//! they are held against the tokens.

use hale_ui::{Color, Mood};
use std::{fs, path::Path, process::Command};

#[test]
fn icons_have_the_colours_of_the_brand() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/icons/make.sh");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("icons");
    assert!(Command::new(script).arg(&out).status().unwrap().success());
    let hex = |c: Color| format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b);
    let (day, night) = (Mood::Day.palette(), Mood::Night.palette());
    // Nobody knows the ground in the last one; for that the brand has its bronze.
    for (folder, mut colours) in [
        ("Hale/22/apps", vec![hex(day.accent), hex(day.text)]),
        ("Hale-dark/22/apps", vec![hex(night.accent), hex(night.text)]),
        ("hicolor/22x22/apps", vec![hex(day.bronze)]),
        ("hicolor/scalable/apps", vec![hex(day.bronze)]),
    ] {
        colours.sort();
        for icon in fs::read_dir(out.join(folder)).unwrap() {
            let icon = icon.unwrap().path();
            let text = fs::read_to_string(&icon).unwrap();
            let mut found: Vec<_> = text.match_indices('#').map(|(i, _)| text[i..i + 7].to_string()).collect();
            found.sort();
            found.dedup();
            assert_eq!(found, colours, "{}", icon.display());
        }
    }
}

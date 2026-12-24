//! The colours of the parts of the disk. They have a meaning, so they do not follow the accent of a design:
//! steps of a grey accent could not be told from the grey of the system.

use hale_ui::{Color, tokens::Palette};

/// One colour for each part of the disk that has a name.
#[derive(Clone, Copy, Debug)]
pub struct Parts {
    pub films: Color,
    pub photos: Color,
    pub music: Color,
    pub other: Color,
    pub apps: Color,
    pub trash: Color,
    pub system: Color,
}

const fn hex(c: u32) -> Color {
    Color::rgba((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
}

/// The ones that can be seen on the sheet of this palette. The system is the quiet one, near the sheet.
pub fn colours(p: &Palette) -> Parts {
    let system = p.text.mix(p.panel, 0.62);
    let white = Color::rgba(255, 255, 255, 255);
    if p.panel.contrast(white) > 4.5 {
        Parts {
            films: hex(0xC6_A06A),
            photos: hex(0x66_A098),
            music: hex(0xCC_B3DF),
            other: hex(0x69_90BF),
            apps: hex(0xBC_BEA1),
            trash: hex(0xD0_8A82),
            system,
        }
    } else {
        Parts {
            films: hex(0x92_703E),
            photos: hex(0x52_7574),
            music: hex(0x55_4767),
            other: hex(0x65_8ABB),
            apps: hex(0x48_4A08),
            trash: hex(0x98_453C),
            system,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hale_ui::Mood;

    /// Where a colour lies for the eye (Oklab).
    fn seen(c: Color) -> [f32; 3] {
        let f = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let (r, g, b) = (f(c.r), f(c.g), f(c.b));
        let l = (0.41222 * r + 0.53633 * g + 0.05145 * b).cbrt();
        let m = (0.21190 * r + 0.68070 * g + 0.10740 * b).cbrt();
        let s = (0.08830 * r + 0.28172 * g + 0.62998 * b).cbrt();
        [
            0.21045 * l + 0.79362 * m - 0.00407 * s,
            1.97800 * l - 2.42859 * m + 0.45059 * s,
            0.02590 * l + 0.78277 * m - 0.80868 * s,
        ]
    }

    fn apart(a: Color, b: Color) -> f32 {
        seen(a).iter().zip(seen(b)).map(|(x, y)| (x - y).powi(2)).sum::<f32>().sqrt()
    }

    #[test]
    fn parts_stay_apart_in_every_design() {
        let design = |panel: u32, text: u32| Palette { panel: hex(panel), text: hex(text), ..*Mood::Day.palette() };
        let all = [
            ("Hale by night", *Mood::Night.palette()),
            ("Hale by day", *Mood::Day.palette()),
            ("paper", design(0xFF_FFFF, 0x1C_1C1C)),
            ("paper by night", design(0x16_1616, 0xED_EDED)),
            ("sunset", design(0x33_1747, 0xFF_E8EE)),
            ("phosphor", design(0x05_0B07, 0xA8_F0B8)),
            ("pole", design(0x2A_303C, 0xE5_E9F0)),
            ("record by day", design(0xF7_ECD3, 0x3C_312A)),
        ];
        for (name, p) in all {
            let c = colours(&p);
            let parts = [c.films, c.photos, c.music, c.other, c.apps, c.trash, c.system];
            for (i, a) in parts.iter().enumerate() {
                assert!(a.contrast(p.panel) >= 1.6, "{name}: part {i} fades into the sheet");
                for (j, b) in parts.iter().enumerate().skip(i + 1) {
                    let far = apart(*a, *b);
                    assert!(far >= 0.065, "{name}: parts {i} and {j} look alike ({far:.3})");
                }
            }
        }
    }
}

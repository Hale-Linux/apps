//! The code that the phone reads.

use hale_ui::Picture;
use qrcodegen::{QrCode, QrCodeEcc};

/// The quiet edge that cameras need around the code, in squares.
const EDGE: u32 = 4;

fn colour(dark: bool) -> u32 {
    if dark { 0xFF00_0000 } else { 0xFFFF_FFFF }
}

/// Draws an address as a code of about `size` pixels. Always black on white, whatever the design
/// of the desktop: many phones cannot read weak colours or the other way round.
pub fn draw(address: &str, size: u32) -> Option<Picture> {
    let code = QrCode::encode_text(address, QrCodeEcc::Medium).ok()?;
    let n = code.size() as u32 + 2 * EDGE;
    let square = (size / n).max(1);
    let side = n * square;
    let dark = move |x: u32, y: u32| {
        let (x, y) = ((x / square) as i32 - EDGE as i32, (y / square) as i32 - EDGE as i32);
        code.get_module(x, y)
    };
    Some(Picture::painted(side, side, move |x, y, row| {
        for (p, x) in row.iter_mut().zip(x..) {
            *p = colour(dark(x, y));
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_address_fits_and_keeps_its_edge() {
        let address = format!("http://192.168.100.100:4253/#{}", "a".repeat(43));
        let p = draw(&address, 300).unwrap();
        assert!(p.width() > 200 && p.width() <= 300 && p.width() == p.height());
    }
}

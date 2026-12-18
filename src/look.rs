//! A colour as `#rrggbb`, as `tui.toml`'s accent says it.

pub fn rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

#[cfg(test)]
#[test]
fn colours_read_as_rgb() {
    assert_eq!(rgb("#ff8000"), Some((255, 128, 0)));
    assert_eq!(rgb("ff8000"), None);
}

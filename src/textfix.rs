use encoding_rs::{Encoding, WINDOWS_1251, WINDOWS_1252};

fn bytes(s: &str, encoding: &'static Encoding) -> Option<Vec<u8>> {
    let (b, _, errors) = encoding.encode(s);
    (!errors).then(|| b.into_owned())
}

fn repair_run(s: &str) -> String {
    // ID3v1 and old ID3v2 writers often store CP1251 in a Latin-1 field.
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    let western = s.chars().filter(|&c| ('À'..='ÿ').contains(&c)).count();
    for enc in [WINDOWS_1252, WINDOWS_1251] {
        let b = bytes(s, enc).or_else(|| {
            if enc == WINDOWS_1252 {
                s.chars().map(|c| u8::try_from(c as u32).ok()).collect()
            } else {
                None
            }
        });
        let Some(b) = b else { continue };
        if let Ok(utf) = std::str::from_utf8(&b) {
            if utf != s
                && (s.contains(['Ã', 'Â', 'Ð', 'Ñ', 'â'])
                    || s.chars().filter(|&c| c == 'Р' || c == 'С').count() >= 2)
            {
                return utf.to_owned();
            }
        }
        if enc == WINDOWS_1252 && western >= 2 && western * 2 >= letters && !s.contains('�') {
            let (decoded, _, bad) = WINDOWS_1251.decode(&b);
            if !bad
                && decoded
                    .to_lowercase()
                    .chars()
                    .any(|c| "аеёиоуыэюя".contains(c))
            {
                return decoded.into_owned();
            }
        }
    }
    s.to_owned()
}
pub fn repair(s: &str) -> String {
    let full = repair_run(s);
    if full != s {
        return full;
    }
    s.split_inclusive(char::is_whitespace)
        .map(repair_run)
        .collect()
}
#[test]
fn legacy_tags() {
    assert_eq!(repair("ß äî ñèõ ïîð ëþáëþ"), "Я до сих пор люблю");
    assert_eq!(repair("Beyoncé"), "Beyoncé");
    assert_eq!(repair("Sigur Rós"), "Sigur Rós");
    assert_eq!(repair("РџСЂРёРІРµС‚"), "Привет");
    assert_eq!(repair("FranÃ§ais"), "Français");
}

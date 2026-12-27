//! Characters that nobody sees.

/// Characters that show nothing: zero-width ones, direction marks, fillers
/// and the tag characters text can be smuggled in.
pub fn shows_nothing(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
        || (c.is_control() && c != '\n' && c != '\t')
}

/// Text without the characters that show nothing. A joiner stays between two
/// characters of a script or an emoji that needs it.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut before = ' ';
    while let Some(c) = chars.next() {
        if shows_nothing(c) {
            let shown = !before.is_ascii() && !shows_nothing(before);
            let stays = match c {
                // Asks for the picture of a character that has one.
                '\u{fe0f}' => shown,
                '\u{200c}' | '\u{200d}' => {
                    (shown || before == '\u{fe0f}')
                        && chars.peek().is_some_and(|n| {
                            !n.is_ascii() && !shows_nothing(*n) && !n.is_whitespace()
                        })
                }
                _ => false,
            };
            if stays {
                out.push(c);
                before = c;
            } else if matches!(c, '\u{2028}' | '\u{2029}') {
                out.push('\n');
            }
            continue;
        }
        out.push(c);
        before = c;
    }
    out
}

//! Secrets the server gives out (sessions, codes, tokens): random, and kept
//! only as their SHA-256, so that a copy of the database opens nothing.

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::{digest, hmac, rand};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// The SHA-256 of a secret.
pub type Digest = [u8; 32];

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // Fails only when the system has no random numbers: nothing is safe then.
    rand::fill(&mut bytes).expect("the system gives random numbers");
    bytes
}

/// 256 random bits after `prefix`, which says what it is to whoever finds it.
pub fn token(prefix: &str) -> String {
    let mut token = String::with_capacity(prefix.len() + 43);
    token.push_str(prefix);
    URL_SAFE_NO_PAD.encode_string(random::<32>(), &mut token);
    token
}

/// Whether `secret` can be a [`token`] with this prefix. What cannot is not
/// worth a question to the database.
pub fn is_token(prefix: &str, secret: &str) -> bool {
    secret.strip_prefix(prefix).is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// Marks the tokens that requests come with, so that made-up ones are known
/// without asking the database: anybody can make up as many as they like, and
/// every question costs. The mark opens nothing by itself.
pub struct Mark(hmac::Key);

impl Mark {
    pub fn new(key: &str) -> Mark {
        Mark(hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes()))
    }

    /// A [`token`] with its mark behind it.
    pub fn token(&self, prefix: &str) -> String {
        let mut token = token(prefix);
        let mark = self.of(&token);
        token.push_str(&mark);
        token
    }

    fn of(&self, token: &str) -> String {
        URL_SAFE_NO_PAD.encode(&hmac::sign(&self.0, token.as_bytes()).as_ref()[..6])
    }

    /// Whether `secret` is one of [`Mark::token`], still good or not.
    pub fn is_token(&self, prefix: &str, secret: &str) -> bool {
        secret
            .split_at_checked(prefix.len() + 43)
            .is_some_and(|(token, mark)| {
                is_token(prefix, token) && same(mark.as_bytes(), self.of(token).as_bytes())
            })
    }
}

pub fn digest(secret: &[u8]) -> Digest {
    let mut out = [0; 32];
    out.copy_from_slice(digest::digest(&digest::SHA256, secret).as_ref());
    out
}

/// As the database keeps it: text, because Aurora DSQL has no index on bytes.
pub fn written(digest: &Digest) -> String {
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn hash(secret: &str) -> String {
    written(&digest(secret.as_bytes()))
}

/// Compares without telling by the time it takes where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    verify_slices_are_equal(a, b).is_ok()
}

/// Without the letters that are easily taken for a digit (Crockford's).
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A code to write down: 25 letters, 125 random bits.
pub fn recovery_code() -> String {
    letters::<25>(5)
}

/// A recovery code as it was given out, however it was typed; `None` when it
/// cannot be one.
pub fn read_recovery_code(typed: &str) -> Option<String> {
    read_letters(typed, 25)
}

/// The code of an invitation: 12 letters, 60 random bits. It lets one person
/// in, within days, and where it is tried is counted.
pub fn invitation() -> String {
    letters::<12>(4).to_ascii_lowercase()
}

/// The code of an invitation, as [`read_recovery_code`] reads the other one.
pub fn read_invitation(typed: &str) -> Option<String> {
    read_letters(typed, 12)
}

/// `N` letters, with a dash after every so many.
fn letters<const N: usize>(group: usize) -> String {
    let mut code = String::with_capacity(N + N / group);
    for (i, byte) in random::<N>().iter().enumerate() {
        if i > 0 && i % group == 0 {
            code.push('-');
        }
        // 256 is a multiple of 32: every letter is as likely.
        code.push(LETTERS[usize::from(byte % 32)] as char);
    }
    code
}

fn read_letters(typed: &str, many: usize) -> Option<String> {
    let mut letters = String::with_capacity(many);
    for c in typed.chars() {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c if c.is_whitespace() || matches!(c, '-' | '–' | '—' | '_' | '.') => continue,
            c if c.is_ascii() && LETTERS.contains(&(c as u8)) => c,
            _ => return None,
        };
        if letters.len() == many {
            return None;
        }
        letters.push(c);
    }
    (letters.len() == many).then_some(letters)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recovery_code_is_read_however_it_was_typed() {
        let code = recovery_code();
        assert_eq!(code.len(), 29);
        let read = read_recovery_code(&code).unwrap();
        assert_eq!(read, code.replace('-', ""));
        let messy = format!("  {} ", code.to_lowercase().replace('-', " – "));
        assert_eq!(read_recovery_code(&messy).as_ref(), Some(&read));
        assert_eq!(
            read_recovery_code("oiloo-00000-00000-00000-00000").as_deref(),
            Some("0110000000000000000000000")
        );
        for wrong in ["", "ABC", &format!("{code}0"), &code.replace('-', "u")] {
            assert_eq!(read_recovery_code(wrong), None, "{wrong}");
        }
        assert_ne!(recovery_code(), code);
    }

    #[test]
    fn an_invitation_is_read_the_same_way() {
        let code = invitation();
        assert_eq!(code.len(), 14);
        assert_eq!(code, code.to_ascii_lowercase());
        let read = read_invitation(&code).unwrap();
        assert_eq!(read, code.to_ascii_uppercase().replace('-', ""));
        assert_eq!(read_invitation(&format!(" {read}\n")).as_ref(), Some(&read));
        assert_eq!(
            read_invitation("oil0-0000-0000").as_deref(),
            Some("011000000000")
        );
        for wrong in ["", "dev", &format!("{code}0"), &recovery_code()] {
            assert_eq!(read_invitation(wrong), None, "{wrong}");
        }
        assert_ne!(invitation(), code);
    }

    #[test]
    fn a_made_up_token_has_no_mark() {
        let (ours, other) = (Mark::new("ours"), Mark::new("other"));
        let good = ours.token("env_");
        assert!(ours.is_token("env_", &good));
        assert!(!ours.is_token("enva_", &good) && !ours.is_token("", &good));
        assert!(!other.is_token("env_", &good));
        let mut changed = good.clone().into_bytes();
        changed[10] = if changed[10] == b'A' { b'B' } else { b'A' };
        let changed = String::from_utf8(changed).unwrap();
        let bare = token("env_");
        let short = &good[..good.len() - 1];
        for bad in [changed.as_str(), short, bare.as_str(), "env_", "", "é"] {
            assert!(!ours.is_token("env_", bad), "{bad}");
        }
    }

    #[test]
    fn only_what_can_be_a_token_is_looked_up() {
        let token = token("env_");
        assert!(is_token("env_", &token));
        assert!(!is_token("enva_", &token));
        assert!(!is_token("env_", "env_short"));
        assert!(!is_token("", &format!("{}'", &token[4..46])));
        assert!(!is_token("env_", &format!("{token}A")));
    }
}

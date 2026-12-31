//! The lock screen's look: its clock and date, the words under them, and
//! how the always-on clock behaves. The AERA theme engine's four tabs are
//! these fields plus the lock wallpaper the wallpaper page already keeps.

use serde::{Deserialize, Serialize};
use scrypt::Params;

/// The lock screen's look. Every field has a range the page enforces, so a
/// file written by a later version is brought back to one this version can
/// draw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockSkin {
    /// The clock: classic text, an analogue dial, or the two lines.
    pub clock: usize,
    /// Top, centre or bottom of the lock.
    pub clock_placement: usize,
    /// How large the clock is, in percent of its ordinary size.
    pub clock_size: usize,
    /// Follow the accent, white, or the colour chosen by hand.
    pub clock_colour: usize,
    /// The colour chosen by hand.
    pub clock_rgb: [u8; 3],
    /// Full, short, numeric, stacked or hidden.
    pub date_style: usize,
    /// How large the date is, in percent of its ordinary size.
    pub date_size: usize,
    /// White, the clock's colour, or the accent.
    pub date_colour: usize,
    /// Below the clock, above it, or at the bottom.
    pub date_placement: usize,
    /// The words the lock screen keeps under the time.
    pub owner: String,
    /// Slider, swipe up, or hold.
    pub unlock: usize,
    /// None or fade when the lock is put away.
    pub animation: usize,
    /// Keep a dim clock on black while the screen is off.
    pub aod: bool,
    /// Allow the fingerprint sensor on the dim always-on clock.
    #[serde(default)]
    pub aod_fingerprint: bool,
    /// How bright that clock is, in percent of the panel's range.
    pub aod_brightness: usize,
}

impl Default for LockSkin {
    fn default() -> Self {
        LockSkin {
            clock: 0,
            clock_placement: 0,
            clock_size: 100,
            clock_colour: 1,
            clock_rgb: [0xff, 0xff, 0xff],
            date_style: 0,
            date_size: 100,
            date_colour: 0,
            date_placement: 0,
            owner: String::new(),
            unlock: 1,
            animation: 1,
            aod: false,
            aod_fingerprint: false,
            aod_brightness: 2,
        }
    }
}

impl LockSkin {
    /// The look with every value inside the range its page offers, and the
    /// owner's words clear of controls and no longer than a lock screen
    /// keeps.
    pub fn sanitized(mut self) -> LockSkin {
        self.clock = self.clock.min(2);
        self.clock_placement = self.clock_placement.min(2);
        self.clock_size = self.clock_size.clamp(60, 180);
        self.clock_colour = self.clock_colour.min(2);
        self.date_style = self.date_style.min(4);
        self.date_size = self.date_size.clamp(60, 200);
        self.date_colour = self.date_colour.min(2);
        self.date_placement = self.date_placement.min(2);
        self.owner = self
            .owner
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect();
        self.unlock = self.unlock.min(2);
        self.animation = self.animation.min(1);
        self.aod_brightness = self.aod_brightness.clamp(1, 100);
        self
    }
}

/// What the AERA screen lock uses: a PIN or a password.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LockKind {
    Pin,
    Password,
}

impl LockKind {
    pub fn name(self) -> &'static str {
        match self {
            LockKind::Pin => "PIN",
            LockKind::Password => "password",
        }
    }
}

/// The AERA screen-lock credential as it is kept: a salt and an scrypt
/// hash, never the PIN or password itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LockCredential {
    pub kind: LockKind,
    pub salt: String,
    pub hash: String,
    /// Use Android's enrolled fingerprints to open this AERA lock.
    #[serde(default)]
    pub fingerprint: bool,
}

impl LockCredential {
    /// Whether `secret` is a shape this kind takes: 4 to 16 digits for a
    /// PIN, 6 to 128 printable characters for a password.
    pub fn secret_ok(kind: LockKind, secret: &str) -> bool {
        match kind {
            LockKind::Pin => (4..=16).contains(&secret.chars().count()) && secret.chars().all(|c| c.is_ascii_digit()),
            LockKind::Password => {
                (6..=128).contains(&secret.chars().count()) && !secret.chars().any(|c| c.is_control() || c == '\u{7f}')
            }
        }
    }

    /// Make the credential for `secret`, as AERA does: a random 32-byte
    /// salt and 32 bytes of scrypt at N=32768, r=8, p=3.
    pub fn new(kind: LockKind, secret: &str) -> Option<LockCredential> {
        if !Self::secret_ok(kind, secret) {
            return None;
        }
        let mut salt = [0u8; 32];
        getrandom::getrandom(&mut salt).ok()?;
        let mut hash = [0u8; 32];
        let params = Params::new(15, 8, 3, 32).ok()?;
        scrypt::scrypt(secret.as_bytes(), &salt, &params, &mut hash).ok()?;
        Some(LockCredential { kind, salt: hex(&salt), hash: hex(&hash), fingerprint: false })
    }

    /// Whether the stored salt and hash are shaped as this version reads
    /// them.
    pub fn valid(&self) -> bool {
        unhex(&self.salt, 32).is_some() && unhex(&self.hash, 32).is_some()
    }

    /// Whether `secret` is this credential.
    pub fn verify(&self, secret: &str) -> bool {
        let Some(salt) = unhex(&self.salt, 32) else { return false };
        let Some(want) = unhex(&self.hash, 32) else { return false };
        if !Self::secret_ok(self.kind, secret) {
            return false;
        }
        let Some(params) = Params::new(15, 8, 3, 32).ok() else { return false };
        let mut got = [0u8; 32];
        if scrypt::scrypt(secret.as_bytes(), &salt, &params, &mut got).is_err() {
            return false;
        }
        let mut same = 0u8;
        for (a, b) in got.iter().zip(want.iter()) {
            same |= a ^ b;
        }
        same == 0
    }
}

/// What the fingerprint sensor has told the pages about itself, and why
/// authentication cannot proceed when a message is set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fingerprint {
    /// A session is open and the sensor is waiting for a finger.
    pub ready: bool,
    /// Where the sensor's icon lies, in panel pixels, from the HAL.
    pub x: i32,
    pub y: i32,
    pub radius: i32,
    /// The sensor lights the display itself where its touch is reported.
    pub illumination: bool,
    /// The last thing that kept authentication from starting.
    pub error: Option<FingerprintError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FingerprintError {
    Unavailable,
    NoEnrollment,
    Lockout,
    Unsupported,
    Rejected,
    Stopped,
}

/// What the credential page is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockAskKind {
    /// The lock screen's gate.
    Verify,
    SetPin,
    SetPassword,
    Remove,
    /// Verify the credential and turn AERA fingerprint unlock on or off.
    EnableFingerprint,
    DisableFingerprint,
}

/// The credential page's place in its wizard: what is being asked, what
/// has been typed, and what went wrong at the last step.
#[derive(Clone, Debug, PartialEq)]
pub struct LockAsk {
    pub kind: LockAskKind,
    /// 0 is the current secret or the first new one; later steps are the
    /// new secret and its confirmation.
    pub step: usize,
    /// Whether a credential stood when the wizard opened.
    pub existing: bool,
    /// The new secret kept between its first and second entry.
    pub pending: String,
    pub entry: String,
    pub error: Option<String>,
}

impl LockAsk {
    pub fn new(kind: LockAskKind, existing: bool) -> LockAsk {
        LockAsk { kind, step: 0, existing, pending: String::new(), entry: String::new(), error: None }
    }

    /// Whether this step asks for the credential that stands now.
    pub fn current(&self) -> bool {
        match self.kind {
            LockAskKind::Verify | LockAskKind::Remove | LockAskKind::EnableFingerprint | LockAskKind::DisableFingerprint => self.step == 0,
            LockAskKind::SetPin | LockAskKind::SetPassword => self.existing && self.step == 0,
        }
    }

    /// Whether this step asks to repeat the new secret.
    pub fn confirm(&self) -> bool {
        match self.kind {
            LockAskKind::SetPin | LockAskKind::SetPassword => self.step == if self.existing { 2 } else { 1 },
            _ => false,
        }
    }

    /// The kind the new secret will have, where this wizard sets one.
    pub fn new_kind(&self) -> Option<LockKind> {
        match self.kind {
            LockAskKind::SetPin => Some(LockKind::Pin),
            LockAskKind::SetPassword => Some(LockKind::Password),
            _ => None,
        }
    }

    /// Whether this question turns fingerprint unlock on when it succeeds.
    pub fn enables_fingerprint(&self) -> bool {
        self.kind == LockAskKind::EnableFingerprint
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

fn unhex(text: &str, size: usize) -> Option<Vec<u8>> {
    if text.len() != size * 2 {
        return None;
    }
    let mut out = Vec::with_capacity(size);
    let bytes = text.as_bytes();
    for i in 0..size {
        let a = digit(bytes[i * 2])?;
        let b = digit(bytes[i * 2 + 1])?;
        out.push((a << 4) | b);
    }
    Some(out)
}

fn digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_credential_saved_before_fingerprint_unlock_is_read_with_it_off() {
        let json = r#"{"kind":"pin","salt":"0000000000000000000000000000000000000000000000000000000000000000","hash":"0000000000000000000000000000000000000000000000000000000000000000"}"#;
        let credential: LockCredential = serde_json::from_str(json).unwrap();
        assert!(!credential.fingerprint);
    }

    #[test]
    fn a_saved_lock_skin_is_brought_into_the_ranges_the_page_offers() {
        let skin = LockSkin {
            clock: 9,
            clock_placement: 9,
            clock_size: 400,
            clock_colour: 9,
            date_style: 9,
            date_size: 1,
            date_colour: 9,
            date_placement: 9,
            animation: 9,
            aod_brightness: 900,
            owner: "a\u{7}b\u{1b}c".to_string(),
            ..LockSkin::default()
        }
        .sanitized();
        assert_eq!((skin.clock, skin.clock_placement, skin.clock_size), (2, 2, 180));
        assert_eq!((skin.clock_colour, skin.date_style, skin.date_size), (2, 4, 60));
        assert_eq!((skin.date_colour, skin.date_placement, skin.animation), (2, 2, 1));
        assert_eq!(skin.aod_brightness, 100);
        assert_eq!(skin.owner, "abc");
    }

    #[test]
    fn an_aera_credential_checks_its_secret_and_refuses_the_wrong_one() {
        let pin = LockCredential::new(LockKind::Pin, "1234").expect("a PIN credential");
        assert!(pin.valid());
        assert!(pin.verify("1234"));
        assert!(!pin.verify("12345"));
        assert!(!pin.verify("abcd"));
        let password = LockCredential::new(LockKind::Password, "correct horse").expect("a password credential");
        assert!(password.verify("correct horse"));
        assert!(!password.verify("correct horse "));
        assert!(LockCredential::secret_ok(LockKind::Pin, "1234"));
        assert!(!LockCredential::secret_ok(LockKind::Pin, "123"));
        assert!(!LockCredential::secret_ok(LockKind::Password, "short"));
        assert!(!LockCredential::secret_ok(LockKind::Password, "bad\u{7f}password"));
        assert!(LockCredential::new(LockKind::Pin, "12a4").is_none());
    }

}

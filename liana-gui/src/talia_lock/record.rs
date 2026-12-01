//! Talia: the lock's record and its rules, pure and tested (decided
//! 2026-12-01).
//!
//! The record sits on the vault's own entry in `settings.json` (`lock`), so
//! removing the vault from this Mac removes its lock too. It holds the kind
//! of lock, the password's verifier (salt, hash, iterations), the count of
//! wrong tries and the wait they earned, the "Lock again after" choice and
//! whether the lock was offered once after the vault was set up.
//!
//! The verifier is PBKDF2-HMAC-SHA256 over a 16-byte random salt. The count
//! of iterations is kept in each record, so it can be raised later without
//! breaking a password already set. The waits after wrong tries are the
//! iPhone app's (`wallet/pin.ts` in keel-wallet): four free tries, then 30
//! seconds, 1, 5 and 15 minutes, then an hour each. Unlike the phone, the
//! Mac's own password never opens a password-locked vault: the way out of a
//! forgotten password is to add the vault again from its backup.
use std::{fmt, num::NonZeroU32, time::Duration};

use rand::RngCore;
use ring::pbkdf2;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

/// PBKDF2 rounds for a new password.
pub const ITERATIONS: u32 = 600_000;
/// A record asking for more than this is not believed: it would freeze the
/// check for minutes.
const MAX_ITERATIONS: u32 = 10_000_000;
const SALT_BYTES: usize = 16;
const HASH_BYTES: usize = 32;
/// The shortest password a vault takes.
pub const MIN_PASSWORD_CHARS: usize = 8;
/// Wrong tries before the lock starts making the person wait.
pub const FREE_TRIES: u32 = 4;

static ALGORITHM: pbkdf2::Algorithm = pbkdf2::PBKDF2_HMAC_SHA256;

/// How a vault is locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LockKind {
    #[default]
    Off,
    /// Touch ID, with the Mac's login password as the system's fallback.
    TouchId,
    /// A password set for this vault.
    Password,
    /// A kind a later version wrote. It stays locked, with no way in here:
    /// the lock screen offers the vault list only, and the record is
    /// written back as it was read.
    Unknown,
}

impl LockKind {
    /// Whether this kind asks anything at all.
    pub fn locks(self) -> bool {
        self != LockKind::Off
    }

    fn from_text(text: &str) -> Self {
        match text {
            "off" => LockKind::Off,
            "touch_id" => LockKind::TouchId,
            "password" => LockKind::Password,
            _ => LockKind::Unknown,
        }
    }

    fn text(self) -> &'static str {
        match self {
            LockKind::Off => "off",
            LockKind::TouchId => "touch_id",
            LockKind::Password => "password",
            LockKind::Unknown => "unknown",
        }
    }
}

/// "Lock again after": the iPhone app's choices (`wallet/appLock.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum LockAfter {
    AtOnce,
    #[default]
    OneMinute,
    FiveMinutes,
    FifteenMinutes,
}

impl LockAfter {
    pub const ALL: [LockAfter; 4] = [
        LockAfter::AtOnce,
        LockAfter::OneMinute,
        LockAfter::FiveMinutes,
        LockAfter::FifteenMinutes,
    ];

    pub fn seconds(self) -> u64 {
        match self {
            LockAfter::AtOnce => 0,
            LockAfter::OneMinute => 60,
            LockAfter::FiveMinutes => 300,
            LockAfter::FifteenMinutes => 900,
        }
    }

    /// Read defensively, as the phone does: anything unknown is the default.
    pub fn from_seconds(seconds: u64) -> Self {
        Self::ALL
            .iter()
            .copied()
            .find(|choice| choice.seconds() == seconds)
            .unwrap_or_default()
    }
}

impl Serialize for LockAfter {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(self.seconds())
    }
}

impl<'de> Deserialize<'de> for LockAfter {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A value of another shape (a later version's) is the default too.
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(value
            .as_u64()
            .map(LockAfter::from_seconds)
            .unwrap_or_default())
    }
}

/// The lock of one vault, as kept in its settings. Written as `Stored`:
/// a kind and fields a later version added are kept and written back as
/// they were, so an older Talia never drops or weakens a newer lock.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub struct VaultLock {
    pub kind: LockKind,
    /// The kind as a later version wrote it, for an `Unknown` kind.
    pub(crate) kind_text: Option<String>,
    /// The password's salt, hex.
    pub salt: Option<String>,
    /// The password's PBKDF2 hash, hex.
    pub hash: Option<String>,
    pub iterations: Option<u32>,
    /// Wrong passwords in a row.
    pub wrong_tries: u32,
    /// Unix milliseconds before which no password is checked; 0 for none.
    /// Talia: by the wall clock, so the wait survives quitting; a clock set
    /// forward ends a stored wait early. Within a session the steady clock
    /// still holds it (`Gate::wait_left`) (decided 2026-12-01).
    pub wait_until: i64,
    pub lock_after: LockAfter,
    /// The lock was offered once after the vault was set up.
    pub offered: bool,
    /// Fields a later version added.
    pub(crate) extra: serde_json::Map<String, serde_json::Value>,
}

/// The record as `settings.json` holds it.
#[derive(Serialize, Deserialize)]
struct Stored {
    #[serde(default = "off_text")]
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    salt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    iterations: Option<u32>,
    #[serde(default)]
    wrong_tries: u32,
    #[serde(default)]
    wait_until: i64,
    #[serde(default)]
    lock_after: LockAfter,
    #[serde(default)]
    offered: bool,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

fn off_text() -> String {
    LockKind::Off.text().to_string()
}

impl From<Stored> for VaultLock {
    fn from(stored: Stored) -> Self {
        let kind = LockKind::from_text(&stored.kind);
        Self {
            kind,
            kind_text: (kind == LockKind::Unknown).then_some(stored.kind),
            salt: stored.salt,
            hash: stored.hash,
            iterations: stored.iterations,
            wrong_tries: stored.wrong_tries,
            wait_until: stored.wait_until,
            lock_after: stored.lock_after,
            offered: stored.offered,
            extra: stored.extra,
        }
    }
}

impl From<VaultLock> for Stored {
    fn from(lock: VaultLock) -> Self {
        let kind = match (lock.kind, lock.kind_text) {
            (LockKind::Unknown, Some(text)) => text,
            (kind, _) => kind.text().to_string(),
        };
        Self {
            kind,
            salt: lock.salt,
            hash: lock.hash,
            iterations: lock.iterations,
            wrong_tries: lock.wrong_tries,
            wait_until: lock.wait_until,
            lock_after: lock.lock_after,
            offered: lock.offered,
            extra: lock.extra,
        }
    }
}

/// Never prints the salt, the hash, or what a later version added:
/// settings are logged in places.
impl fmt::Debug for VaultLock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultLock")
            .field("kind", &self.kind)
            .field("kind_text", &self.kind_text)
            .field("password_set", &self.hash.is_some())
            .field("iterations", &self.iterations)
            .field("wrong_tries", &self.wrong_tries)
            .field("wait_until", &self.wait_until)
            .field("lock_after", &self.lock_after)
            .field("offered", &self.offered)
            .field("other_fields", &self.extra.len())
            .finish()
    }
}

/// A password, wiped from memory when dropped and never printed.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub Zeroizing<String>);

impl Secret {
    pub fn new(s: String) -> Self {
        Self(Zeroizing::new(s))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// What a new password lacks, if anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewPasswordProblem {
    TooShort,
    NotTheSame,
}

/// A new password, typed twice: at least eight characters, the same both
/// times.
pub fn check_new_password(first: &str, second: &str) -> Result<(), NewPasswordProblem> {
    if first.chars().count() < MIN_PASSWORD_CHARS {
        return Err(NewPasswordProblem::TooShort);
    }
    if first != second {
        return Err(NewPasswordProblem::NotTheSame);
    }
    Ok(())
}

/// The bytes a password is hashed from: the same text typed on another
/// keyboard gives the same bytes.
fn prepared(password: &str) -> Zeroizing<String> {
    Zeroizing::new(password.nfc().collect())
}

impl VaultLock {
    /// The lock as found in a vault's settings: none is Off.
    pub fn of(lock: Option<&VaultLock>) -> VaultLock {
        lock.cloned().unwrap_or_default()
    }

    /// Whether this vault asks anything when it opens.
    pub fn locks(&self) -> bool {
        self.kind.locks()
    }

    /// Sets the kind, as this version writes it.
    pub fn set_kind(&mut self, kind: LockKind) {
        self.kind = kind;
        self.kind_text = None;
    }

    /// Sets a new password: a fresh salt, the hash, the iterations, and the
    /// count of wrong tries cleared.
    pub fn set_password(&mut self, password: &str) {
        self.set_password_with(password, ITERATIONS)
    }

    pub(crate) fn set_password_with(&mut self, password: &str, iterations: u32) {
        let mut salt = [0u8; SALT_BYTES];
        rand::rngs::OsRng.fill_bytes(&mut salt);
        let iterations = iterations.clamp(1, MAX_ITERATIONS);
        let mut hash = Zeroizing::new([0u8; HASH_BYTES]);
        pbkdf2::derive(
            ALGORITHM,
            NonZeroU32::new(iterations).expect("clamped to at least 1"),
            &salt,
            prepared(password).as_bytes(),
            &mut hash[..],
        );
        self.set_kind(LockKind::Password);
        self.salt = Some(hex::encode(salt));
        self.hash = Some(hex::encode(&hash[..]));
        self.iterations = Some(iterations);
        self.wrong_tries = 0;
        self.wait_until = 0;
    }

    /// Forgets the password, keeping the other choices.
    pub fn clear_password(&mut self) {
        self.salt = None;
        self.hash = None;
        self.iterations = None;
        self.wrong_tries = 0;
        self.wait_until = 0;
    }

    /// Whether `password` is this record's password, in constant time, with
    /// the record's own count of iterations. Only a password lock has one; a
    /// record of another kind, or without a whole verifier, matches nothing.
    pub fn password_matches(&self, password: &str) -> bool {
        if self.kind != LockKind::Password {
            return false;
        }
        let (Some(salt), Some(hash), Some(iterations)) = (
            self.salt.as_deref().and_then(|s| hex::decode(s).ok()),
            self.hash.as_deref().and_then(|h| hex::decode(h).ok()),
            self.iterations
                .filter(|i| *i <= MAX_ITERATIONS)
                .and_then(NonZeroU32::new),
        ) else {
            return false;
        };
        if salt.is_empty() || hash.len() != HASH_BYTES {
            return false;
        }
        pbkdf2::verify(
            ALGORITHM,
            iterations,
            &salt,
            prepared(password).as_bytes(),
            &hash,
        )
        .is_ok()
    }

    /// The state after one more wrong try at `now_ms`.
    pub fn after_wrong_try(&mut self, now_ms: i64) {
        self.wrong_tries = self.wrong_tries.saturating_add(1);
        self.wait_until = now_ms.saturating_add(delay_after(self.wrong_tries).as_millis() as i64);
    }

    /// The right password: the count starts afresh.
    pub fn after_right_try(&mut self) {
        self.wrong_tries = 0;
        self.wait_until = 0;
    }

    /// How long before another password is looked at, zero when one may be
    /// tried now. Never more than the count of wrong tries asks for, so a
    /// clock set back does not stretch the wait.
    pub fn wait_left(&self, now_ms: i64) -> Duration {
        let left = self.wait_until.saturating_sub(now_ms);
        if left <= 0 {
            return Duration::ZERO;
        }
        Duration::from_millis(left as u64).min(delay_after(self.wrong_tries))
    }
}

/// How long to wait after `wrong_tries` wrong passwords in a row: the
/// iPhone app's numbers.
pub fn delay_after(wrong_tries: u32) -> Duration {
    const MINUTE: u64 = 60;
    if wrong_tries <= FREE_TRIES {
        return Duration::ZERO;
    }
    let steps = [30, MINUTE, 5 * MINUTE, 15 * MINUTE];
    Duration::from_secs(
        steps
            .get((wrong_tries - FREE_TRIES - 1) as usize)
            .copied()
            .unwrap_or(60 * MINUTE),
    )
}

/// Should the vault lock again on coming back to Talia's window? `left_at`
/// is when the window was left, by the wall clock and by the computer's own
/// steady clock; `None` when it never was. A wall clock that went BACKWARDS
/// counts as time up; the steady clock keeps a clock set back from
/// shortening the time away.
pub fn should_relock(
    left_at: Option<(i64, std::time::Instant)>,
    now: (i64, std::time::Instant),
    after: LockAfter,
) -> bool {
    let Some((left_wall, left_steady)) = left_at else {
        return false;
    };
    let away_ms = now.0.saturating_sub(left_wall);
    if away_ms < 0 {
        return true;
    }
    let after_ms = after.seconds() as i64 * 1000;
    let steady_ms = now.1.saturating_duration_since(left_steady).as_millis() as i64;
    away_ms >= after_ms || steady_ms >= after_ms
}

/// A prompt of Talia's own (Touch ID) that ended.
#[derive(Debug, Clone, Copy)]
pub struct PromptEnd {
    pub wall_ms: i64,
    pub steady: std::time::Instant,
    /// The person passed it.
    pub passed: bool,
}

/// Talia's own prompts: whether one is on screen, and how the last one
/// ended.
#[derive(Debug, Clone, Copy, Default)]
pub struct Prompts {
    pub open: bool,
    pub last_end: Option<PromptEnd>,
}

/// When the person left Talia's window.
#[derive(Debug, Clone, Copy)]
pub struct Left {
    pub wall_ms: i64,
    pub steady: std::time::Instant,
    /// The window went to one of Talia's own prompts.
    pub in_prompt: bool,
    /// Left as a prompt passed: coming straight back is not time away.
    pub grace: bool,
}

/// Time inside Talia's own prompt counts as time away beyond the chosen
/// time, and never before this: a Touch ID prompt is the person at Talia.
pub const PROMPT_FLOOR: Duration = Duration::from_secs(60);
/// Coming back this soon after a prompt passed is not leaving.
pub const RETURN_GRACE: Duration = Duration::from_secs(3);

/// The time since `from`, or `None` when the wall clock went backwards.
/// The steady clock keeps a clock set back from shortening it.
fn elapsed(from: (i64, std::time::Instant), now: (i64, std::time::Instant)) -> Option<Duration> {
    let wall_ms = now.0.saturating_sub(from.0);
    if wall_ms < 0 {
        return None;
    }
    Some(Duration::from_millis(wall_ms as u64).max(now.1.saturating_duration_since(from.1)))
}

/// Is the time away up? Talia: as `should_relock`, with Talia's own
/// prompts in the count (decided 2026-12-01):
/// - the window went to one of them and it is still up: time away beyond
///   the chosen time, and at least `PROMPT_FLOOR`;
/// - it passed: the time away runs from its end, and coming straight back
///   is not leaving;
/// - it was turned down or failed: the whole time since the window was
///   left counts beyond `PROMPT_FLOOR`, and the time since it ended as
///   usual.
pub fn away_is_up(
    left: Option<Left>,
    prompts: Prompts,
    now: (i64, std::time::Instant),
    after: LockAfter,
) -> bool {
    let Some(left) = left else {
        return false;
    };
    let after = Duration::from_secs(after.seconds());
    let since = |at: (i64, std::time::Instant), at_least: Duration| match elapsed(at, now) {
        None => true,
        Some(away) => away >= after.max(at_least),
    };
    let left_at = (left.wall_ms, left.steady);
    if !left.in_prompt {
        let at_least = if left.grace {
            RETURN_GRACE
        } else {
            Duration::ZERO
        };
        return since(left_at, at_least);
    }
    let end = prompts
        .last_end
        .filter(|end| end.steady >= left.steady && !prompts.open);
    match end {
        None => since(left_at, PROMPT_FLOOR),
        Some(end) if end.passed => since((end.wall_ms, end.steady), RETURN_GRACE),
        Some(end) => since(left_at, PROMPT_FLOOR) || since((end.wall_ms, end.steady), RETURN_GRACE),
    }
}

/// Unix milliseconds now, by the wall clock.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Few rounds, so the tests stay quick; the count is the record's.
    const QUICK: u32 = 1_000;

    fn with_password(password: &str) -> VaultLock {
        let mut lock = VaultLock::default();
        lock.set_password_with(password, QUICK);
        lock
    }

    #[test]
    fn a_new_password_takes_600000_rounds() {
        assert_eq!(ITERATIONS, 600_000);
        let mut lock = VaultLock::default();
        lock.set_password("correct horse");
        assert_eq!(lock.iterations, Some(600_000));
        assert_eq!(lock.kind, LockKind::Password);
        assert_eq!(hex::decode(lock.salt.as_ref().unwrap()).unwrap().len(), 16);
        assert_eq!(hex::decode(lock.hash.as_ref().unwrap()).unwrap().len(), 32);
        assert!(lock.password_matches("correct horse"));
    }

    #[test]
    fn the_verifier_knows_the_right_password_only() {
        let lock = with_password("correct horse");
        assert!(lock.password_matches("correct horse"));
        assert!(!lock.password_matches("correct hors"));
        assert!(!lock.password_matches("Correct horse"));
        assert!(!lock.password_matches(""));
        // Two records of the same password share nothing: a fresh salt each.
        let again = with_password("correct horse");
        assert_ne!(lock.salt, again.salt);
        assert_ne!(lock.hash, again.hash);
        // The same text from another keyboard (a decomposed accent) is the
        // same password.
        let accented = with_password("caf\u{e9} au lait");
        assert!(accented.password_matches("cafe\u{301} au lait"));
    }

    #[test]
    fn the_iterations_are_read_from_the_record() {
        let lock = with_password("correct horse");
        assert_eq!(lock.iterations, Some(QUICK));
        // Checked with the record's own count, not today's default.
        assert!(lock.password_matches("correct horse"));
        let mut changed = lock.clone();
        changed.iterations = Some(QUICK + 1);
        assert!(!changed.password_matches("correct horse"));
        // A record without a whole verifier, or with an absurd count,
        // matches nothing.
        let mut broken = lock.clone();
        broken.iterations = None;
        assert!(!broken.password_matches("correct horse"));
        broken.iterations = Some(u32::MAX);
        assert!(!broken.password_matches("correct horse"));
        let mut no_hash = lock;
        no_hash.hash = None;
        assert!(!no_hash.password_matches("correct horse"));
    }

    #[test]
    fn a_new_password_is_eight_characters_typed_twice() {
        assert_eq!(
            check_new_password("1234567", "1234567"),
            Err(NewPasswordProblem::TooShort)
        );
        assert_eq!(
            check_new_password("12345678", "12345679"),
            Err(NewPasswordProblem::NotTheSame)
        );
        assert_eq!(check_new_password("12345678", "12345678"), Ok(()));
        // Characters, not bytes.
        assert_eq!(check_new_password("äöüäöüäö", "äöüäöüäö"), Ok(()));
    }

    #[test]
    fn the_waits_grow_as_on_the_phone() {
        let waits: Vec<u64> = (0..=11).map(|n| delay_after(n).as_secs()).collect();
        assert_eq!(
            waits,
            vec![0, 0, 0, 0, 0, 30, 60, 300, 900, 3600, 3600, 3600]
        );
        let mut lock = with_password("correct horse");
        let t = 1_000_000;
        for _ in 0..4 {
            lock.after_wrong_try(t);
            assert_eq!(lock.wait_left(t), Duration::ZERO);
        }
        lock.after_wrong_try(t);
        assert_eq!(lock.wrong_tries, 5);
        assert_eq!(lock.wait_left(t), Duration::from_secs(30));
        assert_eq!(lock.wait_left(t + 29_000), Duration::from_secs(1));
        assert_eq!(lock.wait_left(t + 30_000), Duration::ZERO);
        lock.after_wrong_try(t + 30_000);
        assert_eq!(lock.wait_left(t + 30_000), Duration::from_secs(60));
        lock.after_right_try();
        assert_eq!((lock.wrong_tries, lock.wait_until), (0, 0));
    }

    #[test]
    fn a_clock_set_back_does_not_stretch_the_wait() {
        let mut lock = with_password("correct horse");
        let t = 10_000_000_000;
        for _ in 0..5 {
            lock.after_wrong_try(t);
        }
        // An hour back: still 30 seconds at most.
        assert_eq!(lock.wait_left(t - 3_600_000), Duration::from_secs(30));
    }

    #[test]
    fn coming_back_after_the_chosen_time_locks_again() {
        let left = Instant::now();
        let at = |seconds: u64| (seconds as i64 * 1000, left + Duration::from_secs(seconds));
        let away =
            |seconds: u64, after: LockAfter| should_relock(Some((0, left)), at(seconds), after);
        // Never left: nothing.
        assert!(!should_relock(None, at(10_000), LockAfter::AtOnce));
        // At once: any time away.
        assert!(away(0, LockAfter::AtOnce));
        for (after, seconds) in [
            (LockAfter::OneMinute, 60),
            (LockAfter::FiveMinutes, 300),
            (LockAfter::FifteenMinutes, 900),
        ] {
            assert!(!away(seconds - 1, after), "{:?}", after);
            assert!(away(seconds, after), "{:?}", after);
        }
    }

    #[test]
    fn a_clock_that_went_backwards_counts_as_time_up() {
        let left = Instant::now();
        // The wall clock is a minute behind where it was left, two seconds
        // later by the steady clock.
        assert!(should_relock(
            Some((120_000, left)),
            (60_000, left + Duration::from_secs(2)),
            LockAfter::FifteenMinutes
        ));
        // Set back by less than the time away: the steady clock still counts
        // the minute and a half.
        assert!(should_relock(
            Some((120_000, left)),
            (125_000, left + Duration::from_secs(90)),
            LockAfter::OneMinute
        ));
    }

    #[test]
    fn lock_after_reads_unknown_values_as_one_minute() {
        assert_eq!(LockAfter::from_seconds(300), LockAfter::FiveMinutes);
        assert_eq!(LockAfter::from_seconds(42), LockAfter::OneMinute);
        let read: VaultLock = serde_json::from_str(r#"{"lock_after":"soon"}"#).unwrap();
        assert_eq!(read.lock_after, LockAfter::OneMinute);
        let read: VaultLock = serde_json::from_str(r#"{"lock_after":0}"#).unwrap();
        assert_eq!(read.lock_after, LockAfter::AtOnce);
    }

    #[test]
    fn a_lock_from_a_later_version_is_kept_as_it_was() {
        let raw = r#"{"kind":"passkey","salt":"00","hash":"11","iterations":1,"lock_after":300,"credential":{"id":"abc"},"rounds_v2":7}"#;
        let read: VaultLock = serde_json::from_str(raw).unwrap();
        assert_eq!(read.kind, LockKind::Unknown);
        assert!(read.locks());
        // Nothing typed opens a kind this version does not know.
        assert!(!read.password_matches(""));
        // Written back as it was read: the kind and the added fields.
        let written: serde_json::Value = serde_json::to_value(&read).unwrap();
        assert_eq!(written["kind"], "passkey");
        assert_eq!(written["credential"]["id"], "abc");
        assert_eq!(written["rounds_v2"], 7);
        assert_eq!(written["lock_after"], 300);
        // Printing it shows none of what was added.
        assert!(!format!("{read:?}").contains("abc"));
        // Switched to a kind this version knows, it is written as such.
        let mut changed = read;
        changed.set_kind(LockKind::Off);
        assert_eq!(serde_json::to_value(&changed).unwrap()["kind"], "off");
    }

    #[test]
    fn only_a_password_lock_takes_a_password() {
        let mut lock = with_password("correct horse");
        assert!(lock.password_matches("correct horse"));
        // A verifier left behind under another kind opens nothing.
        lock.kind = LockKind::TouchId;
        assert!(!lock.password_matches("correct horse"));
        lock.kind = LockKind::Off;
        assert!(!lock.password_matches("correct horse"));
    }

    fn left_at(steady: Instant, in_prompt: bool, grace: bool) -> Left {
        Left {
            wall_ms: 0,
            steady,
            in_prompt,
            grace,
        }
    }

    fn at(start: Instant, seconds: u64) -> (i64, Instant) {
        (seconds as i64 * 1000, start + Duration::from_secs(seconds))
    }

    #[test]
    fn a_prompt_of_talias_own_is_not_leaving_until_it_is_too_long() {
        let t = Instant::now();
        let left = Some(left_at(t, true, false));
        let open = Prompts {
            open: true,
            last_end: None,
        };
        // Up for a few seconds: not away, even at once.
        assert!(!away_is_up(left, open, at(t, 5), LockAfter::AtOnce));
        // Up beyond the chosen time (and a minute at least): away.
        assert!(away_is_up(left, open, at(t, 60), LockAfter::AtOnce));
        assert!(!away_is_up(
            left,
            open,
            at(t, 899),
            LockAfter::FifteenMinutes
        ));
        assert!(away_is_up(
            left,
            open,
            at(t, 900),
            LockAfter::FifteenMinutes
        ));
        // Up for an hour, then turned down: away on coming back.
        let refused = Prompts {
            open: false,
            last_end: Some(PromptEnd {
                wall_ms: 3_600_000,
                steady: t + Duration::from_secs(3600),
                passed: false,
            }),
        };
        assert!(away_is_up(left, refused, at(t, 3601), LockAfter::OneMinute));
    }

    #[test]
    fn after_a_prompt_the_time_away_runs_from_its_end() {
        let t = Instant::now();
        let left = Some(left_at(t, true, false));
        let passed = Prompts {
            open: false,
            last_end: Some(PromptEnd {
                wall_ms: 10_000,
                steady: t + Duration::from_secs(10),
                passed: true,
            }),
        };
        // Straight back after it passed: not away, even at once.
        assert!(!away_is_up(left, passed, at(t, 11), LockAfter::AtOnce));
        // Gone elsewhere after it: away from its end.
        assert!(away_is_up(left, passed, at(t, 14), LockAfter::AtOnce));
        assert!(!away_is_up(left, passed, at(t, 69), LockAfter::OneMinute));
        assert!(away_is_up(left, passed, at(t, 70), LockAfter::OneMinute));
        // A prompt that ended before the window was left says nothing.
        let earlier = Some(left_at(t + Duration::from_secs(20), true, false));
        assert!(!away_is_up(
            earlier.map(|l| Left {
                wall_ms: 20_000,
                ..l
            }),
            passed,
            at(t, 30),
            LockAfter::AtOnce
        ));
    }

    #[test]
    fn coming_straight_back_after_an_unlock_is_not_leaving() {
        let t = Instant::now();
        let left = Some(left_at(t, false, true));
        assert!(!away_is_up(
            left,
            Prompts::default(),
            at(t, 1),
            LockAfter::AtOnce
        ));
        assert!(away_is_up(
            left,
            Prompts::default(),
            at(t, 3),
            LockAfter::AtOnce
        ));
        // Without the grace, at once is at once.
        let plain = Some(left_at(t, false, false));
        assert!(away_is_up(
            plain,
            Prompts::default(),
            at(t, 0),
            LockAfter::AtOnce
        ));
        // A clock that went backwards is time up, prompt or not.
        let back = (-5_000, t + Duration::from_secs(1));
        assert!(away_is_up(
            Some(left_at(t, true, false)),
            Prompts::default(),
            back,
            LockAfter::FifteenMinutes
        ));
    }

    #[test]
    fn the_record_never_prints_its_secrets() {
        let lock = with_password("correct horse");
        let printed = format!("{lock:?}");
        assert!(!printed.contains(lock.hash.as_deref().unwrap()));
        assert!(!printed.contains(lock.salt.as_deref().unwrap()));
        assert_eq!(
            format!("{:?}", Secret::new("correct horse".into())),
            "Secret(..)"
        );
    }
}

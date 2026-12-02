//! The rules of a refresh, as pure functions (decided 2026-11-30).
//!
//! Ported from Talia for iPhone, whose refresh was tested many times on real
//! vaults: `refreshSessionPlan.ts` (what a session can do next),
//! `refreshGate.ts` (where a refresh is offered), `SendScreen.tsx` (one
//! transaction per coin, what is skipped and why), `RefreshSessionScreen.tsx`
//! (the cast of the primary path, sending) and `PendingCosignScreen.tsx`
//! (`sendBatch`). They live outside the page so they can be tested: the
//! self-custody rule is too important to leave to a reading of a view.

use std::time::Duration;

use liana::{
    descriptors::{LianaDescriptor, PathInfo},
    miniscript::bitcoin::{bip32::Fingerprint, psbt::Psbt, Amount, OutPoint, Txid},
};

/// The server takes at most this many co-sign requests in one code round
/// (the iPhone's `COSIGN_BATCH_MAX`).
pub const COSIGN_BATCH_MAX: usize = 50;

/// The breath between two broadcasts of one refresh: the iPhone's
/// `await delay(3000)` in `sendBatch`, its tested value. Never a burst.
pub const SEND_BATCH_DELAY: Duration = Duration::from_millis(3000);

/// What a session knows when it asks what it can do next.
#[derive(Debug, Clone, Default)]
pub struct RefreshPlanInput {
    /// One entry per coin: can this transaction be broadcast as it stands?
    pub finalized: Vec<bool>,
    /// Every key on the path that belongs to the client.
    pub customer_fps: Vec<Fingerprint>,
    /// Which of those have already signed in this session.
    pub signed_fps: Vec<Fingerprint>,
    /// 21st Capital's key on this path, or `None` when the vault holds none.
    pub cosign_fp: Option<Fingerprint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshPlan {
    /// Every transaction is complete: the client can send, with nobody else.
    pub can_send: bool,
    /// Keys of the client's own that have not signed yet.
    pub own_keys_left: Vec<Fingerprint>,
    /// Co-signing is available as an OPTION.
    pub can_cosign: bool,
    /// There is a co-signer, but this batch is past the one-round limit.
    pub cosign_over_batch_limit: bool,
    /// Nothing left to try here: no own key, no co-sign.
    pub stuck: bool,
}

/// The product rule (the iPhone's `refreshPlan`): Talia is self-custodial,
/// so a client whose own keys can still satisfy the policy must always be
/// able to finish alone. Co-signing is one way on, never the automatic next
/// step and never the only one.
pub fn refresh_plan(input: &RefreshPlanInput) -> RefreshPlan {
    let can_send = !input.finalized.is_empty() && input.finalized.iter().all(|f| *f);
    let own_keys_left: Vec<Fingerprint> = input
        .customer_fps
        .iter()
        .filter(|fp| !input.signed_fps.contains(fp))
        .copied()
        .collect();
    let over_limit = input.cosign_fp.is_some() && input.finalized.len() > COSIGN_BATCH_MAX;
    let can_cosign = input.cosign_fp.is_some() && !over_limit;
    RefreshPlan {
        can_send,
        // Complete work is never stuck, whatever else is true.
        stuck: !can_send && own_keys_left.is_empty() && !can_cosign,
        own_keys_left,
        can_cosign,
        cosign_over_batch_limit: over_limit,
    }
}

/// The primary path's cast: which 21st Capital key co-signs, and which keys
/// are the client's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cast {
    pub cosign_fp: Option<Fingerprint>,
    pub customer_fps: Vec<Fingerprint>,
    /// How many signatures the path wants.
    pub threshold: usize,
}

/// The cast of a vault's primary path. `cosigners` are 21st Capital's
/// co-signer keys as known in this run; a vault that holds none is pure
/// self-custody and has a cast too. `None` when the path has no key of the
/// client's: a refresh session does not apply there.
pub fn cast(primary: &PathInfo, cosigners: &[Fingerprint]) -> Option<Cast> {
    let (threshold, keys) = match primary {
        PathInfo::Single(key) => (1, vec![key.master_fingerprint()]),
        PathInfo::Multi(k, keys) => (*k, keys.iter().map(|k| k.master_fingerprint()).collect()),
    };
    let mut fps: Vec<Fingerprint> = Vec::new();
    for fp in keys {
        if !fps.contains(&fp) {
            fps.push(fp);
        }
    }
    let cosign_fp = fps.iter().find(|fp| cosigners.contains(fp)).copied();
    let customer_fps: Vec<Fingerprint> = fps
        .into_iter()
        .filter(|fp| !cosigners.contains(fp))
        .collect();
    if customer_fps.is_empty() {
        return None;
    }
    Some(Cast {
        cosign_fp,
        customer_fps,
        threshold,
    })
}

/// Signatures the primary path still wants; at least 1 while a transaction
/// is incomplete (the iPhone's `stillNeeded`).
pub fn still_needed(cast: &Cast, signed_fps: &[Fingerprint]) -> usize {
    cast.threshold.saturating_sub(signed_fps.len()).max(1)
}

/// Where a refresh is offered (the iPhone's `refreshOffered`): on a vault
/// with a timelock. Every vault Talia Desktop opens has one, so the entry is
/// always in the menu.
pub fn refresh_offered(descriptor: &LianaDescriptor) -> bool {
    descriptor.first_timelock_value() > 0
}

/// Can this transaction be broadcast as it stands: has its primary path all
/// the signatures it wants?
pub fn finalized(descriptor: &LianaDescriptor, psbt: &Psbt) -> bool {
    descriptor
        .partial_spend_info(psbt)
        .map(|info| {
            let primary = info.primary_path();
            primary.sigs_count >= primary.threshold
        })
        .unwrap_or(false)
}

/// Why a coin got no transaction of its own (the iPhone's skipped lines).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// Too small to pay its own network fee.
    TooSmall,
    /// Anything else, in the daemon's own words.
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub outpoint: OutPoint,
    pub amount: Amount,
    pub reason: SkipReason,
}

/// One coin's refresh as it moves through the session (the iPhone's `Leg`).
#[derive(Debug, Clone)]
pub struct Leg {
    pub outpoint: OutPoint,
    /// The draft's ID in this vault.
    pub txid: Txid,
    /// The working copy: every signature collected so far is merged into it.
    pub psbt: Psbt,
    /// The fresh address of this vault the coin moves to.
    pub destination: String,
    /// What arrives: the coin minus this transaction's fee.
    pub amount: Amount,
    pub fee: Amount,
    /// It can be broadcast as it stands.
    pub finalized: bool,
    /// Set once it is on the network.
    pub sent: bool,
    /// Set when broadcasting this one failed, so the client is told which.
    pub error: Option<String>,
}

/// What a built transaction must be to be one coin's refresh: exactly one
/// input, the coin, and exactly one output. Anything else is never signed.
pub fn is_one_coin_refresh(psbt: &Psbt, outpoint: &OutPoint) -> bool {
    let tx = &psbt.unsigned_tx;
    tx.input.len() == 1 && tx.input[0].previous_output == *outpoint && tx.output.len() == 1
}

/// Talia: the one output pays this vault's own address (decided
/// 2026-12-01). The vault's descriptor derives the address the output's
/// keys name, and the output must be exactly it: a refresh built by a
/// server (Liana Connect) that pays anyone else is never signed.
pub fn pays_the_vault(descriptor: &LianaDescriptor, psbt: &Psbt) -> bool {
    let secp = liana::miniscript::bitcoin::secp256k1::Secp256k1::verification_only();
    psbt.unsigned_tx.output.len() == 1
        && descriptor
            .change_indexes(psbt, &secp)
            .iter()
            .any(|change| change.index() == 0)
}

/// The iPhone's `feeLooksAbsurd`: a fee out of all proportion goes out only
/// on the client's word.
pub fn fee_looks_absurd(fee: Amount, input: Amount) -> bool {
    fee.to_sat() > 100_000 && fee.to_sat() > input.to_sat() / 10
}

/// The first unsent leg whose fee is absurd, if any. Talia: else the fees of
/// every unsent leg together, when they are absurd against the coins together
/// (decided 2026-12-01): many fees each just under the line add up to one
/// out of all proportion.
pub fn absurd_fee(legs: &[Leg]) -> Option<Amount> {
    let unsent = || legs.iter().filter(|leg| !leg.sent);
    if let Some(leg) = unsent().find(|leg| fee_looks_absurd(leg.fee, leg.amount + leg.fee)) {
        return Some(leg.fee);
    }
    let fee: Amount = unsent().map(|leg| leg.fee).sum();
    let input: Amount = unsent().map(|leg| leg.amount + leg.fee).sum();
    fee_looks_absurd(fee, input).then_some(fee)
}

/// When each of `count` broadcasts starts, counted from the first: one after
/// another, `SEND_BATCH_DELAY` apart. The wait follows a broadcast that went
/// out and comes before the next, never after the last.
pub fn pause_before(index: usize, previous_went_out: bool) -> Duration {
    if index > 0 && previous_went_out {
        SEND_BATCH_DELAY
    } else {
        Duration::ZERO
    }
}

/// The title of the page once the session sent itself (the iPhone's
/// `sessionSentWords` and `sessionNothingSent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    AllSent,
    PartlySent,
    NothingSent,
}

pub fn outcome(legs: &[Leg]) -> Outcome {
    let sent = legs.iter().filter(|leg| leg.sent).count();
    if sent == 0 {
        Outcome::NothingSent
    } else if sent >= legs.len() {
        Outcome::AllSent
    } else {
        Outcome::PartlySent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn fp(s: &str) -> Fingerprint {
        Fingerprint::from_str(s).unwrap()
    }

    fn input(
        finalized: &[bool],
        customer: &[&str],
        signed: &[&str],
        cosign: Option<&str>,
    ) -> RefreshPlanInput {
        RefreshPlanInput {
            finalized: finalized.to_vec(),
            customer_fps: customer.iter().map(|s| fp(s)).collect(),
            signed_fps: signed.iter().map(|s| fp(s)).collect(),
            cosign_fp: cosign.map(fp),
        }
    }

    /// Own keys that can finish, finish: nothing goes to 21st Capital.
    #[test]
    fn own_keys_that_suffice_never_ask_for_a_co_signature() {
        // 2 of 3 with our key as the third: both own keys signed, complete.
        let plan = refresh_plan(&input(
            &[true, true],
            &["aaaaaaaa", "bbbbbbbb"],
            &["aaaaaaaa", "bbbbbbbb"],
            Some("0c5bbb9a"),
        ));
        assert!(plan.can_send);
        assert!(!plan.stuck);
        assert!(plan.own_keys_left.is_empty());
    }

    /// One own key signed, another left: the own key is a way on, and
    /// co-signing only an option beside it.
    #[test]
    fn another_own_key_comes_before_us() {
        let plan = refresh_plan(&input(
            &[false],
            &["aaaaaaaa", "bbbbbbbb"],
            &["aaaaaaaa"],
            Some("0c5bbb9a"),
        ));
        assert!(!plan.can_send);
        assert_eq!(plan.own_keys_left, vec![fp("bbbbbbbb")]);
        assert!(plan.can_cosign);
        assert!(!plan.stuck);
    }

    /// A vault with no key of ours never offers co-signing.
    #[test]
    fn no_co_signer_no_co_signing() {
        let plan = refresh_plan(&input(&[false], &["aaaaaaaa"], &[], None));
        assert!(!plan.can_cosign);
        assert!(!plan.cosign_over_batch_limit);
        assert_eq!(plan.own_keys_left, vec![fp("aaaaaaaa")]);
    }

    /// One code round covers 50 transactions; 51 is past it, and with no
    /// own key left the session says so instead of offering a dead end.
    #[test]
    fn a_co_sign_round_covers_fifty() {
        let fifty = refresh_plan(&input(
            &[false; COSIGN_BATCH_MAX],
            &["aaaaaaaa"],
            &["aaaaaaaa"],
            Some("0c5bbb9a"),
        ));
        assert!(fifty.can_cosign);
        assert!(!fifty.stuck);
        let more = refresh_plan(&input(
            &[false; COSIGN_BATCH_MAX + 1],
            &["aaaaaaaa"],
            &["aaaaaaaa"],
            Some("0c5bbb9a"),
        ));
        assert!(!more.can_cosign);
        assert!(more.cosign_over_batch_limit);
        assert!(more.stuck);
        // Past the limit with an own key left: that key is the way on.
        let own = refresh_plan(&input(
            &[false; COSIGN_BATCH_MAX + 1],
            &["aaaaaaaa", "bbbbbbbb"],
            &["aaaaaaaa"],
            Some("0c5bbb9a"),
        ));
        assert!(own.cosign_over_batch_limit);
        assert!(!own.stuck);
    }

    /// Complete work is never stuck, and nothing is complete with no coin.
    #[test]
    fn complete_is_never_stuck_and_empty_is_never_complete() {
        assert!(!refresh_plan(&input(&[], &["aaaaaaaa"], &[], None)).can_send);
        let done = refresh_plan(&input(&[true], &["aaaaaaaa"], &["aaaaaaaa"], None));
        assert!(done.can_send && !done.stuck);
    }

    /// The broadcasts are the iPhone's 3 seconds apart, never a burst, and
    /// nothing waits before the first or after one that did not go out.
    #[test]
    fn broadcasts_are_three_seconds_apart() {
        assert_eq!(SEND_BATCH_DELAY, Duration::from_millis(3000));
        assert_eq!(pause_before(0, false), Duration::ZERO);
        assert_eq!(pause_before(1, true), SEND_BATCH_DELAY);
        assert_eq!(pause_before(4, true), SEND_BATCH_DELAY);
        assert_eq!(pause_before(2, false), Duration::ZERO);
    }

    #[test]
    fn a_fee_out_of_all_proportion_is_asked_about() {
        let sats = Amount::from_sat;
        assert!(!fee_looks_absurd(sats(2_000), sats(10_000)));
        assert!(!fee_looks_absurd(sats(100_000), sats(200_000)));
        assert!(fee_looks_absurd(sats(150_000), sats(1_000_000)));
        assert!(!fee_looks_absurd(sats(150_000), sats(10_000_000)));
    }

    fn leg(fee: u64, coin: u64, sent: bool) -> Leg {
        Leg {
            outpoint: OutPoint::null(),
            txid: Txid::from_str(&"00".repeat(32)).unwrap(),
            psbt: empty_psbt(),
            destination: String::new(),
            amount: Amount::from_sat(coin - fee),
            fee: Amount::from_sat(fee),
            finalized: true,
            sent,
            error: None,
        }
    }

    fn empty_psbt() -> Psbt {
        use liana::miniscript::bitcoin::{absolute::LockTime, transaction::Version, Transaction};
        Psbt::from_unsigned_tx(Transaction {
            version: Version::TWO,
            lock_time: LockTime::ZERO,
            input: Vec::new(),
            output: Vec::new(),
        })
        .unwrap()
    }

    /// Talia: fifty fees each just under the line are asked about as the
    /// session's one fee (decided 2026-12-01); fees that are small against
    /// the coins together, or already sent, are not.
    #[test]
    fn a_session_whose_fees_add_up_out_of_all_proportion_is_asked_about() {
        let fifty: Vec<Leg> = (0..50).map(|_| leg(99_000, 500_000, false)).collect();
        assert!(fifty
            .iter()
            .all(|leg| !fee_looks_absurd(leg.fee, leg.amount + leg.fee)));
        assert_eq!(absurd_fee(&fifty), Some(Amount::from_sat(4_950_000)));
        // The same fees on large coins are in proportion.
        let large: Vec<Leg> = (0..50).map(|_| leg(99_000, 100_000_000, false)).collect();
        assert_eq!(absurd_fee(&large), None);
        // What went out already is not asked about again.
        let mut rest = fifty.clone();
        for leg in rest.iter_mut().take(49) {
            leg.sent = true;
        }
        assert_eq!(absurd_fee(&rest), None);
        // One absurd leg is named by its own fee first.
        let mut one = fifty;
        one[3] = leg(150_000, 400_000, false);
        assert_eq!(absurd_fee(&one), Some(Amount::from_sat(150_000)));
    }

    #[test]
    fn signatures_still_needed_are_at_least_one() {
        let cast = Cast {
            cosign_fp: None,
            customer_fps: vec![fp("aaaaaaaa"), fp("bbbbbbbb"), fp("cccccccc")],
            threshold: 3,
        };
        assert_eq!(still_needed(&cast, &[fp("aaaaaaaa")]), 2);
        assert_eq!(
            still_needed(&cast, &[fp("aaaaaaaa"), fp("bbbbbbbb"), fp("cccccccc")]),
            1
        );
    }
}

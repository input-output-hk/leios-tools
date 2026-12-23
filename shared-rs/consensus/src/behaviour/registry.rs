//! Action registry — the serialisable [`ActionSpec`] (leaf-action kind +
//! params) the behaviour-tree engine deserialises from config, plus the
//! deterministic seeding helpers ([`child_seed`], [`seed_from_node_id`]).

use serde::{Deserialize, Serialize};

use crate::behaviour::tree::control::{
    Corruption, DoubleVoteTargets, NetFloodKind, VoteReplayMode,
};
use crate::leios::NoVoteReason;

/// Serialisable description of a behaviour-tree **leaf action** — the
/// action-kind discriminant plus its parameters. This is the action registry
/// for the BT engine ([`super::tree`]): a `[behaviours.<id>]` of `type =
/// "Action"` carries a `spec` that deserialises into one of these, and
/// [`build_action`](super::tree::actions::build_action) materialises the
/// matching [`LeafAction`](super::tree::actions::LeafAction).
///
/// Composition (honest fallback, AND/OR) is expressed by the tree structure
/// itself (`Action(honest)` / `Join` / `Sequence`), so there is no `Honest` or
/// `Composite` leaf variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ActionSpec {
    #[serde(rename = "rb-header-equivocator")]
    RbHeaderEquivocator {
        #[serde(default = "default_equivocator_ways")]
        ways: u8,
    },
    #[serde(rename = "lazy-voter")]
    LazyVoter {
        #[serde(default = "default_lazy_reason")]
        reason: NoVoteReason,
    },
    #[serde(rename = "t22")]
    T22 {
        vote_threshold: u8,
        non_voting_threshold: u8,
        hide_eb_tx_received: bool,
    },
    #[serde(rename = "withhold-txs")]
    WithholdTxs {
        withholding_slots: u64,
        tx_producer_only: bool,
        /// Whether to withhold txs on the tx-submission protocol.
        #[serde(default = "default_true")]
        withhold_tx_submission: bool,
        /// Whether to withhold txs on the Leios fetch protocol.
        #[serde(default)]
        withhold_leios_fetch: bool,
    },
    #[serde(rename = "deep-reorg")]
    DeepReorg { every_slots: u64, depth: u64 },
    #[serde(rename = "drop-inbound-peers")]
    DropInboundPeers { probability: f64 },
    #[serde(rename = "lie-about-eb-size")]
    LieAboutEbSize {
        #[serde(default = "default_lie_scale")]
        scale_num: u32,
        #[serde(default = "default_lie_scale")]
        scale_den: u32,
        #[serde(default)]
        offset: i32,
    },
    #[serde(rename = "echo-to-source")]
    EchoToSource,
    #[serde(rename = "cert-suppressor")]
    CertSuppressor,
    /// Insert one selected transaction before another in an
    /// otherwise ordinary EB candidate. File paths are consumed by the caller.
    #[serde(rename = "insert-eb-transaction-before")]
    InsertEbTransactionBefore {
        insert_mag: String,
        target_mag: String,
        evidence_dir: String,
    },
    /// AUDIT — forge a `leios_certificate` whose signers bitfield names the
    /// whole committee but whose aggregate is only this node's own BLS vote
    /// signature. Probes whether `verifyLeiosCert` binds the aggregate to the
    /// named signer set. No parameters (a single, well-defined forgery).
    #[serde(rename = "single-bls-cert")]
    SingleBlsCert,
    /// AUDIT (T14 variant #2) — forge a `leios_certificate` whose signers
    /// bitfield is a DELIBERATELY WRONG length (`⌈n/8⌉ + 1` bytes) while
    /// otherwise well-formed. `verifyLeiosCert` rejects the mismatched length as
    /// `MalformedSigners` before any BLS math — the cheapest invalid-cert reject.
    /// No parameters (a single, well-defined length lie).
    #[serde(rename = "wrong-len-cert")]
    WrongLenCert,
    /// AUDIT (T14 variant #3) — forge a `leios_certificate` that is well-formed
    /// in every structural way (correct `⌈n/8⌉` bitfield length, all-committee
    /// bitfield, a genuine 48-byte G1 aggregate) but whose aggregate signs the
    /// WRONG message: a deterministically-derived hash (the announcing RB hash,
    /// bitwise-complemented) rather than the announcing RB the cert rides on.
    /// `verifyLeiosCert` binds the aggregate to the announcing RB's hash, so a
    /// valid aggregate over the wrong hash fails with `InvalidSignature` — the
    /// dearest-to-reject variant (full aggregate-pubkey reconstruction + a
    /// pairing check). No parameters (a single, well-defined context lie).
    #[serde(rename = "wrong-context-cert")]
    WrongContextCert,
    /// AUDIT (T14 variant #4) — forge a `leios_certificate` whose `signers`
    /// bitfield has the CORRECT length (`⌈n/8⌉` bytes, so it clears the length
    /// check, unlike `wrong-len-cert`) but sets ONLY out-of-range bits: indices
    /// `>= committee_size` in the padding of the final byte, and NO in-range
    /// bit. `verifyLeiosCert` applies an `idx < n` guard when decoding the
    /// bitfield, dropping every out-of-range bit, so the effective signer set is
    /// EMPTY and the cert carries zero committee weight — the ledger rejects it
    /// for `InsufficientWeight`, a third distinct verdict after
    /// `MalformedSigners` (wrong-len) and `InvalidSignature` (wrong-context /
    /// single-bls). The aggregate is never reached. Requires `committee_size %
    /// 8 != 0` (a multiple-of-8 committee has no padding bits). No parameters (a
    /// single, well-defined empty-signer-set lie).
    #[serde(rename = "non-member-cert")]
    NonMemberCert,
    /// Phantom Tx EB — fabricated EB of `n_txs` unfetchable phantom txs.
    #[serde(rename = "phantom-tx-eb")]
    PhantomTxEb {
        #[serde(default = "default_fake_eb_txs")]
        n_txs: u32,
    },
    /// Dummy Tx EB — fabricated EB of `n_txs` servable dummy txs.
    #[serde(rename = "dummy-tx-eb")]
    DummyTxEb {
        #[serde(default = "default_fake_eb_txs")]
        n_txs: u32,
    },
    /// Hollow EB — empty manifest announced with a false declared size.
    /// Probes whether the receiver gates/pre-allocates on the advertised
    /// `eb_size` before fetching the (empty) body.
    #[serde(rename = "hollow-eb")]
    HollowEb {
        #[serde(default = "default_hollow_bytes")]
        declared_bytes: u64,
    },
    /// Loaded Tx EB — fabricated EB whose manifest is sourced from the node's
    /// configured attack magazine (`eb_magazine_path`): `take` real, offline-
    /// authored txs (e.g. double-spends or theft txs) pinned + served like
    /// Dummy. The magazine decides the payload; the node stays threat-agnostic.
    #[serde(rename = "loaded-tx-eb")]
    LoadedTxEb {
        #[serde(default = "default_fake_eb_txs")]
        take: u32,
    },
    /// Malformed EB — fabricated EB with a CBOR body corrupted at the encoding
    /// level. `corruption` = truncate | garbage | zero-body | bad-type;
    /// `hash_matches` = true announces the hash of the corrupted bytes (decode-
    /// stage reject), false announces the clean hash (content-address-gate
    /// reject). Probes at which stage an invalid EB is discarded (T11).
    #[serde(rename = "malformed-eb")]
    MalformedEb {
        #[serde(default = "default_corruption")]
        corruption: Corruption,
        #[serde(default = "default_true")]
        hash_matches: bool,
    },
    #[serde(rename = "announce-size-lie")]
    AnnounceSizeLie {
        #[serde(default = "default_lie_scale")]
        scale_num: u32,
        #[serde(default = "default_lie_scale")]
        scale_den: u32,
        #[serde(default)]
        offset: i32,
    },
    #[serde(rename = "announce-dangling")]
    AnnounceDangling,
    #[serde(rename = "announce-equivocate")]
    AnnounceEquivocate,
    #[serde(rename = "fake-eb-announce")]
    FakeAnnounce,
    /// Fabricate an announcement with a skewed header slot (future / far past).
    #[serde(rename = "announce-slot-skew")]
    AnnounceSlotSkew {
        #[serde(default)]
        slot_offset: i64,
    },
    /// Flood the network with `count` fabricated announcements per tick.
    #[serde(rename = "announce-flood")]
    AnnounceFlood {
        #[serde(default = "default_flood_count")]
        count: u32,
        #[serde(default)]
        slot_offset: i64,
    },
    /// vote-flood — emit `count` votes over fabricated distinct RB hashes per
    /// tick, bypassing the election gate (unbounded seenVotes/pointStates probe).
    #[serde(rename = "vote-flood")]
    VoteFlood {
        #[serde(default = "default_flood_count")]
        count: u32,
    },
    /// vote-replay (T6/T12) — send captured honest votes back each tick: old
    /// or in-window votes byte for byte, or with a corrupted signature.
    #[serde(rename = "vote-replay")]
    VoteReplay {
        #[serde(default)]
        mode: VoteReplayMode,
        #[serde(default = "default_vote_replay_per_tick")]
        per_tick: u32,
        #[serde(default = "default_vote_replay_min_age_blocks")]
        min_age_blocks: u32,
    },
    /// double-vote (T7) — equivocate each won slot into two valid variants
    /// announcing the same EB, one per peer bucket, and vote for `targets` of
    /// them (`all`: a double vote; `tip`: the control) `delay_slots` later.
    #[serde(rename = "double-vote")]
    DoubleVote {
        #[serde(default)]
        targets: DoubleVoteTargets,
        #[serde(default = "default_double_vote_delay_slots")]
        delay_slots: u32,
    },
    /// fetch-flood (T22) — re-request every announced EB over LeiosFetch
    /// (`MsgLeiosBlockRequest`) `rate` times per second for `window_slots`
    /// slots after its announcement, EVEN AFTER the body is held. Each in-window
    /// EB is flooded independently, so N EBs in the window = N x `rate` requests
    /// per second, fanned to every connected upstream. The preliminary T22
    /// method: overwhelm a node with repeated/known-info fetch requests so honest
    /// requests go unanswered, delaying EB propagation (see threats/t22).
    #[serde(rename = "fetch-flood")]
    FetchFlood {
        /// LeiosFetch requests per second, PER in-window announced EB.
        #[serde(default = "default_fetch_flood_rate")]
        rate: u32,
        /// Slots after an EB's announcement to keep re-requesting it.
        #[serde(default = "default_fetch_flood_window_slots")]
        window_slots: u64,
    },
    /// net-flood (T35) — the *isolated* fetch-flood. A dedicated flood-only node
    /// opens many of its OWN downstream connections to named target pools and
    /// re-requests EB bodies (`attack = "eb"`) or block-body ranges
    /// (`attack = "praos"`), draining the target's serve capacity. Unlike
    /// `fetch-flood` (which re-uses this node's existing upstream peers), net-flood
    /// is a clean-room attacker and only runs in a node configured
    /// `run_mode = "flood-only"` (so the node isn't also a participating peer and
    /// does not distort the measurement). Carries pool *names*; the
    /// pool->address registry and network magic live in the node's own config.
    /// While this action is active (slot-gated like any other), the embedded flood
    /// engine runs; `go_honest` / deselecting it stops the engine.
    #[serde(rename = "net-flood")]
    NetFlood {
        /// Which flood engine: `"eb"` (LeiosFetch EB bodies) or `"praos"`
        /// (BlockFetch block-body ranges). Invalid values are rejected at load.
        #[serde(default)]
        attack: NetFloodKind,
        /// Target pool names from the node's registry. Fail-closed: empty = flood
        /// nothing (the actuator refuses to default to every pool, which would
        /// include live relays).
        #[serde(default)]
        pools: Vec<String>,
        /// Downstream connections to open per relay.
        #[serde(default = "default_net_flood_conns")]
        connections_per_relay: u32,
        /// praos only: block-range width per request (ignored for `eb`).
        #[serde(default = "default_net_flood_range_width")]
        range_width: u32,
        /// praos only: blocks back from the tip to target (ignored for `eb`).
        #[serde(default = "default_net_flood_tip_offset")]
        tip_offset: u32,
    },
    /// eb-burst (T23) — withhold `count` REAL, self-produced EBs, then release
    /// the whole batch in one tick. (`withhold_slots`/`n_txs` are legacy spec
    /// fields, unused by the real-EB actuator.)
    #[serde(rename = "eb-burst")]
    EbBurst {
        #[serde(default = "default_withhold_slots")]
        withhold_slots: u32,
        #[serde(default = "default_flood_count")]
        count: u32,
        #[serde(default = "default_fake_eb_txs")]
        n_txs: u32,
    },
    #[serde(rename = "withhold-eb-block-announce")]
    WithholdEbAnnounce,
    /// Flood the local tx generator at `rate` txs/sec (garbage or magazine).
    #[serde(rename = "tx-flood")]
    TxFlood {
        #[serde(default = "default_tx_flood_rate")]
        rate: u32,
    },
    /// blacklist-blocks — blacklist the ancestor `offset` blocks behind the
    /// common chain tip supplied through `env.tip` (`0` = the tip itself).
    #[serde(rename = "blacklist-blocks")]
    BlacklistBlocks {
        #[serde(default)]
        offset: u64,
    },
}

fn default_fake_eb_txs() -> u32 {
    8
}

fn default_true() -> bool {
    true
}

fn default_hollow_bytes() -> u64 {
    100_000
}

fn default_corruption() -> Corruption {
    Corruption::Garbage
}

fn default_tx_flood_rate() -> u32 {
    1000
}

fn default_fetch_flood_rate() -> u32 {
    2
}

fn default_fetch_flood_window_slots() -> u64 {
    80
}

fn default_net_flood_conns() -> u32 {
    100
}

fn default_net_flood_range_width() -> u32 {
    1
}

fn default_net_flood_tip_offset() -> u32 {
    3
}

fn default_vote_replay_per_tick() -> u32 {
    100
}

/// Twice the rc-2026w47 vote window (8 blocks), so an `old` vote is outside it.
fn default_vote_replay_min_age_blocks() -> u32 {
    16
}

/// The honest vote opens three announcement periods (3 s on the devnet) after
/// the announcing slot; vote then, once receivers have adopted a variant.
fn default_double_vote_delay_slots() -> u32 {
    3
}

fn default_flood_count() -> u32 {
    100
}

fn default_withhold_slots() -> u32 {
    20
}

fn default_lazy_reason() -> NoVoteReason {
    NoVoteReason::Declined
}

fn default_equivocator_ways() -> u8 {
    2
}

fn default_lie_scale() -> u32 {
    1
}

/// Mix `seed` with `child_index` to give each composite child a
/// distinct deterministic stream.  Uses Blake2b to avoid linear
/// correlations between sibling seeds.
pub(crate) fn child_seed(seed: u64, idx: usize) -> u64 {
    let mut h = blake2b_simd::Params::new().hash_length(8).to_state();
    h.update(&seed.to_le_bytes());
    h.update(&(idx as u64).to_le_bytes());
    let out = h.finalize();
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&out.as_bytes()[..8]);
    u64::from_le_bytes(buf)
}

/// Derive a deterministic u64 seed from a node identifier string.  Use
/// when the per-node config supplies no explicit RNG seed but the
/// behaviour still needs a stable starting point across re-runs.
pub fn seed_from_node_id(node_id: &str) -> u64 {
    let mut h = blake2b_simd::Params::new().hash_length(8).to_state();
    h.update(node_id.as_bytes());
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&h.finalize().as_bytes()[..8]);
    u64::from_le_bytes(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eb_tx_insertion_requires_all_fixture_paths() {
        let spec: ActionSpec = toml::from_str(
            r#"kind = "insert-eb-transaction-before"
insert_mag = "insert.mag"
target_mag = "target.mag"
evidence_dir = "evidence""#,
        )
        .unwrap();
        assert_eq!(
            spec,
            ActionSpec::InsertEbTransactionBefore {
                insert_mag: "insert.mag".into(),
                target_mag: "target.mag".into(),
                evidence_dir: "evidence".into(),
            }
        );
        assert!(toml::from_str::<ActionSpec>(
            r#"kind = "insert-eb-transaction-before"
insert_mag = "insert.mag"
target_mag = "target.mag""#,
        )
        .is_err());
    }

    #[test]
    fn fetch_flood_parses_from_generated_spec() {
        // Locks the .bt-generated spec (kind = "fetch-flood", rate, window_slots)
        // to ActionSpec::FetchFlood so serde drift is caught in CI, not at runtime.
        let spec: ActionSpec =
            toml::from_str(r#"kind = "fetch-flood"
rate = 2
window_slots = 80"#)
            .unwrap();
        assert_eq!(spec, ActionSpec::FetchFlood { rate: 2, window_slots: 80 });

        // Defaults apply when the params are omitted (rate 2, window 80).
        let bare: ActionSpec = toml::from_str(r#"kind = "fetch-flood""#).unwrap();
        assert_eq!(bare, ActionSpec::FetchFlood { rate: 2, window_slots: 80 });
    }

    #[test]
    fn double_vote_parses_from_generated_spec() {
        let spec: ActionSpec = toml::from_str(
            r#"kind = "double-vote"
targets = "tip"
delay_slots = 5"#,
        )
        .unwrap();
        assert_eq!(
            spec,
            ActionSpec::DoubleVote {
                targets: DoubleVoteTargets::Tip,
                delay_slots: 5,
            }
        );
        let active: ActionSpec = toml::from_str(
            r#"kind = "double-vote"
targets = "primary"
delay_slots = 3"#,
        )
        .unwrap();
        assert_eq!(
            active,
            ActionSpec::DoubleVote {
                targets: DoubleVoteTargets::Primary,
                delay_slots: 3,
            }
        );
        // Defaults: vote for every variant, 3 slots after the announcing slot.
        let bare: ActionSpec = toml::from_str(r#"kind = "double-vote""#).unwrap();
        assert_eq!(
            bare,
            ActionSpec::DoubleVote {
                targets: DoubleVoteTargets::All,
                delay_slots: 3,
            }
        );
        assert!(toml::from_str::<ActionSpec>(
            r#"kind = "double-vote"
targets = "both""#
        )
        .is_err());
    }

    #[test]
    fn vote_replay_parses_from_generated_spec() {
        use crate::behaviour::tree::control::VoteReplayMode;
        let spec: ActionSpec = toml::from_str(
            r#"kind = "vote-replay"
mode = "old"
per_tick = 100
min_age_blocks = 16"#,
        )
        .unwrap();
        assert_eq!(
            spec,
            ActionSpec::VoteReplay {
                mode: VoteReplayMode::Old,
                per_tick: 100,
                min_age_blocks: 16,
            }
        );
        for (name, mode) in [
            ("old", VoteReplayMode::Old),
            ("in-window", VoteReplayMode::InWindow),
            ("garbage-old", VoteReplayMode::GarbageOld),
            ("garbage-in-window", VoteReplayMode::GarbageInWindow),
            ("wrong-sig", VoteReplayMode::WrongSig),
        ] {
            let spec: ActionSpec =
                toml::from_str(&format!("kind = \"vote-replay\"\nmode = \"{name}\"")).unwrap();
            assert_eq!(
                spec,
                ActionSpec::VoteReplay {
                    mode,
                    per_tick: 100,
                    min_age_blocks: 16,
                },
                "{name}"
            );
            assert_eq!(VoteReplayMode::parse(name), Some(mode));
        }
        assert!(toml::from_str::<ActionSpec>(
            r#"kind = "vote-replay"
mode = "nope""#
        )
        .is_err());
    }

    #[test]
    fn action_spec_round_trips() {
        let spec = ActionSpec::RbHeaderEquivocator { ways: 2 };
        let json = serde_json::to_string(&spec).unwrap();
        let back: ActionSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ActionSpec::RbHeaderEquivocator { ways: 2 });
    }

    #[test]
    fn child_seed_distinct_per_index() {
        let s = 0xCAFEBABE;
        let a = child_seed(s, 0);
        let b = child_seed(s, 1);
        let c = child_seed(s, 2);
        assert_ne!(a, b);
        assert_ne!(b, c);
        assert_ne!(a, c);
    }

    #[test]
    fn child_seed_deterministic() {
        let s = 0xC0FFEE;
        assert_eq!(child_seed(s, 7), child_seed(s, 7));
    }
}

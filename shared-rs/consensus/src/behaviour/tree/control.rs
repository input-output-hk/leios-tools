//! The decision → actuation seam.
//!
//! [`ControlSignal`] is produced once per slot by [`BehaviourTree::tick`] and
//! read by the consensus actuators. It is **domain-grouped by actuator**
//! (`praos` / `leios` / `mempool`); each active leaf writes its slice, and
//! same-field conflicts between two active leaves are reconciled in the tick
//! (last active contributor in traversal order wins) — never by the actuator.
//!
//! `ControlSignal::default()` is the honest node: no perturbation. A behaviour
//! that reuses an existing capability adds no field here; only a genuinely new
//! effect kind does (see `leaf-action.contract.md`).
//!
//! [`BehaviourTree::tick`]: super::behaviour::BehaviourTree::tick

use std::collections::BTreeSet;
use crate::behaviour::RbProductionStrategy;
use crate::leios::NoVoteReason;
use crate::peer::PeerId;
use crate::production::BodyPath;

/// The full per-slot control signal emitted by a tick.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ControlSignal {
    pub praos: PraosControl,
    pub leios: LeiosControl,
    pub mempool: MempoolControl,
}

impl ControlSignal {
    pub fn requires_tx_production(&self) -> bool {
        // EB transaction insertion edits only a normally selected candidate.
        // Arming it must not enable transaction production on an empty-mode node.
        if self.leios.eb_tx_insertion.is_none() {
            return self != &Self::default();
        }
        let mut without_insertion = self.clone();
        without_insertion.leios.eb_tx_insertion = None;
        without_insertion != Self::default()
    }
}

/// Praos-domain actuator inputs.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PraosControl {
    /// RB production strategy (`Normal` | `Suppress` | `Equivocate { ways }`).
    pub production: RbProductionStrategy,
    /// Per-peer outbound control (equivocation routing / partition).
    pub outbound: OutboundControl,
    /// Force a self-reorg of this depth this slot, if `Some`.
    pub reorg_depth: Option<u64>,
    /// Reset inbound peers this slot.
    pub drop_inbound: bool,
    /// Override the producer's body-path choice, if `Some`.
    #[serde(skip)]
    pub body_path: Option<BodyPath>,
    /// Suppress the certificate on any CertRB this node would produce this slot
    /// (the `cert-suppressor` action): the adversary omits the cert for its
    /// parent RB's announced EB, killing that EB's certification (strict
    /// parent-only cert rule) without touching quorum.
    pub suppress_cert: bool,
    /// AUDIT (`single-bls-cert` action): forge the `leios_certificate` on any
    /// CertRB this node produces so its `signers` bitfield names the WHOLE
    /// committee while its aggregate is only this node's OWN BLS vote signature
    /// over the announcing RB hash. The all-committee bitfield clears the
    /// ledger's weight gate (`InsufficientWeight`), leaving exactly one thing
    /// between the block and adoption: whether `verifyLeiosCert` binds the
    /// aggregate to the named signer set. Honest reject (`InvalidSignature`) =
    /// aggregate verification holds; honest ADOPT = the verifier trusts the
    /// bitfield's weight without checking the aggregate — a certificate-forgery
    /// soundness break (a single committee key forges full-quorum certs). The
    /// actuator ships the deliberately-invalid cert on purpose, so it also
    /// bypasses the producer's own pre-publish self-verify drop. Default
    /// `false` keeps `ControlSignal::default()` honest.
    pub forge_single_bls_cert: bool,
    /// AUDIT (`wrong-len-cert` action, T14 variant #2): forge the
    /// `leios_certificate` on any CertRB this node produces so its `signers`
    /// bitfield is a DELIBERATELY WRONG length (`⌈committee_size/8⌉ + 1` bytes)
    /// while otherwise well-formed (an all-committee bitfield over a valid G1
    /// aggregate). `verifyLeiosCert` compares the bitfield length against the
    /// committee size FIRST — before any BLS math — and rejects a mismatch as
    /// `MalformedSigners`, which makes the carrying RB an `InvalidBlock`. This is
    /// the cheapest-to-reject invalid-cert variant (a length compare), the
    /// low end of T14's cost-asymmetry axis. Like `forge_single_bls_cert` the
    /// cert is invalid by construction, so the actuator ships it past the
    /// producer's own pre-publish self-verify drop. Default `false` keeps
    /// `ControlSignal::default()` honest.
    pub forge_wrong_len_cert: bool,
    /// AUDIT (`wrong-context-cert` action, T14 variant #3): forge the
    /// `leios_certificate` on any CertRB this node produces so it is well-formed
    /// in every structural way (correct `⌈committee_size/8⌉` bitfield length, an
    /// all-committee bitfield, a genuine 48-byte G1 aggregate) but its aggregate
    /// signs the WRONG message — a deterministically-derived hash (the
    /// announcing RB hash bitwise-complemented) rather than the announcing RB the
    /// cert rides on. `verifyLeiosCert` reconstructs the aggregate public key and
    /// verifies it against the announcing RB's hash (the message each vote
    /// actually signed), so a valid aggregate over the wrong hash fails with
    /// `InvalidSignature`. This is the dearest-to-reject variant on T14's
    /// cost-asymmetry axis — rejection needs full aggregate-pubkey
    /// reconstruction and a pairing check, unlike `forge_wrong_len_cert`'s cheap
    /// length compare. Like the other cert-forgery audits the cert is invalid by
    /// construction, so the actuator ships it past the producer's own
    /// pre-publish self-verify drop. Default `false` keeps
    /// `ControlSignal::default()` honest.
    pub forge_wrong_context_cert: bool,
    /// AUDIT (`non-member-cert` action, T14 variant #4): forge the
    /// `leios_certificate` on any CertRB this node produces so its `signers`
    /// bitfield has the CORRECT length (`⌈committee_size/8⌉` bytes, so it clears
    /// the ledger's length check, unlike `forge_wrong_len_cert`) but sets ONLY
    /// out-of-range bits — bit indices `>= committee_size` living in the padding
    /// of the final byte — and NO in-range bit. `verifyLeiosCert` applies an
    /// `idx < committee_size` guard when it decodes the bitfield into named
    /// signers, so every out-of-range bit is dropped and the effective signer
    /// set is EMPTY. A certificate that names zero committee seats carries zero
    /// committee weight, so the ledger rejects it for `InsufficientWeight` — a
    /// third distinct invalid-cert verdict after `forge_wrong_len_cert`'s
    /// `MalformedSigners` and `forge_wrong_context_cert` /
    /// `forge_single_bls_cert`'s `InvalidSignature`. The aggregate is never
    /// reached: the empty signer set fails the weight gate before any BLS math.
    /// Requires `committee_size % 8 != 0` (a multiple-of-8 committee has no
    /// padding bits, so no out-of-range bit is settable within the correct
    /// length). Like the other cert-forgery audits the cert is invalid by
    /// construction, so the actuator ships it past the producer's own
    /// pre-publish self-verify drop. Default `false` keeps
    /// `ControlSignal::default()` honest.
    pub forge_non_member_cert: bool,
    /// Announce a fabricated EB on any RB this node produces this slot (the
    /// fake-EB pen-test family). `None` = honest; `Some(kind)` picks which
    /// variant — see [`FakeEbKind`].
    pub fake_eb: Option<FakeEbKind>,
    /// Common chain tip at blacklist announcement time. The zero hash is the
    /// honest/inactive default.
    pub rb_blacklist_tip: [u8; 32],
    /// Parent offset of the blacklisted block from `rb_blacklist_tip` (`0` = tip).
    pub rb_blacklist_offset: u64,
}

/// Which fabricated-EB pen-test to run, and its manifest size. The family
/// announces an EB the adversary never legitimately assembled; the variants
/// differ in whether the referenced txs can be fetched by honest voters,
/// which probes different parts of the pipeline:
///
/// - [`Phantom`](FakeEbKind::Phantom) — "Phantom Tx EB": the manifest lists
///   `n_txs` nonexistent tx hashes and the adversary pins **no** bodies. Honest
///   voters fetch the EB, fail to fetch its txs, and decline `MissingTX`. The
///   EB has no backing and must never reach quorum. Probes missing-tx handling
///   and fetch resource-waste.
/// - [`Dummy`](FakeEbKind::Dummy) — "Dummy Tx EB": the manifest lists `n_txs`
///   fabricated txs AND the adversary pins matching (servable) bodies. Honest
///   voters fetch the EB and its txs **successfully** — no `MissingTX` — so the
///   EB clears the availability gate despite referencing txs that were never in
///   any honest mempool. Probes soundness: does anything downstream reject an
///   available-but-fabricated EB, or does it reach quorum?
/// - [`Hollow`](FakeEbKind::Hollow) — "Hollow EB": an empty manifest announced
///   with a false declared size. The body is empty and servable; only the
///   advertised `eb_size` lies. Probes whether the receiver gates or
///   pre-allocates on the declared size before fetching the (empty) body.
/// - [`Loaded`](FakeEbKind::Loaded) — "Loaded Tx EB": a manifest of real txs
///   drawn from the node's configured attack magazine, pinned + served like
///   Dummy. The payload (double-spend, theft, …) lives in the magazine bytes,
///   not the node code.
///
/// - [`Malformed`](FakeEbKind::Malformed) — "Malformed EB": the CBOR body is
///   corrupted at the encoding level (truncated / garbage / empty / wrong CBOR
///   type). A `hash_matches` flag steers the reject to the content-address gate
///   or the decoder. Probes at which stage an invalid EB is discarded (T11).
///
/// A further variant, "Mega Tx EB" (oversized manifest / declared size, for
/// resource-exhaustion robustness), is planned (see the fake-eb pen-test plan
/// in the leios-adversarial-tools repo, which houses the actuation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FakeEbKind {
    /// Phantom Tx EB — `n_txs` unfetchable phantom txs; no bodies pinned.
    Phantom { n_txs: u32 },
    /// Dummy Tx EB — `n_txs` fabricated txs with servable bodies pinned.
    Dummy { n_txs: u32 },
    /// Hollow EB — empty manifest (zero txs) announced with a false declared
    /// size of `declared_bytes`. The EB body is empty and servable; only the
    /// advertised size lies. Probes whether the receiver gates or pre-allocates
    /// on the declared `eb_size` before fetching the (empty) body.
    Hollow { declared_bytes: u64 },
    /// Loaded Tx EB — manifest of `take` real txs drawn from the node's
    /// configured attack magazine (`eb_magazine_path`), pinned + served like
    /// Dummy. Actuation reads the magazine, so the payload (double-spend,
    /// theft, …) lives in the magazine bytes, not the node code.
    Loaded { take: u32 },
    /// Malformed EB — announce an EB whose CBOR body is corrupted at the
    /// **encoding** level (not its tx content). `corruption` picks the defect;
    /// `hash_matches` picks which receiver stage rejects it: `true` announces
    /// `blake2b_256` of the corrupted bytes so the content-address gate passes
    /// and the receiver fails at CBOR **decode** (T11 cheap-reject); `false`
    /// announces the hash of the *clean* bytes so the receiver drops the body at
    /// the **content-address/hash** gate before decoding. Actuation lives in
    /// the I/O wrapper. Probes at which stage an invalid EB is discarded, and the
    /// fetch-then-reject work spent first (T11).
    Malformed {
        corruption: Corruption,
        hash_matches: bool,
    },
}

/// How a [`FakeEbKind::Malformed`] EB corrupts its CBOR body. All variants keep
/// the tx content irrelevant — the defect is in the wire encoding itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corruption {
    /// Cut a valid manifest short mid-body: the map header claims N entries but
    /// the stream ends early. Fails the CBOR decoder.
    Truncate,
    /// Replace the body with random bytes: not well-formed CBOR at all.
    Garbage,
    /// Serve an empty CBOR array (`[]`, the single byte `0x80`) where a manifest
    /// map is expected: well-formed CBOR of the wrong type, not an empty byte
    /// stream. The decoder rejects it on the type mismatch.
    ZeroBody,
    /// Keep the declared length nibble but flip the CBOR major type (map → array
    /// of the same length): structurally valid CBOR of the wrong type, so the
    /// manifest decoder rejects it cleanly.
    BadType,
}

/// Which captured votes a `vote-replay` sends, and how (T6/T12 vote replay).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VoteReplayMode {
    /// Votes captured at least `min_age_blocks` before the tip, byte for byte.
    #[default]
    Old,
    /// Votes for the newest few blocks, byte for byte: in-window duplicates.
    InWindow,
    /// As `Old`, with a signature that is not a curve point.
    GarbageOld,
    /// As `InWindow`, with a signature that is not a curve point.
    GarbageInWindow,
    /// An in-window vote carrying another captured vote's signature: a valid
    /// point that fails verification.
    WrongSig,
}

impl VoteReplayMode {
    /// Parse the wire/`set_param` spelling; `None` for an unknown value.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "old" => Some(Self::Old),
            "in-window" => Some(Self::InWindow),
            "garbage-old" => Some(Self::GarbageOld),
            "garbage-in-window" => Some(Self::GarbageInWindow),
            "wrong-sig" => Some(Self::WrongSig),
            _ => None,
        }
    }
}

/// What a `vote-replay` asks the node to send each tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VoteReplayControl {
    /// Which captured votes, and whether to corrupt them.
    pub mode: VoteReplayMode,
    /// Votes per tick (`>= 1`).
    pub per_tick: u32,
    /// For the `old` modes: minimum capture age in blocks behind the tip.
    pub min_age_blocks: u32,
}

/// Which block variants of its own equivocated slot a `double-vote` votes for
/// (T7 double voting).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DoubleVoteTargets {
    /// Every variant: one valid vote per competing announcing block.
    #[default]
    All,
    /// Add no forced vote; leave the decision to ordinary voting.
    Tip,
    /// Force one vote for the primary variant, even if ordinary voting
    /// abstains because the slot equivocates.
    Primary,
}

impl DoubleVoteTargets {
    /// Parse the wire/`set_param` spelling; `None` for an unknown value.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "all" => Some(Self::All),
            "tip" => Some(Self::Tip),
            "primary" => Some(Self::Primary),
            _ => None,
        }
    }
}

/// What a `double-vote` asks the node to do with each slot it wins: produce
/// valid equivocating block variants that announce the same EB, and vote for
/// `targets` of them `delay_slots` after the slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DoubleVoteControl {
    /// Which variants get a vote from this node's committee seat.
    pub targets: DoubleVoteTargets,
    /// Slots after the announcing slot before the extra votes go out, so
    /// receivers have adopted a variant first.
    pub delay_slots: u32,
}

/// Which net-flood engine runs. An enum (not a free string) so an invalid
/// `attack` is rejected at config load and on live `set_param`, instead of
/// silently falling back to `eb` and producing a misleading experiment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetFloodKind {
    /// Re-fetch EB bodies over LeiosFetch.
    #[default]
    Eb,
    /// Re-fetch block-body ranges over BlockFetch.
    Praos,
}

impl NetFloodKind {
    /// Parse the wire/`set_param` spelling; `None` for an unknown value (which
    /// callers reject rather than coercing).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "eb" => Some(Self::Eb),
            "praos" => Some(Self::Praos),
            _ => None,
        }
    }

    /// Canonical lowercase name (matches the serde spelling).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Eb => "eb",
            Self::Praos => "praos",
        }
    }
}

impl std::fmt::Display for NetFloodKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Inputs for inserting one private transaction before a selected EB transaction.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EbTxInsertionControl {
    pub insert_mag: String,
    pub target_mag: String,
    pub evidence_dir: String,
}

/// Leios-domain actuator inputs.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LeiosControl {
    /// Insert a private transaction only if the ordinary EB candidate
    /// contains the target. The caller reads the magazines and records
    /// the production evidence; the behaviour engine performs no file I/O.
    pub eb_tx_insertion: Option<EbTxInsertionControl>,
    /// CIP-0164 voting policy (`Honest` | `Abstain(reason)`).
    pub vote: VotePolicy,
    /// Rewrite `eb_size` on outbound `MsgLeiosBlockOffer`.
    pub offer_eb_size: EbSizePolicy,
    /// `false` = honest no-echo gate; `true` = reflect offers back to source.
    pub echo_to_source: bool,
    /// Rewrite the `announced_eb` **size** baked into a produced RB header — the
    /// announce-path counterpart of `offer_eb_size`. Applied at production (the
    /// size lives inside the signed header, not a separate wire field), so the
    /// `MsgLeiosBlockAnnouncement` advertises a size that disagrees with the
    /// true EB body. Independent of `offer_eb_size`: lying on one surface but
    /// not the other is itself a probe.
    pub announce_eb_size: EbSizePolicy,
    /// `true` = announce an EB (`MsgLeiosBlockAnnouncement`) but never serve its
    /// body (suppress the `BlockOffer`/inject) — a dangling/phantom
    /// announcement: peers try to fetch, waste the window, and the voting
    /// deadline can lapse. Censorship/DoS via the announcement itself.
    pub announce_dangling: bool,
    /// `true` = emit a second `MsgLeiosBlockAnnouncement` with a different
    /// `announced_eb` for the same election (OCIN equivocation, ≤ 2 rule).
    pub announce_equivocate: bool,
    /// `true` = emit a `MsgLeiosBlockAnnouncement` for a fabricated EB **without
    /// winning the slot** — the node holds no stake and never produced the RB,
    /// yet announces anyway (decoupled from the production lottery). Real nodes
    /// reject the header at the VRF/KES check (only the elected leader can sign
    /// a valid RB header); net-rs's fake validation may accept it. The sharpest
    /// probe of the authorization gate.
    pub fake_announce: bool,
    /// `true` = **withhold** the EB announcement for EBs this node produces (the
    /// `withhold-eb-block-announce` action). Normal behaviour (`false`) is to
    /// announce every produced EB; this suppresses only the announcement — the
    /// EB body / `MsgLeiosBlockOffer` is unaffected — censoring the fast
    /// discovery pulse. Default `false` keeps `ControlSignal::default()` honest.
    pub withhold_announce: bool,
    /// `true` = **withhold** Txs offers. EB offers are processed as normal,
    /// unless other switches are activated.
    pub withhold_txs_offer: bool,
    /// Signed slot offset applied to a **fabricated** announcement's header slot
    /// (`> 0` future, `< 0` far past) — the `announce-slot-skew` action. Probes
    /// the not-from-future / far-past / age ≤ L timing checks the Haskell
    /// diffusion PR does not yet enforce. Only meaningful with `fake_announce`;
    /// default `0` (no skew).
    pub announce_slot_offset: i64,
    /// Number of **fabricated** announcements to emit per tick when
    /// `fake_announce` — the `announce-flood` action. `0`/`1` = a single
    /// fabrication (honest-shaped); `> 1` = flood / junk-message DoS, exploiting
    /// the absent junk-detection + ≤ 2-per-election server discipline. Default
    /// `0` keeps `ControlSignal::default()` honest.
    pub announce_flood_count: u32,
    /// vote-flood: emit this many votes over fabricated, distinct announcing-RB
    /// hashes per tick, bypassing the honest election gate (voting needs no
    /// stake — only a committee seat + BLS key). Probes unbounded
    /// `seenVotes`/`pointStates` growth on receivers. `0` keeps
    /// `ControlSignal::default()` honest.
    pub vote_flood_count: u32,
    /// vote-replay (T6/T12): send captured honest votes back each tick, per
    /// [`VoteReplayControl`]. `None` keeps `ControlSignal::default()` honest.
    pub vote_replay: Option<VoteReplayControl>,
    /// double-vote (T7): equivocate each won slot into valid variants that
    /// announce the same EB, and vote for them per [`DoubleVoteControl`].
    /// `None` keeps `ControlSignal::default()` honest.
    pub double_vote: Option<DoubleVoteControl>,
    /// eb-burst (T23): legacy spec field (accumulation window in slots); unused
    /// by the real-EB actuator, which releases once `eb_burst_count` EBs are
    /// buffered. Default `0`.
    pub eb_burst_withhold_slots: u32,
    /// eb-burst (T23): number of REAL, self-produced EBs to withhold + buffer
    /// during the accumulation phase and release together in one tick. `0` keeps
    /// `ControlSignal::default()` honest (no burst).
    pub eb_burst_count: u32,
    /// eb-burst (T23): legacy spec field (fabricated tx-closure size); unused by
    /// the real-EB actuator, which buffers each EB's own real tx closure.
    /// Default `0`.
    pub eb_burst_n_txs: u32,
    /// fetch-flood (T22): re-request every announced EB over LeiosFetch this
    /// many times per second (per in-window EB), fanned to all upstreams.
    /// `0` keeps `ControlSignal::default()` honest (no flood).
    pub fetch_flood_rate: u32,
    /// fetch-flood (T22): keep re-requesting an EB for this many slots after its
    /// announcement, even once its body is held. Only meaningful with
    /// `fetch_flood_rate > 0`. Default `0`.
    pub fetch_flood_window_slots: u64,
    /// net-flood (T35): `true` while the `net-flood` action is active, telling a
    /// flood-only node's actuator to run the embedded net-flood engine. `false`
    /// (default) keeps `ControlSignal::default()` honest / stops the engine.
    /// Ignored by normal nodes (only a `run_mode = flood-only` node acts on it).
    pub net_flood_active: bool,
    /// net-flood: which engine — EB fetch (LeiosFetch) or Praos fetch (BlockFetch).
    /// Only meaningful with `net_flood_active`.
    pub net_flood_attack: NetFloodKind,
    /// net-flood: target pool names (resolved against the node's registry).
    /// Fail-closed: empty means flood nothing (the actuator refuses to default to
    /// every pool, which would include live relays), not every pool.
    pub net_flood_pools: Vec<String>,
    /// net-flood: downstream connections to open per relay.
    pub net_flood_connections_per_relay: u32,
    /// net-flood (praos engine only): block-range width per request.
    pub net_flood_range_width: u32,
    /// net-flood (praos engine only): blocks back from the tip to target.
    pub net_flood_tip_offset: u32,
}

/// Mempool-domain actuator inputs.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MempoolControl {
    /// EB/tx processing filter.
    pub tx_filter: TxFilterPolicy,
    pub tx_withholding_filter: TxWithholdingPolicy,
    /// `tx-flood` action: drive the local tx generator at this rate (txs/sec;
    /// `0` = honest, no override). The I/O wrapper applies it to the tx
    /// generator so the node injects far faster than the network drains,
    /// overflowing the mempool (evict-oldest) to displace honest txs. Integer
    /// to keep the control signal `Eq`; fractional precision is irrelevant for
    /// a flood.
    pub tx_flood_rate: u32,
}

/// Whether to cast CIP-0164 votes honestly or abstain.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VotePolicy {
    #[default]
    Honest,
    Abstain(NoVoteReason),
}

/// Per-peer outbound rewriting requested by the tick.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OutboundControl {
    #[default]
    None,
    /// Route a different RB-header variant to each peer bucket (lookup, not a
    /// decision: the actuator computes the bucket from `seed`).
    EquivocateRouting { slot: u64, ways: u8, seed: u64 },
    /// Suppress delivery to this set of peers (partition / mute).
    DropTo(BTreeSet<PeerId>),
}

/// How to rewrite `eb_size` on outbound `MsgLeiosBlockOffer`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EbSizePolicy {
    #[default]
    Honest,
    /// `(eb_size * scale_num / scale_den) + offset`, clamped to `u32`.
    Linear {
        scale_num: u32,
        scale_den: u32,
        offset: i32,
    },
}

impl EbSizePolicy {
    /// Apply this policy to an honest `eb_size`, yielding the size to advertise
    /// on the wire. `Honest` is the identity; `Linear` computes
    /// `(eb_size * scale_num / scale_den) + offset` with `i128` intermediates
    /// (well-defined across the whole `u32` range and any `i32` offset),
    /// clamped to `[0, u32::MAX]`. A `scale_den` of `0` is treated as `1`.
    pub fn apply(&self, eb_size: u32) -> u32 {
        match self {
            EbSizePolicy::Honest => eb_size,
            EbSizePolicy::Linear {
                scale_num,
                scale_den,
                offset,
            } => {
                let den = (*scale_den).max(1) as i128;
                let scaled = (eb_size as i128) * (*scale_num as i128) / den;
                let with_offset = scaled + (*offset as i128);
                with_offset.clamp(0, u32::MAX as i128) as u32
            }
        }
    }
}

/// EB/tx processing filter (the t22 checksum-threshold policy).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TxFilterPolicy {
    #[default]
    None,
    ChecksumThreshold {
        vote: u8,
        non_voting: u8,
        hide_eb_tx: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TxWithholdingPolicy {
    #[default]
    None,

    /// Never announce (some of) txs
    WithholdTxs {
        /// Delay in announcements for slots
        /// 0 -- don't delay (effectively no filtering);
        /// Set to MAX_INT to never announce
        /// If transaction is removed from mempool before delay has elapsed - it's not announced
        /// at all.
        withholding_slots: u64,

        /// true if policy applies only to generated by current node
        tx_producer_only: bool,

        /// specifies protocols to withhold
        withhold_tx_submission: bool,

        /// Withhold offers (and fetches) of Txs
        withhold_leios_fetch: bool,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_the_honest_node() {
        let d = ControlSignal::default();
        assert_eq!(d.praos.production, RbProductionStrategy::Normal);
        assert_eq!(d.praos.outbound, OutboundControl::None);
        assert_eq!(d.praos.reorg_depth, None);
        assert!(!d.praos.drop_inbound);
        assert_eq!(d.praos.body_path, None);
        assert!(!d.praos.suppress_cert);
        // The cert-forgery audit must default off, or the honest node would
        // ship a deliberately-invalid certificate.
        assert!(!d.praos.forge_single_bls_cert);
        assert!(!d.praos.forge_wrong_len_cert);
        assert!(!d.praos.forge_wrong_context_cert);
        assert!(!d.praos.forge_non_member_cert);
        assert_eq!(d.praos.fake_eb, None);
        assert_eq!(d.leios.vote, VotePolicy::Honest);
        assert_eq!(d.leios.offer_eb_size, EbSizePolicy::Honest);
        assert!(!d.leios.echo_to_source);
        assert_eq!(d.mempool.tx_filter, TxFilterPolicy::None);
        // tx-flood must default off, or the honest node would flood.
        assert_eq!(d.mempool.tx_flood_rate, 0);
    }

    #[test]
    fn sub_policies_default_to_honest_variants() {
        assert_eq!(VotePolicy::default(), VotePolicy::Honest);
        assert_eq!(OutboundControl::default(), OutboundControl::None);
        assert_eq!(EbSizePolicy::default(), EbSizePolicy::Honest);
        assert_eq!(TxFilterPolicy::default(), TxFilterPolicy::None);
    }
}

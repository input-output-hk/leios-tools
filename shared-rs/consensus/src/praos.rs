//! Praos longest-chain consensus state machine.
//!
//! `PraosState` owns this node's view of the chain world: its adopted
//! chain tree, block cache, per-peer announced fragments, validator-
//! queue projection, and orphan / in-flight tracking.  It is sans-IO:
//! every public method either mutates state and returns a
//! `Vec<PraosEffect>` describing what the caller's I/O layer should
//! dispatch — fetch a block range, re-intersect with a peer, hand a
//! block to the validator, inject into the chain store — or returns a
//! pure query result.
//!
//! Block bodies and headers are carried as opaque `Vec<u8>`.  CBOR
//! parsing happens at the I/O boundary; this crate never interprets the
//! bytes.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::time::{Duration, Instant};

use serde::Serialize;
use tracing::{debug, info, warn};

use crate::chain_tree::{ChainTree, ChainTreeEntry};
use crate::fetch::{BlockFetchPolicy, LowestRttFirst, PeerRtt, UniformRtt};
use crate::mempool::EbKey;
use crate::peer::PeerId;
use crate::peer_chain::{PeerChain, PeerChainEntry};
use crate::praos_tiebreak::{compare_candidates, prefer_candidate, PraosTiebreakerView};
use crate::types::{hex_prefix, hex_prefix_option, short_hash, Point};
use std::cmp::Ordering;

/// How long an in-flight fetch entry remains "active" before being
/// considered stale and eligible for retry.  The coordinator may
/// silently drop a fetch (e.g. no connected peer has the requested
/// point), so we need a recovery path: if no body arrives within this
/// window, allow a fresh fetch.
pub const IN_FLIGHT_TTL: Duration = Duration::from_secs(15);

/// Minimum interval between chain_tree gap-bridge fetches anchored at the
/// same adopted tip.  Without it, an advancing `best_tip` (the live peer
/// keeps producing) defeats the per-block in-flight dedup — `gap_point`
/// changes every tick, so the bridge re-issues the entire
/// `[adopted_tip → best_tip]` range continuously, amplifying block
/// traffic.  Resets as soon as the adopted tip advances (real progress).
pub const BRIDGE_COOLDOWN: Duration = Duration::from_secs(10);

/// After a peer is classified as `OrphanCandidate`, this much time must
/// pass before it is reconsidered for chain selection.  Caps the
/// orphan-cascade rate at 1/sec per peer even when re-intersection
/// round-trips are millisecond-scale.
pub const ORPHAN_COOLDOWN: Duration = Duration::from_secs(1);

/// After a peer fails to deliver a fetched block (NoBlocks, mux error,
/// timeout, malformed body), this much time must pass before chain
/// selection considers it again.  Without this, `on_block_fetch_failed`
/// re-runs `select_chain_once` immediately and picks the same peer
/// (because nothing has changed about its announced fragment), which
/// busy-loops at microsecond cadence and saturates disk I/O with the
/// fetch-and-fail log pair.  Routing decisions are the fetch policy's
/// job; this cooldown just keeps a known-bad peer out of the running
/// long enough for a different one to be picked.
pub const BLOCK_FETCH_COOLDOWN: Duration = Duration::from_secs(2);

/// How long validation must be frozen with peers offering strictly-better
/// tips before a stuck-rollup WARN is considered.  Catches genuine wedges
/// without crying wolf during the short pauses between bursts of
/// validation.
pub const STUCK_THRESHOLD: Duration = Duration::from_secs(30);

/// Max entries retained in [`PraosState::cert_seen`] for cert-equivocation
/// detection. Bounds memory: only recent elections can plausibly still receive
/// a second (conflicting) certificate, so the oldest are dropped past this cap.
pub const CERT_SEEN_CAP: usize = 512;

/// Minimum interval between stuck-rollup WARNs.  The per-event INFO logs
/// already fire ~1/sec; this rollup is a synthesised once-per-minute
/// summary aimed at an operator skimming logs.
pub const STUCK_WARNING_INTERVAL: Duration = Duration::from_secs(60);

/// Per-peer cooldown between non-contiguous-header WARNs emitted at
/// ChainSync ingress.  The signal is "upstream is forwarding a gappy
/// chain"; reporting every individual gap floods the log without adding
/// information.
pub const GAP_WARNING_INTERVAL: Duration = Duration::from_secs(10);

/// Snapshot of [`PraosState`]'s internal collection sizes plus byte
/// estimates for the equivocation tracking maps.  Emitted per slot via
/// telemetry so leak rate can be plotted independently of run length.
#[derive(Debug, Clone, Serialize)]
pub struct PraosStateSizes {
    pub chain_tree: usize,
    pub block_cache: usize,
    pub validated: usize,
    pub in_flight: usize,
    pub in_flight_validation: usize,
    pub self_produced: usize,
    pub peer_chains: usize,
    pub peer_chain_total: usize,
    pub peer_chain_max: usize,
    pub header_first_seen: usize,
    pub header_hashes_by_slot_issuer: usize,
    pub issuer_hashes_total: usize,
    pub equivocating_rb_slots: usize,
    pub orphan_cooldown: usize,
    pub block_fetch_cooldown: usize,
    /// Rough byte estimate covering `header_hashes_by_slot_issuer` (outer +
    /// inner) and `equivocating_rb_slots`.  Multiplies counts by per-entry
    /// constants — not exact heap usage.
    pub equivocation_bytes_estimate: usize,
}

// ---------------------------------------------------------------------------
// Effect type
// ---------------------------------------------------------------------------

/// Logical action that the I/O wrapper should perform.  PraosState emits
/// these as a side-channel to its mutations; the wrapper drains and
/// dispatches each to the appropriate channel (network commands,
/// validator submissions).  Header / body bodies are opaque bytes; the
/// wrapper rehydrates them into wire types as it dispatches.
#[derive(Debug, Clone)]
pub enum PraosEffect {
    /// Request a contiguous block range from the network.  `peers` is
    /// the [`BlockFetchPolicy`]'s ranked picks among the candidates
    /// known to the chain-tracking state — the I/O wrapper dispatches
    /// one fetch per peer in the list (so a `BroadcastN` policy will
    /// produce a fan-out, while `LowestRttFirst` gives a single peer).
    /// An empty `peers` means no candidate is known yet; the wrapper
    /// can drop the effect or retry later.
    FetchBlockRange {
        from: Point,
        to: Point,
        peers: Vec<PeerId>,
    },
    /// Ask the coordinator to re-run the ChainSync intersection
    /// negotiation with this peer.
    ReIntersect { peer_id: PeerId },
    /// Publish a validated block to the network's responder-side
    /// chain store (so peers fetching from us can get it).
    InjectBlock {
        point: Point,
        header: Vec<u8>,
        body: Vec<u8>,
        block_no: u64,
    },
    /// Roll the chain store back to `target`.  `Origin` clears it.
    InjectRollback { target: Point },
    /// Submit a block to the ledger validator (`LedgerCommand::Apply`).
    ValidatorApply {
        point: Point,
        body: Vec<u8>,
        prev_hash: Option<[u8; 32]>,
        /// True when this is a block WE forged, rather than one received from
        /// a peer. A simulated validator charges CPU cost for validating a
        /// peer's block, but must not charge it for our own: we just built it
        /// from a validated ledger state, and a real node adopts its own block
        /// immediately. Paying that cost delays publishing the block we are
        /// racing to diffuse — a handicap no other node on the network pays.
        self_produced: bool,
    },
    /// Submit a rollback to the ledger validator
    /// (`LedgerCommand::Rollback`).
    ValidatorRollback { target: Point },
    /// Fetch an endorser block referenced by the RB chain (CIP-0164) — the
    /// only trigger during historical sync, where EBs are not gossiped over
    /// LeiosNotify. Emitted by `on_block_received` either on announcement (in
    /// the volatile region, within `tip - k`) or on certification (in the
    /// immutable region, where announced-but-uncertified EBs are skipped). The
    /// EB's point is `(announcing-RB-slot, eb-hash)` — the same slot convention
    /// as the certificate path. `peers` is the [`BlockFetchPolicy`]'s pick among
    /// connected upstreams (any of which is on this chain); the I/O wrapper
    /// issues a Leios block fetch to them.
    FetchAnnouncedEb { eb_point: Point, peers: Vec<PeerId> },
}

// ---------------------------------------------------------------------------
// Cached block
// ---------------------------------------------------------------------------

/// A block we possess (fetched from a peer or self-produced).  Header
/// and body are raw CBOR bytes — the wire types live in net-core and
/// are reconstructed by the I/O wrapper when an effect dispatches them.
#[derive(Debug, Clone)]
pub struct CachedBlock {
    pub point: Point,
    pub block_no: u64,
    pub prev_hash: Option<[u8; 32]>,
    pub header: Vec<u8>,
    pub body: Vec<u8>,
    /// EB hash this block's header announces (CIP-0164 Leios extension).
    /// `None` for opaque or pre-Leios headers; the I/O wrapper sets this
    /// when it parses the header.
    pub announced_eb_hash: Option<[u8; 32]>,
    /// Whether this block's header certifies the parent RB's
    /// announced EB (CIP-0164 Leios extension).  The EB being
    /// certified is resolved via [`PraosState::parent_announced_eb_for_cert`].
    pub certified_eb: bool,
}

// ---------------------------------------------------------------------------
// Selection result types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum OriginKind {
    Genesis,
    ChainOrigin,
}

/// Result of a hybrid ancestor walk that uses `chain_tree` first and
/// falls back to `block_cache` when chain_tree is missing a link.
#[derive(Debug, Clone)]
pub struct HybridWalk {
    /// Hashes from start_hash (index 0) back to the terminating block.
    pub chain: Vec<[u8; 32]>,

    /// Non-none value, if the walk terminated at chain origin:
    /// * Genesis for Point::Origin
    /// * ChainStart for an arbitrary block specified by the sync method (an artificial
    ///   history start that intentionally prevents backtracking earlier for performance
    ///   optimization purposes).
    pub reached_origin: Option<OriginKind>,
}

/// Result of a single pass of the Haskell-aligned chain selection.
#[derive(Debug, Clone)]
pub enum SelectionDecision {
    /// No peer has a chain strictly better than the adopted tip.
    NoBetterChain,
    /// The adopted chain's tip (or one of its ancestors) has been
    /// blacklisted, so the tainted suffix must be abandoned even though no
    /// peer offers a strictly-better chain. Roll our own chain back to
    /// `ancestor` — the deepest adopted ancestor that is still clean —
    /// discarding everything above it. `ancestor == [0u8; 32]` means the
    /// whole adopted chain is tainted and we roll back to Origin.
    RollbackTainted { ancestor: [u8; 32], tip_block_no: u64 },
    /// A peer has a better tip but its chain doesn't connect to the
    /// adopted chain within the visibility window.
    OrphanCandidate { peer_id: PeerId, tip_block_no: u64 },
    /// A peer has a better tip and all blocks from the common ancestor
    /// to its tip are already validated — a fork switch can happen
    /// immediately.
    Switched {
        peer_id: PeerId,
        ancestor: [u8; 32],
        replay: Vec<[u8; 32]>,
        tip_block_no: u64,
    },
    /// A peer has a better tip but some replay blocks aren't fetched.
    WaitingForBlocks {
        peer_id: PeerId,
        ancestor: [u8; 32],
        anchor_point: Option<Point>,
        missing: Vec<Point>,
        tip_block_no: u64,
    },
}

impl fmt::Display for SelectionDecision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBetterChain => f.write_str("NoBetterChain"),
            Self::RollbackTainted {
                ancestor,
                tip_block_no,
            } => write!(
                f,
                "RollbackTainted {{ ancestor: {}, tip_block_no: {tip_block_no} }}",
                hex_prefix(ancestor)
            ),
            Self::OrphanCandidate {
                peer_id,
                tip_block_no,
            } => write!(
                f,
                "OrphanCandidate {{ peer_id: {peer_id}, tip_block_no: {tip_block_no} }}"
            ),
            Self::Switched {
                peer_id,
                ancestor,
                replay,
                tip_block_no,
            } => {
                let replay = replay
                    .iter()
                    .map(|hash| hex_prefix(hash))
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    f,
                    "Switched {{ peer_id: {peer_id}, ancestor: {}, replay: [{replay}], tip_block_no: {tip_block_no} }}",
                    hex_prefix(ancestor)
                )
            }
            Self::WaitingForBlocks {
                peer_id,
                ancestor,
                anchor_point,
                missing,
                tip_block_no,
            } => {
                let anchor_point = anchor_point
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "none".to_string());
                let missing = missing
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    f,
                    "WaitingForBlocks {{ peer_id: {peer_id}, ancestor: {}, anchor_point: {anchor_point}, missing: [{missing}], tip_block_no: {tip_block_no} }}",
                    hex_prefix(ancestor)
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// Praos consensus state for one node.
///
/// Fields are `pub` so adapter code can read and selectively
/// manipulate them.  Treat them as state-machine internals: prefer the
/// public methods, which preserve invariants and emit the right
/// effects.
pub struct PraosState {
    pub node_id: String,
    pub security_param_k: u64,

    /// Optional tip-hot window (in blocks) for block *bodies* only.
    ///
    /// `None` (default) keeps bodies for the full `k` window — archive /
    /// full-history behaviour. `Some(w)` prunes `block_cache` to the last
    /// `w` blocks while chain structure and headers stay pruned at `k`.
    /// Bodies dropped below the window are re-fetched on demand via the
    /// `WaitingForBlocks` → `BlockFetch` path if a fork switch ever needs
    /// them, so `w` only has to cover practical reorg depth plus how far a
    /// slightly-behind peer may be served from the hot cache — far below
    /// `k`. Values `>= k` are inert.
    pub block_body_retention_blocks: Option<u64>,

    pub chain_tree: ChainTree,
    pub adopted_tip_hash: Option<[u8; 32]>,

    /// Points of blocks this node produced.
    pub self_produced: BTreeSet<Point>,
    /// All block bodies we possess.  Pruned beyond k.
    pub block_cache: BTreeMap<[u8; 32], CachedBlock>,
    /// Hashes of cached blocks that have passed validation.
    pub validated: BTreeSet<[u8; 32]>,

    /// Per-peer announced chains.  Drives chain selection.
    pub peer_chains: BTreeMap<PeerId, PeerChain>,
    /// Peers on cooldown after being classified as `OrphanCandidate`.
    pub orphan_cooldown: BTreeMap<PeerId, Instant>,
    /// Peers on cooldown after a `BlockFetch` request failed.  Excluded
    /// from chain selection until the timestamp passes — the fetch
    /// policy then has fresh information ("avoid this peer for a bit")
    /// and routes the next attempt elsewhere.
    pub block_fetch_cooldown: BTreeMap<PeerId, Instant>,

    /// Points currently being fetched (avoid duplicate requests).
    pub in_flight: BTreeMap<Point, Instant>,
    /// Gap-bridge rate-limit: `(adopted_tip_point, next_allowed)`.  The
    /// bridge re-fetches `[adopted_tip → best_tip]`; this stops it from
    /// re-issuing every retry tick while `best_tip` advances.  Cleared
    /// (allowed immediately) when the adopted tip changes.
    pub bridge_cooldown: Option<(Point, Instant)>,
    /// Hashes already submitted to the validator but not yet
    /// `Applied` / `ApplyFailed`.
    pub in_flight_validation: BTreeSet<[u8; 32]>,

    /// Hash the validator's queue will be at after every command we've
    /// already submitted has been processed.
    pub queued_validator_tip: Option<[u8; 32]>,
    /// Hash of the last block the validator has actually `Applied`.
    pub last_validated_tip: Option<[u8; 32]>,
    /// Depth (in blocks) of the most recent adopted rollback, captured at
    /// switch time — before `adopted_tip_hash` is re-anchored, while the old
    /// tip's height is still known. Consumed once via
    /// [`Self::take_last_rollback_depth`] so net-node can telemeter the rollback
    /// depth for the `bounded_rollback_violation` safety sensor.
    pub last_rollback_depth: Option<u64>,
    /// First certificate hash seen per EB election slot, for node-side
    /// certificate-equivocation detection. When a second cert arrives for an
    /// `eb_slot` already here with a *different* `eb_hash`, two conflicting
    /// certificates exist for one election — the highest-severity CIP-0164
    /// safety breach (only possible with adversarial committee weight
    /// ≥ 2·τ−1 = 0.5). Bounded to [`CERT_SEEN_CAP`] entries.
    pub cert_seen: BTreeMap<u64, [u8; 32]>,
    /// EB slots at which certificate equivocation was detected since the last
    /// drain. Consumed via [`Self::take_cert_equivocations`] so net-node can
    /// telemeter it for the `certificate_equivocation` safety sensor.
    pub cert_equivocations: Vec<u64>,
    /// Wall-clock instant of the last successful validation.  Drives the
    /// once-per-minute "chain stuck" rollup WARN; `None` until the first
    /// block is validated so a freshly-booted node doesn't immediately
    /// complain about being stuck.
    pub last_validated_at: Option<Instant>,
    /// Throttle for the stuck-rollup WARN: the timestamp of the most
    /// recent emission.  Compared against [`STUCK_WARNING_INTERVAL`].
    pub last_stuck_warning_at: Option<Instant>,
    /// When a strictly-better peer tip first became available while we were
    /// not advancing.  `None` whenever no peer is ahead of us, and reset on
    /// every successful apply (progress).  The "chain stuck" WARN measures
    /// from here rather than from `last_validated_at`, so a normal
    /// block-production gap — where no better tip exists, or one appears and
    /// we fetch it promptly — never trips it; only a better tip that sits
    /// unadopted does.
    pub better_tip_since: Option<Instant>,
    /// Per-peer throttle for the ChainSync ingress-time non-contiguous
    /// header WARN.  Compared against [`GAP_WARNING_INTERVAL`].
    pub last_gap_warning_at: BTreeMap<PeerId, Instant>,

    /// Slot at which this node first observed each header hash.
    /// Populated by [`PraosState::note_header_first_seen`] from any
    /// arrival path the I/O wrapper recognises as "header seen for the
    /// first time" (peer tip announcement, fetched body, self-produced).
    /// Used by [`PraosState::adopted_tip_header_arrival_slot`] for the
    /// CIP-0164 `LateRBHeader` voting predicate.  Pruned alongside
    /// `block_cache` on the k-prune path.
    pub header_first_seen: BTreeMap<[u8; 32], u64>,
    /// Parsed views from ChainSync headers, available before body fetch.
    pub header_tiebreak: BTreeMap<[u8; 32], PraosTiebreakerView>,
    /// Active era's limit for incumbent replacement (Conway and later: 5).
    pub max_tiebreak_slot_distance: Option<u64>,

    /// Authentic ChainSync-wire header bytes (with their block number),
    /// keyed by block hash, fed by the I/O wrapper via
    /// [`PraosState::note_authentic_header`] from the announcement path.
    /// The cached block — and the header we re-serve downstream — carries
    /// these exact wire bytes rather than a copy reconstructed from the
    /// fetched body. Entries are consumed when the block is cached
    /// ([`PraosState::on_block_received`]) and otherwise pruned by block
    /// number on the k-prune path, bounding the live set to announced-
    /// but-not-yet-fetched headers.
    pub authentic_headers: BTreeMap<[u8; 32], (u64, Vec<u8>)>,

    /// CIP-0164 RB-header equivocation tracker.  Per `(slot, issuer)`
    /// pair, the set of distinct RB header hashes observed.  The
    /// tracker is fed from every path that surfaces a parsed header
    /// (`on_block_received`, `register_self_produced`); insertions
    /// that grow a set past size 1 flag the slot in
    /// [`PraosState::equivocating_rb_slots`].
    pub header_hashes_by_slot_issuer: BTreeMap<(u64, Vec<u8>), BTreeSet<[u8; 32]>>,
    /// Slots at which RB-header equivocation has been detected.
    /// CIP-0164's "It has not detected any equivocating RB header for
    /// the same slot" voting condition consults this set via
    /// [`Self::is_equivocating_slot`].
    pub equivocating_rb_slots: BTreeSet<u64>,

    /// Strategy for picking peer(s) to fetch each block-range from.
    pub block_policy: Box<dyn BlockFetchPolicy + Send + Sync>,
    /// Live per-peer RTT lookup, consulted by `block_policy` at every
    /// fetch decision.
    pub rtt: Box<dyn PeerRtt + Send + Sync>,

    /// The full control signal applied by the BT tick each slot
    /// (`apply_control`). Honest by default; actuators read it instead of
    /// calling behaviour hooks.
    pub control: crate::behaviour::tree::control::ControlSignal,

    /// Highest producer tip (block number) any peer has reported via a
    /// ChainSync RollForward `Tip` — i.e. our estimate of the network tip,
    /// distinct from the sliding-window head in `peer_chains` (which tracks
    /// our sync frontier during catch-up). Used to classify whether a block
    /// is immutable (older than `tip - k`) for the EB-fetch trigger.
    pub highest_tip_block_no: u64,

    /// Highest block number of any peer *header* we have rolled forward — the
    /// accurate sync frontier. Unlike `highest_tip_block_no` (which tracks the
    /// wire `Tip.block_no`, reported as 0/Origin during a peer's early blocks),
    /// this is set from every rolled-forward `header_block_no`, so it reflects
    /// how far the network has actually progressed as seen by us. The forge
    /// gate (`is_caught_up`) uses this so we don't mint stale low blocks (0/1)
    /// during initial sync when the wire tip under-reports the real height.
    pub seen_header_frontier: u64,
}

impl PraosState {
    /// Construct a new state with the default fetch policy
    /// ([`LowestRttFirst`]) and a zero-RTT [`UniformRtt`] oracle.  Test
    /// setups and adapters that don't care about peer ranking can use
    /// this; production wrappers should follow up with
    /// [`PraosState::set_fetch_policy`] / [`PraosState::set_rtt`].
    pub fn new(node_id: String, security_param_k: u64) -> Self {
        Self::with_fetch(
            node_id,
            security_param_k,
            Box::new(LowestRttFirst),
            Box::new(UniformRtt(Duration::ZERO)),
        )
    }

    /// Construct a new state with explicit fetch routing handles.
    pub fn with_fetch(
        node_id: String,
        security_param_k: u64,
        block_policy: Box<dyn BlockFetchPolicy + Send + Sync>,
        rtt: Box<dyn PeerRtt + Send + Sync>,
    ) -> Self {
        Self {
            node_id,
            security_param_k,
            block_body_retention_blocks: None,
            chain_tree: ChainTree::new(),
            adopted_tip_hash: None,
            last_rollback_depth: None,
            cert_seen: BTreeMap::new(),
            cert_equivocations: Vec::new(),
            self_produced: BTreeSet::new(),
            block_cache: BTreeMap::new(),
            validated: BTreeSet::new(),
            peer_chains: BTreeMap::new(),
            orphan_cooldown: BTreeMap::new(),
            block_fetch_cooldown: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            bridge_cooldown: None,
            in_flight_validation: BTreeSet::new(),
            queued_validator_tip: None,
            last_validated_tip: None,
            last_validated_at: None,
            last_stuck_warning_at: None,
            better_tip_since: None,
            last_gap_warning_at: BTreeMap::new(),
            header_first_seen: BTreeMap::new(),
            header_tiebreak: BTreeMap::new(),
            max_tiebreak_slot_distance: None,
            authentic_headers: BTreeMap::new(),
            header_hashes_by_slot_issuer: BTreeMap::new(),
            equivocating_rb_slots: BTreeSet::new(),
            block_policy,
            rtt,
            control: crate::behaviour::tree::control::ControlSignal::default(),
            highest_tip_block_no: 0,
            seen_header_frontier: 0,
        }
    }

    /// Apply the per-slot [`ControlSignal`](crate::behaviour::tree::control::ControlSignal)
    /// produced by the BT tick, storing it for the actuators to read. Called
    /// once per slot by the I/O wrapper.
    pub fn apply_control(
        &mut self,
        control: &crate::behaviour::tree::control::ControlSignal,
        now: Instant,
    ) -> Vec<PraosEffect> {
        let previous_request = (
            self.control.praos.rb_blacklist_tip,
            self.control.praos.rb_blacklist_offset,
        );
        let previous_blacklist = self.chain_tree.get_blacklist().clone();
        self.control = control.clone();
        // Resolve the requested ancestor against the locally-visible chain.
        // Unknown tips, ancestry gaps, an out-of-range offset, and the honest
        // zero-tip default all resolve to an empty list and clear the blacklist.
        let tip = self.control.praos.rb_blacklist_tip;
        let offset = self.control.praos.rb_blacklist_offset;
        let ancestors = self
            .chain_tree
            .block_number(&tip)
            .map(|_| self.chain_tree.ancestors(tip));
        let blacklisted_hash = usize::try_from(offset)
            .ok()
            .and_then(|offset| ancestors.as_ref()?.get(offset).copied());
        let blacklisted: Vec<_> = blacklisted_hash.into_iter().collect();
        self.chain_tree.update_blacklist(&blacklisted);

        let request_changed = previous_request != (tip, offset);
        let blacklist_changed = &previous_blacklist != self.chain_tree.get_blacklist();
        if request_changed || blacklist_changed {
            match blacklisted_hash {
                Some(hash) => info!(
                    node_id = %self.node_id,
                    tip = %hex32(&tip),
                    offset,
                    blacklisted = %hex32(&hash),
                    "RB blacklist applied"
                ),
                None if tip != [0; 32] => warn!(
                    node_id = %self.node_id,
                    tip = %hex32(&tip),
                    offset,
                    tip_known = ancestors.is_some(),
                    visible_ancestors = ancestors.as_ref().map_or(0, Vec::len),
                    "RB blacklist request could not be resolved; blacklist cleared"
                ),
                None => info!(
                    node_id = %self.node_id,
                    "RB blacklist cleared"
                ),
            }
        }
        let mut fx = Vec::new();
        if blacklist_changed {
            // `update_blacklist` immediately changes the eligible tree tip, so
            // re-anchor the projected adopted/validator tip in the same state
            // transition. Callers dispatch the rollback before performing any
            // subsequent per-slot action (notably block production).
            self.evaluate_and_fetch_internal(now, &mut fx);
            if let Some(best) = self.chain_tree.best_tip_hash() {
                self.try_switch_and_execute_internal(best, &mut fx);
            }
        }
        fx
    }

    /// Replace the block-fetch policy.
    pub fn set_fetch_policy(&mut self, policy: Box<dyn BlockFetchPolicy + Send + Sync>) {
        self.block_policy = policy;
    }

    /// Set the tip-hot retention window (in blocks) for block bodies.
    /// `None` keeps bodies for the full `k` window. See
    /// [`PraosState::block_body_retention_blocks`].
    pub fn set_block_body_retention_blocks(&mut self, blocks: Option<u64>) {
        self.block_body_retention_blocks = blocks;
    }

    /// Replace the per-peer RTT oracle.
    pub fn set_rtt(&mut self, rtt: Box<dyn PeerRtt + Send + Sync>) {
        self.rtt = rtt;
    }

    // -- Queries ------------------------------------------------------------

    /// Cap per-peer chain fragments at `2 * k` headers.
    pub fn peer_chain_cap(&self) -> usize {
        (self.security_param_k as usize).saturating_mul(2).max(64)
    }

    /// Snapshot the sizes of every internal collection plus rough byte
    /// estimates for the equivocation maps (suspect #2 in the per-node
    /// memory-leak audit).  Used by adapters to emit per-slot telemetry
    /// and by `log_state_sizes` for the periodic info line.
    pub fn state_sizes(&self) -> PraosStateSizes {
        let peer_chain_total: usize = self.peer_chains.values().map(|c| c.len()).sum();
        let peer_chain_max: usize = self
            .peer_chains
            .values()
            .map(|c| c.len())
            .max()
            .unwrap_or(0);
        let issuer_key_count = self.header_hashes_by_slot_issuer.len();
        let issuer_hashes_total: usize = self
            .header_hashes_by_slot_issuer
            .values()
            .map(|s| s.len())
            .sum();
        // Rough byte estimate: outer BTreeMap entry ~ 100 bytes (key tuple
        // + tree overhead, amortized); each inner BTreeSet<[u8;32]> entry
        // ~ 80 bytes (32-byte hash + tree overhead).
        let equivocation_bytes_estimate = issuer_key_count * 100
            + issuer_hashes_total * 80
            + self.equivocating_rb_slots.len() * 56;
        PraosStateSizes {
            chain_tree: self.chain_tree.len(),
            block_cache: self.block_cache.len(),
            validated: self.validated.len(),
            in_flight: self.in_flight.len(),
            in_flight_validation: self.in_flight_validation.len(),
            self_produced: self.self_produced.len(),
            peer_chains: self.peer_chains.len(),
            peer_chain_total,
            peer_chain_max,
            header_first_seen: self.header_first_seen.len(),
            header_hashes_by_slot_issuer: issuer_key_count,
            issuer_hashes_total,
            equivocating_rb_slots: self.equivocating_rb_slots.len(),
            orphan_cooldown: self.orphan_cooldown.len(),
            block_fetch_cooldown: self.block_fetch_cooldown.len(),
            equivocation_bytes_estimate,
        }
    }

    /// Emit an `info!` line summarising the sizes of every internal
    /// collection.  Used by adapters to monitor memory growth — if any
    /// collection grows without bound across consecutive lines, that's
    /// the leak.
    pub fn log_state_sizes(&self) {
        let s = self.state_sizes();
        info!(
            node_id = %self.node_id,
            chain_tree = s.chain_tree,
            block_cache = s.block_cache,
            validated = s.validated,
            in_flight = s.in_flight,
            in_flight_validation = s.in_flight_validation,
            self_produced = s.self_produced,
            peer_chains = s.peer_chains,
            peer_chain_total = s.peer_chain_total,
            peer_chain_max = s.peer_chain_max,
            header_first_seen = s.header_first_seen,
            header_hashes_by_slot_issuer = s.header_hashes_by_slot_issuer,
            issuer_hashes_total = s.issuer_hashes_total,
            equivocating_rb_slots = s.equivocating_rb_slots,
            orphan_cooldown = s.orphan_cooldown,
            block_fetch_cooldown = s.block_fetch_cooldown,
            equivocation_bytes_estimate = s.equivocation_bytes_estimate,
            "praos state sizes"
        );
    }

    /// Hash of the currently adopted tip, if any.
    pub fn tip_hash(&self) -> Option<[u8; 32]> {
        self.adopted_tip_hash
    }

    /// Block number to assign to the next self-produced block.
    /// Takes `tip`: tip RB hash. If None, then it considers that there is no 
    /// adopted block.
    /// Default usage: `x.next_block_number_after(&x.tip_hash())`
    /// However, if for some reason tip is not available (e.g. EB is not existing),
    /// then the node may be forced to produce a fork, and the best tip available
    /// should be placed here.
    ///
    /// With no adopted real block (forging from genesis), the first block is
    /// number **0** — genesis is "before block 0", so its child is 0, matching
    /// the Cardano/ouroboros convention (a real node forges its genesis child as
    /// `BlockNo 0`). Numbering the genesis child 1 makes a real node reject our
    /// header chain with `UnexpectedBlockNo (BlockNo 0) (BlockNo 1)` and drop the
    /// connection, so our blocks never diffuse. Once we have adopted a real tip,
    /// the next block is `tip.block_no + 1`.
    ///
    /// Bootstrap semantics (verified against Cardano sources, not this codebase):
    /// **genesis is NOT a block** — the chain's Origin point has no block number
    /// ("The origin does not have block number 0, it has no block number"; "the
    /// genesis, which is not a block"), and the first *real* block has `BlockNo 0`
    /// (cardano-db-sync PR #435, IntersectMBO). Nodes do NOT each mint their own
    /// block 0 from the genesis config; block 0 is **forged by whichever pool wins
    /// the VRF slot-leader lottery** and then diffused and **adopted via chain
    /// selection** by everyone else (Ouroboros: only a slot's elected leader signs
    /// that slot's block). So a mixed-start devnet correctly has a fork race at
    /// height 0 — this node must run chain selection from Origin and adopt the
    /// canonical early chain, NOT bootstrap an independent genesis fork. Forging a
    /// block here is only legitimate when this node actually won the slot's VRF
    /// election; the number it gets still follows the rule above.
    /// Refs: cardano-db-sync PR #435; docs.cardano.org Ouroboros overview;
    /// ouroboros-consensus report (Origin/point + chain selection).
    pub fn next_block_number_after(&self, tip: &Option<[u8; 32]>) -> u64 {
        tip.and_then(|h| self.chain_tree.block_number(&h))
            .map_or(0, |bn| bn + 1)
    }

    /// `(point, block_no)` of the adopted tip, if any.  Used by the I/O
    /// wrapper to construct a wire-format `Tip`.
    pub fn local_tip(&self) -> Option<(Point, u64)> {
        self.chain_tree
            .best_tip()
            .map(|(point, block_no)| (point.clone(), block_no))
    }

    /// Production slot of the adopted RB tip, if any.  Feeds
    /// [`crate::leios::ChainTipContext::tip_rb_slot`] for the chain-
    /// progress prune in [`crate::leios::LeiosState::on_slot`].
    pub fn adopted_tip_rb_slot(&self) -> Option<u64> {
        let hash = self.adopted_tip_hash?;
        self.chain_tree.point(&hash).and_then(|p| match p {
            Point::Specific { slot, .. } => Some(*slot),
            Point::Origin => None,
        })
    }

    /// Hash of the adopted RB tip, if any.  Feeds
    /// [`crate::leios::ChainTipContext::tip_rb_hash`]: the announcing-RB
    /// key of the election for the tip's announced EB, and the
    /// `announcing_rb_hash` carried by votes the local node emits.
    pub fn adopted_tip_rb_hash(&self) -> Option<[u8; 32]> {
        self.adopted_tip_hash
    }

    /// Slot at which the adopted tip RB's header was first observed
    /// locally.  Falls back to the RB's own slot if the I/O wrapper
    /// never called [`PraosState::note_header_first_seen`] for this hash — that's a
    /// conservative best-case ("header can't have arrived before its
    /// own slot") and is what the CIP-0164 `LateRBHeader` voting
    /// predicate consults via the chain-tip context.
    pub fn adopted_tip_header_arrival_slot(&self) -> Option<u64> {
        let hash = self.adopted_tip_hash?;
        if let Some(slot) = self.header_first_seen.get(&hash) {
            return Some(*slot);
        }
        match self.chain_tree.point(&hash)? {
            Point::Specific { slot, .. } => Some(*slot),
            Point::Origin => None,
        }
    }

    /// EB hash announced by the adopted tip RB header, if any.  The
    /// I/O wrapper sets this when it parses a header into
    /// [`ParsedHeaderInfo`]; pre-Leios or opaque-header adoptions
    /// return `None`.
    pub fn adopted_tip_announced_eb(&self) -> Option<[u8; 32]> {
        self.block_cache
            .get(&self.adopted_tip_hash?)
            .and_then(|cb| cb.announced_eb_hash)
    }

    /// If the block at `point` carries a CIP-0164 cert for its
    /// parent's announced EB, return the parent RB's slot and the
    /// announced EB hash.  Used by the I/O wrapper to feed
    /// [`crate::leios::LeiosState::on_chain_endorsement`] on every
    /// successful block apply.
    pub fn parent_announced_eb_for_cert(&self, point: &Point) -> Option<(u64, [u8; 32])> {
        let hash = match point {
            Point::Specific { hash, .. } => *hash,
            Point::Origin => return None,
        };
        let cb = self.block_cache.get(&hash)?;
        if !cb.certified_eb {
            return None;
        }
        let parent_hash = cb.prev_hash?;
        let parent = self.block_cache.get(&parent_hash)?;
        let parent_eb_hash = parent.announced_eb_hash?;
        let parent_slot = match &parent.point {
            Point::Specific { slot, .. } => *slot,
            Point::Origin => return None,
        };
        Some((parent_slot, parent_eb_hash))
    }

    /// Record that this node first observed `header_hash` at slot
    /// `current_slot`.  Idempotent — only the first call for a given
    /// hash takes effect, so callers can invoke it from any path that
    /// surfaces a header (peer tip announcement, fetched body, self-
    /// produced) without coordinating among them.
    pub fn note_header_first_seen(&mut self, header_hash: [u8; 32], current_slot: u64) {
        self.header_first_seen
            .entry(header_hash)
            .or_insert(current_slot);
    }

    pub fn note_header_tiebreak(&mut self, header_hash: [u8; 32], header: &ParsedHeaderInfo) {
        if let Some(view) = header.tiebreak_view() {
            self.chain_tree.set_tiebreak(&header_hash, view.clone());
            self.header_tiebreak.insert(header_hash, view);
        }
    }

    fn tiebreak_view(&self, hash: &[u8; 32]) -> Option<&PraosTiebreakerView> {
        self.header_tiebreak
            .get(hash)
            .or_else(|| self.chain_tree.tiebreak(hash))
    }

    fn candidate_is_better(
        &self,
        a_bn: u64,
        a_hash: &[u8; 32],
        b_bn: u64,
        b_hash: &[u8; 32],
    ) -> bool {
        if a_bn != b_bn {
            return a_bn > b_bn;
        }
        match (self.tiebreak_view(a_hash), self.tiebreak_view(b_hash)) {
            (Some(a), Some(b)) => prefer_candidate(b, a, self.max_tiebreak_slot_distance),
            _ => false,
        }
    }

    fn compare_candidates(
        &self,
        a_bn: u64,
        a_hash: &[u8; 32],
        b_bn: u64,
        b_hash: &[u8; 32],
    ) -> Ordering {
        a_bn.cmp(&b_bn).then_with(|| {
            match (self.tiebreak_view(a_hash), self.tiebreak_view(b_hash)) {
                (Some(a), Some(b)) => compare_candidates(a, b),
                _ => Ordering::Equal,
            }
        })
    }

    /// Record the authentic ChainSync-wire header bytes for a block hash,
    /// from the announcement path where the wire bytes are still in hand.
    /// If the block is already cached its header is corrected in place;
    /// otherwise the bytes are stashed and used when the block is cached,
    /// so the header we re-serve downstream matches what we received.
    /// See [`PraosState::authentic_headers`].
    pub fn note_authentic_header(
        &mut self,
        header_hash: [u8; 32],
        block_no: u64,
        header_bytes: Vec<u8>,
    ) {
        // If the block is already cached, correct its header in place;
        // otherwise stash until the block is fetched.
        if let Some(cached) = self.block_cache.get_mut(&header_hash) {
            cached.header = header_bytes;
            return;
        }
        self.authentic_headers
            .entry(header_hash)
            .or_insert((block_no, header_bytes));
    }

    /// Record an observed RB header for equivocation detection.
    /// Called from every path that surfaces a parsed header
    /// (`on_block_received`, `register_self_produced`).  If `issuer`
    /// is empty, detection is skipped for this header (allows
    /// pre-issuer callers to no-op).  If a second distinct hash
    /// arrives for the same `(slot, issuer)`, the slot is added to
    /// [`Self::equivocating_rb_slots`] and CIP-0164 voters will
    /// abstain from voting on any EB associated with that slot.
    fn note_header_for_equivocation(&mut self, slot: u64, issuer: &[u8], header_hash: [u8; 32]) {
        if issuer.is_empty() {
            return;
        }
        let key = (slot, issuer.to_vec());
        let set = self.header_hashes_by_slot_issuer.entry(key).or_default();
        let was_new = set.insert(header_hash);
        if set.len() > 1 && was_new {
            self.equivocating_rb_slots.insert(slot);
            info!(
                node_id = %self.node_id,
                slot,
                hashes = set.len(),
                "RB-header equivocation detected"
            );
        }
    }

    /// True iff RB-header equivocation has been detected at `slot`.
    /// Surfaced to the Leios voting predicate through
    /// [`crate::leios::ChainTipContext::equivocating_slots`].
    pub fn is_equivocating_slot(&self, slot: u64) -> bool {
        self.equivocating_rb_slots.contains(&slot)
    }

    /// Snapshot the recent chain tree for UI display.
    ///
    /// `eb_manifest_count` resolves an announced-EB hash to the length
    /// of its tx-hash manifest (typically `LeiosState::eb_tx_hashes`
    /// lookup at the wrapper boundary). Returns `None` when the manifest
    /// hasn't been cached yet.
    pub fn chain_tree_snapshot(
        &self,
        eb_manifest_count: impl Fn(&[u8; 32]) -> Option<u32>,
    ) -> (Vec<ChainTreeEntry>, Option<u64>, Option<String>) {
        match self.adopted_tip_hash {
            Some(hash) => {
                let block_no = self.chain_tree.block_number(&hash);
                let entries = self
                    .chain_tree
                    .snapshot(hash, 10, block_no, eb_manifest_count);
                let tip_hash = Some(short_hash(&hash));
                (entries, block_no, tip_hash)
            }
            None => (Vec::new(), None, None),
        }
    }

    /// Stash the tx-count of an EB once its manifest is known locally.
    /// The I/O wrapper calls this from both the self-produce path and
    /// the LeiosFetch receive path.  The count is cached on the
    /// chain-tree node that announced the EB, so
    /// [`Self::chain_tree_snapshot`] can surface it after the wrapper's
    /// short-lived manifest cache has aged out.
    pub fn record_announced_eb_tx_count(&mut self, eb_hash: &[u8; 32], count: u32) {
        self.chain_tree.record_announced_eb_tx_count(eb_hash, count);
    }

    // -- Peer-event mutations (no effects) ----------------------------------

    /// Append a peer's announced header to its candidate chain.  The
    /// caller has already extracted the header's `block_no`, `slot`,
    /// `prev_hash`, and the announced `tip` from the wire types.
    #[allow(clippy::too_many_arguments)]
    pub fn record_peer_tip(
        &mut self,
        peer_id: PeerId,
        tip_point: Point,
        tip_block_no: u64,
        header_block_no: u64,
        header_hash: [u8; 32],
        header_slot: u64,
        header_prev_hash: Option<[u8; 32]>,
    ) {
        // Track the network tip (highest producer tip seen). During catch-up
        // the rolled-forward `header_block_no` is our sync frontier, but
        // `tip_block_no` is the producer's actual tip — needed to tell whether
        // a block is immutable (`tip - k`) for the EB-fetch trigger.
        self.highest_tip_block_no = self.highest_tip_block_no.max(tip_block_no);
        // Accurate sync frontier: every rolled-forward header counts, even when
        // the wire tip is Origin/0 (a peer's early blocks). Set before the
        // early-return below so block-0/1 headers still advance it.
        self.seen_header_frontier = self.seen_header_frontier.max(header_block_no);

        // The announced header may be an ancestor of `tip` while a peer
        // catches up.  Use whichever pair matches.
        let (hash, point) = if header_block_no == tip_block_no {
            match &tip_point {
                Point::Specific { hash, .. } => (*hash, tip_point.clone()),
                _ => return,
            }
        } else {
            (
                header_hash,
                Point::Specific {
                    hash: header_hash,
                    slot: header_slot,
                },
            )
        };
        let entry = PeerChainEntry {
            hash,
            point,
            block_no: header_block_no,
            prev_hash: header_prev_hash,
        };
        let cap = self.peer_chain_cap();
        let chain = self
            .peer_chains
            .entry(peer_id)
            .or_insert_with(|| PeerChain::new(cap));

        if let Some(earliest) = chain.find_earliest(&HashSet::from([hash])) {
            warn!("Tip returns back in chain: {}, at position {earliest}", hex_prefix(&hash));
        }

        // Detect non-contiguous ChainSync forwarding: the just-arrived
        // header should link to the previously-announced one's hash via
        // `prev_hash`.  When it doesn't, the upstream skipped one or more
        // blocks on this branch.  PeerChain doesn't enforce contiguity
        // (sliding-window cap means some divergence is expected at the
        // anchor edge), so we check explicitly here and only fire when
        // the previous entry is still in the window — that rules out
        // anchor-edge false positives.
        let gap_after_hash =
            chain
                .iter()
                .next_back()
                .and_then(|prev| match (entry.prev_hash, prev.hash) {
                    (Some(p), h) if p != h => Some((prev.hash, prev.block_no, prev.point.clone())),
                    _ => None,
                });

        chain.append(entry);

        if let Some((prev_hash, prev_block_no, prev_point)) = gap_after_hash {
            let now = Instant::now();
            let throttled = matches!(
                self.last_gap_warning_at.get(&peer_id),
                Some(last) if now.saturating_duration_since(*last) < GAP_WARNING_INTERVAL,
            );
            if !throttled {
                warn!(
                    node_id = %self.node_id,
                    %peer_id,
                    prev_block_no,
                    %prev_point,
                    prev_hash = %hex_prefix(&prev_hash),
                    new_block_no = header_block_no,
                    new_prev_hash_expected = %hex_prefix(&prev_hash),
                    new_prev_hash_actual = %hex_prefix_option(header_prev_hash.as_ref()),
                    gap_block_count = header_block_no.saturating_sub(prev_block_no).saturating_sub(1),
                    "ChainSync forwarded a non-contiguous header: upstream skipped one or more blocks between the last announced tip and this one"
                );
                self.last_gap_warning_at.insert(peer_id, now);
            }
        }
    }

    /// Store the ChainSync intersection as the peer chain's anchor.
    /// Record a peer's ChainSync intersection as its candidate-chain anchor.
    ///
    /// `block_no` is the anchor's height when the intersection is at the peer's
    /// reported tip (sync-at-tip), else `None`. On the *initial* intersection we
    /// insert the anchor as a `ChainStart` root and — for sync-at-tip, when we
    /// know its height and have no adopted chain yet — adopt it directly. That
    /// makes a cold-start producer sit at the real tip immediately: forward
    /// blocks extend the anchor in one step, and any peer that intersects us at
    /// genesis (a shorter chain) is simply not selected. Without this, the
    /// bodyless anchor can't be extended (`try_switch_to` wants its body), so
    /// the node back-fills from genesis until the `k`-bounded anchor-trust
    /// fallback rescues it — during which a forged block gets a stale height.
    ///
    /// `FakeLedger` is stateless, so adopting a body-less anchor needs no ledger
    /// seed; `execute_switch_internal`'s later `ValidatorRollback` to it is a
    /// harmless head update.
    pub fn record_peer_intersection(
        &mut self,
        peer_id: PeerId,
        point: Point,
        initial: bool,
        block_no: Option<u64>,
    ) {
        let cap = self.peer_chain_cap();
        self.peer_chains
            .entry(peer_id)
            .or_insert_with(|| PeerChain::new(cap))
            .set_anchor(point.clone());

        if initial {
            if let (Some(hash), Some(slot)) = (point.get_hash(), point.get_slot()) {
                self.chain_tree
                    .insert_chain_start(hash, point, slot, block_no.unwrap_or(0));
                // Sync-at-tip cold start: adopt the tip anchor as a trusted
                // root so we forge on the real tip from boot.
                if block_no.is_some()
                    && self.adopted_tip_hash.is_none()
                    && !self.chain_tree.is_blacklisted(hash)
                {
                    self.adopted_tip_hash = Some(hash);
                }
            }
        }
    }

    /// Truncate a peer's candidate chain on a rollback.
    pub fn record_peer_rollback(&mut self, peer_id: PeerId, point: &Point) {
        if let Some(chain) = self.peer_chains.get_mut(&peer_id) {
            chain.rollback_to(point);
        }
    }

    /// Drop a peer's candidate chain on disconnect.  Also clears any
    /// orphan cooldown entry for that peer.
    pub fn record_peer_disconnected(&mut self, peer_id: PeerId) {
        self.peer_chains.remove(&peer_id);
        self.orphan_cooldown.remove(&peer_id);
        self.last_gap_warning_at.remove(&peer_id);
    }

    // -- High-level event handlers (effect-emitting) ------------------------

    /// A peer announced a new tip.  Records it and runs chain selection.
    #[allow(clippy::too_many_arguments)]
    pub fn on_tip_advanced(
        &mut self,
        peer_id: PeerId,
        tip_point: Point,
        tip_block_no: u64,
        header_block_no: u64,
        header_hash: [u8; 32],
        header_slot: u64,
        header_prev_hash: Option<[u8; 32]>,
        header_issuer: &[u8],
        now: Instant,
    ) -> Vec<PraosEffect> {
        // CIP-0164 RB-header equivocation: detect as soon as a second
        // distinct header hash arrives at the same `(slot, issuer)` via
        // the ChainSync announce path, without waiting for the body
        // fetch.  Without this, an adversary that advertises divergent
        // headers to disjoint peer subsets can prevent detection for
        // any peer that follows only one variant's body.
        self.note_header_for_equivocation(header_slot, header_issuer, header_hash);
        self.record_peer_tip(
            peer_id,
            tip_point,
            tip_block_no,
            header_block_no,
            header_hash,
            header_slot,
            header_prev_hash,
        );
        let mut fx = Vec::new();
        self.evaluate_and_fetch_internal(now, &mut fx);
        fx
    }

    /// A fetched block arrived.  Caches it and tries a fork switch
    /// targeting this specific block.  `fallback_header_bytes` is the
    /// header the wrapper reconstructed from the body; it is used unless an
    /// authentic wire header was recorded for this hash.  `parsed_header`
    /// is `Some` when the wrapper parsed the header into block-no / slot /
    /// prev-hash; `None` for opaque headers.
    #[allow(clippy::too_many_arguments)]
    pub fn on_block_received(
        &mut self,
        point: Point,
        fallback_header_bytes: Vec<u8>,
        body_bytes: Vec<u8>,
        parsed_header: Option<ParsedHeaderInfo>,
        parsed_body: ParsedBodyInfo,
    ) -> (Vec<PraosEffect>, Vec<EbKey>) {
        let mut fx = Vec::new();
        let hash = match &point {
            Point::Specific { hash, .. } => *hash,
            _ => {
                return (fx, Vec::new());
            }
        };
        // Dedup.
        if self.block_cache.contains_key(&hash)
            || self.validated.contains(&hash)
            || self.in_flight_validation.contains(&hash)
        {
            return (fx, Vec::new());
        }
        let header_was_parsed = parsed_header.is_some();

        let header = parsed_header.unwrap_or_else(|| ParsedHeaderInfo {
            block_number: self.chain_tree.block_number(&hash).unwrap_or(0),
            slot: match &point {
                Point::Specific { slot, .. } => *slot,
                _ => 0,
            },
            prev_hash: self.chain_tree.prev_hash(&hash),
            announced_eb_hash: None,
            announced_eb_size: None,
            certified_eb: false,
            issuer: Vec::new(),
            vrf_output: None,
            opcert_issue_no: None,
        });

        // CIP-0164 certification is signalled two ways: the RB header's
        // `certified_eb` bit, or an `eb_certificate` in the block body. The
        // Leios dev-relay (their bug, 2026-06) leaves the header bit unset but
        // still includes the body certificate — either a real cert or the
        // `array(0)` "pending" placeholder. Treat the body slot as
        // authoritative too, so certification is reflected in the chain tree
        // (UI `*`) and fed to on-chain EB endorsement tracking
        // (`parent_announced_eb_for_cert`).
        let certified_eb = header.certified_eb
            || parsed_body.eb_certificate.is_some()
            || parsed_body.eb_certificate_pending;
        // CIP-0164 RB-header equivocation tracking — must run on
        // every distinct header observed (before any dedup that
        // would short-circuit the path).  Honored across both
        // peer-received and self-produced headers; a node that
        // self-produces two headers at the same slot equivocates too.
        self.note_header_for_equivocation(header.slot, &header.issuer, hash);
        // Insert into chain_tree only when we have a real block_no
        // (parsed header) or, for opaque headers, when fallback metadata
        // is non-default.  Inserting block_number=0 confuses pruning.
        if header_was_parsed || header.block_number > 0 {
            self.note_header_tiebreak(hash, &header);
            self.chain_tree.insert_with_tiebreak(
                hash,
                point.clone(),
                header.block_number,
                header.slot,
                header.prev_hash,
                parsed_body.tx_count,
                header.announced_eb_hash,
                certified_eb,
                header.tiebreak_view(),
            );
        }
        let body_bytes_len = body_bytes.len();
        // Prefer the authentic wire header (announcement path) over the
        // body-reconstructed bytes, consuming it now that we cache the block.
        let header_bytes = self
            .authentic_headers
            .remove(&hash)
            .map(|(_, bytes)| bytes)
            .unwrap_or(fallback_header_bytes);
        self.block_cache.insert(
            hash,
            CachedBlock {
                point: point.clone(),
                block_no: header.block_number,
                prev_hash: header.prev_hash,
                header: header_bytes,
                body: body_bytes,
                announced_eb_hash: header.announced_eb_hash,
                certified_eb,
            },
        );

        let mut lx = Vec::new();
        // TODO: remaining certification variant (eb_certificate_pending)
        if let Some(cert) = &parsed_body.eb_certificate {
            lx.push(EbKey {
                slot: cert.eb_slot,
                hash: cert.eb_hash,
            });
            self.note_cert_for_equivocation(cert.eb_slot, cert.eb_hash);
        }
        else if header.certified_eb {
            if let Some(prev_hash) = &header.prev_hash {
                if let Some(announced_eb_key) = self.chain_tree.announced_eb_key_by(prev_hash) {
                    lx.push(announced_eb_key);
                }
                else {
                    tracing::error!("Point: {point}, has certified_eb but prev={} has no announced_eb", hex_prefix(prev_hash));
                }
            }
            else {
                tracing::error!("Point: {point}, has certified_eb but prev_hash is absent");
            }
        }

        // The block-receive line carries enough of the cached block's
        // shape for an operator to read off the producer's body-path
        // decision: `body_bytes` and `tx_count` describe the inline
        // portion; `eb_announced` / `eb_announced_bytes` describe the
        // fresh-EB portion; `eb_certified` is the CIP-0164 header bit.
        // `eb_announced_bytes` cross-references the LeiosNotify gossip
        // log so the two streams pair by hash and size.
        info!(
            node_id = %self.node_id,
            %point,
            block_hash = %hex32(&hash),
            block_no = header.block_number,
            body_bytes = body_bytes_len,
            body_field_count = parsed_body.field_count,
            tx_count = parsed_body.tx_count,
            body_cert_eb_slot = ?parsed_body.eb_certificate.as_ref().map(|c| c.eb_slot),
            body_cert_eb_hash = %parsed_body
                .eb_certificate
                .as_ref()
                .map(|c| hex32(&c.eb_hash))
                .unwrap_or_else(|| "none".to_string()),
            body_cert_pending = parsed_body.eb_certificate_pending,
            body_peras_pending = parsed_body.peras_cert_pending,
            eb_announced = %header.announced_eb_hash
                .as_ref()
                .map(hex32)
                .unwrap_or_else(|| "none".to_string()),
            eb_announced_bytes = header.announced_eb_size.unwrap_or(0),
            eb_certified = certified_eb,
            "block received and cached"
        );
        // CIP-0164: fetch announced EBs (not gossiped over LeiosNotify during
        // historical sync, so the RB chain is the only trigger). WHEN to fetch
        // depends on chain region, because an EB can be announced and then
        // dropped (never certified) — and a dropped EB has no historical use:
        //   - Volatile region (within k of the network tip): fetch on
        //     ANNOUNCEMENT — we can't yet tell which EBs will be certified, so
        //     fetch every one.
        //   - Immutable region (older than tip-k): fetch on CERTIFICATION only
        //     — skip announced-but-dropped EBs. The certificate for an EB rides
        //     in the *next* RB, so we fetch when a block certifies its parent's
        //     announced EB.
        // The decision is keyed on the *announcer's* region; a block can both
        // announce its own EB and certify its parent's, so these are two
        // independent checks. The EB point is (announcing-RB-slot, hash).
        // `on_block_received` dedups re-delivery, and in_flight/cache dedup the
        // fetch, so an EB is fetched at most once.
        let immutable_max_bn = self
            .highest_tip_block_no
            .saturating_sub(self.security_param_k);
        // (1) Volatile announcer: fetch this block's own announced EB now.
        if let Some(eb_hash) = header.announced_eb_hash {
            if header.block_number > immutable_max_bn {
                self.push_eb_fetch(
                    Point::Specific {
                        slot: header.slot,
                        hash: eb_hash,
                    },
                    &mut fx,
                );
            }
        }
        // (2) Certifier: this block certifies an EB; fetch it if the announcer
        //     (the parent RB) is immutable. Prefer the decoded body
        //     certificate's (slot, hash) — authoritative and needs no parent
        //     lookup, so it's robust to out-of-order body delivery (certifier
        //     received before announcer). Fall back to resolving via the
        //     parent's announced EB for the `array(0)` "pending" placeholder
        //     cert, which carries no hash (still needs the parent cached).
        let cert_eb = parsed_body
            .eb_certificate
            .as_ref()
            .map(|c| (c.eb_slot, c.eb_hash))
            .or_else(|| self.parent_announced_eb_for_cert(&point));
        if let Some((eb_slot, eb_hash)) = cert_eb {
            let announcer_bn = header.block_number.saturating_sub(1);
            if announcer_bn <= immutable_max_bn {
                self.push_eb_fetch(
                    Point::Specific {
                        slot: eb_slot,
                        hash: eb_hash,
                    },
                    &mut fx,
                );
            }
        }
        self.try_switch_and_execute_internal(hash, &mut fx);
        (fx, lx)
    }

    /// A `BlockFetch` failed for the requested range.  Drop the
    /// in-flight markers, put the responsible peer on cooldown, and
    /// re-run chain selection — which now has fresh information ("this
    /// peer just failed for this range") and lets the fetch policy
    /// pick a different candidate.  Without the cooldown, `select_chain`
    /// reaches the same `WaitingForBlocks { peer_id }` decision and
    /// re-fetches the same range from the same peer in microseconds.
    pub fn on_block_fetch_failed(
        &mut self,
        peer_id: PeerId,
        from: &Point,
        to: &Point,
        now: Instant,
    ) -> Vec<PraosEffect> {
        // Clear the whole failed range, not just its endpoints: blocks are
        // now tracked in flight individually, so drop every in-flight marker
        // whose slot falls within [from, to] so re-selection can refetch the
        // entire range from a different peer.
        let slot_of = |p: &Point| match p {
            Point::Specific { slot, .. } => Some(*slot),
            Point::Origin => None,
        };
        if let (Some(from_slot), Some(to_slot)) = (slot_of(from), slot_of(to)) {
            self.in_flight.retain(|p, _| match slot_of(p) {
                Some(s) => s < from_slot || s > to_slot,
                None => true,
            });
        } else {
            self.in_flight.remove(from);
            self.in_flight.remove(to);
        }
        self.block_fetch_cooldown
            .insert(peer_id, now + BLOCK_FETCH_COOLDOWN);
        debug!(
            node_id = %self.node_id,
            %peer_id, %from, %to,
            "block fetch failed; cooling peer and re-evaluating"
        );
        let mut fx = Vec::new();
        self.evaluate_and_fetch_internal(now, &mut fx);
        fx
    }

    /// A peer rolled its chain back; truncate its fragment and re-run
    /// chain selection.
    pub fn on_peer_rolled_back(
        &mut self,
        peer_id: PeerId,
        point: &Point,
        now: Instant,
    ) -> Vec<PraosEffect> {
        self.record_peer_rollback(peer_id, point);
        info!(
            node_id = %self.node_id,
            %peer_id,
            to = %point,
            "peer chain rolled back"
        );
        let mut fx = Vec::new();
        self.evaluate_and_fetch_internal(now, &mut fx);
        fx
    }

    /// A peer disconnected; drop its fragment and re-run selection in
    /// case its absence frees up a different peer.
    pub fn on_peer_disconnected(&mut self, peer_id: PeerId, now: Instant) -> Vec<PraosEffect> {
        self.record_peer_disconnected(peer_id);
        let mut fx = Vec::new();
        self.evaluate_and_fetch_internal(now, &mut fx);
        fx
    }

    // -- Self-production ----------------------------------------------------

    /// Register a block we produced ourselves.  Caches it, hands it to
    /// the validator, and runs a fork-switch attempt.
    #[allow(clippy::too_many_arguments)]
    pub fn register_self_produced(
        &mut self,
        point: Point,
        header_bytes: Vec<u8>,
        body_bytes: Vec<u8>,
        parsed_header: Option<ParsedHeaderInfo>,
        tx_count: u32,
    ) -> Vec<PraosEffect> {
        let mut fx = Vec::new();
        self.self_produced.insert(point.clone());
        let hash = match &point {
            Point::Specific { hash, .. } => *hash,
            _ => return fx,
        };
        match parsed_header {
            Some(info) => {
                // CIP-0164 equivocation tracking — a producer that
                // self-produces multiple headers at the same slot
                // equivocates against itself.  Tracker is honest
                // about that, so honest voters abstain even on
                // their own conflicting EBs.
                self.note_header_for_equivocation(info.slot, &info.issuer, hash);
                self.note_header_tiebreak(hash, &info);
                self.chain_tree.insert_with_tiebreak(
                    hash,
                    point.clone(),
                    info.block_number,
                    info.slot,
                    info.prev_hash,
                    tx_count,
                    info.announced_eb_hash,
                    info.certified_eb,
                    info.tiebreak_view(),
                );
                self.block_cache.entry(hash).or_insert(CachedBlock {
                    point: point.clone(),
                    block_no: info.block_number,
                    prev_hash: info.prev_hash,
                    header: header_bytes,
                    body: body_bytes.clone(),
                    announced_eb_hash: info.announced_eb_hash,
                    certified_eb: info.certified_eb,
                });
                self.submit_for_validation_internal(point, body_bytes, info.prev_hash, &mut fx);
                self.try_switch_and_execute_internal(hash, &mut fx);
            }
            None => {
                // Opaque header — submit body to validator, skip
                // chain_tree insertion.
                self.submit_for_validation_internal(point, body_bytes, None, &mut fx);
            }
        }
        fx
    }

    // -- Validation outcomes ------------------------------------------------

    /// Validator reported a successful Apply. Publish a still-eligible block
    /// to the chain store, update last-validated tip, prune below k, and re-run
    /// chain selection. An Apply already queued before a blacklist update may
    /// still complete, but its tainted block must not escape to ChainSync.
    pub fn on_block_applied(&mut self, point: Point, now: Instant) -> Vec<PraosEffect> {
        let mut fx = Vec::new();
        let hash = match &point {
            Point::Specific { hash, .. } => *hash,
            _ => return fx,
        };
        self.in_flight.remove(&point);
        self.in_flight_validation.remove(&hash);
        let cached = match self.block_cache.get(&hash) {
            Some(cb) => cb,
            None => {
                warn!(
                    node_id = %self.node_id,
                    %point,
                    "applied outcome for block not in cache — ignoring"
                );
                return fx;
            }
        };
        self.validated.insert(hash);
        self.last_validated_tip = Some(hash);
        self.last_validated_at = Some(now);
        // We made progress — re-arm the stuck timer. If a peer is still
        // ahead, the next evaluation restarts the clock from now.
        self.better_tip_since = None;
        if self.chain_tree.is_blacklisted(hash) {
            info!(
                node_id = %self.node_id,
                %point,
                "block validated after its branch was blacklisted; suppressing chain-store publication"
            );
        } else {
            info!(
                node_id = %self.node_id,
                %point,
                "block validated, publishing to chain store"
            );
            fx.push(PraosEffect::InjectBlock {
                point: cached.point.clone(),
                header: cached.header.clone(),
                body: cached.body.clone(),
                block_no: cached.block_no,
            });
        }
        // Prune old state. Chain structure (`chain_tree`) and pending
        // announced headers (`authentic_headers`) are kept for the full `k`
        // window — needed to evaluate and anchor a reorg up to security depth.
        // Block *bodies* are the expensive part and are only needed to serve
        // slightly-behind peers or to replay a fork switch — so they get a
        // (configurable) tighter tip-hot window, well below `k`. The bodies'
        // bookkeeping maps (`validated`, `header_first_seen`) track the body
        // window, not `k`: they're only useful while the body is held.
        // Anything dropped from `block_cache` is re-fetched on demand: it
        // also leaves `validated`, so the "held" check in `leading_missing_run`
        // reports it missing (→ `WaitingForBlocks` → `BlockFetch`) and the
        // dedup in `on_block_received` accepts the re-fetched copy.
        if let Some(adopted) = self.adopted_tip_hash {
            if let Some(bn) = self.chain_tree.block_number(&adopted) {
                // Chain structure + pending announced headers: pruned at `k`.
                if bn > self.security_param_k {
                    let min = bn - self.security_param_k;
                    self.chain_tree.prune_below(min);
                    // Pending headers (announced, not yet fetched) live here
                    // until consumed on cache; drop any whose block fell
                    // below the k window so they can't accumulate.
                    self.authentic_headers.retain(|_, (bn, _)| *bn >= min);
                    self.header_tiebreak.retain(|h, _| {
                        self.chain_tree.block_number(h).is_some() || self.authentic_headers.contains_key(h)
                    });
                }
                // Bodies (and their `validated` / `header_first_seen`
                // bookkeeping): pruned at the tighter tip-hot window when set,
                // otherwise at `k` (archive / full-history default). The window
                // is clamped to `k` so a `Some(w)` with `w >= k` is inert —
                // bodies never outlive the k-pruned chain structure, which
                // would otherwise strand `validated` / `header_first_seen`
                // entries for blocks whose `chain_tree` node is already gone.
                let body_window = self
                    .block_body_retention_blocks
                    .map_or(self.security_param_k, |w| w.min(self.security_param_k));
                let body_min = (bn > body_window).then(|| bn - body_window);
                if let Some(body_min) = body_min {
                    self.block_cache.retain(|_, cb| cb.block_no >= body_min);
                    self.validated.retain(|h| self.block_cache.contains_key(h));
                    self.header_first_seen
                        .retain(|h, _| self.block_cache.contains_key(h));
                }
            }
        }
        // Bound the slot-keyed equivocation-tracking maps. They are keyed by
        // slot and only meaningfully consulted for recent slots: RB-header
        // equivocation is detected at header arrival (near-real-time), and
        // `equivocating_rb_slots` is read by CIP-0164 voting only within the
        // pipeline window. Without a prune they grow one entry per
        // (slot, issuer) ever observed. Retain the last `k` slots — orders of
        // magnitude beyond any voting / header-arrival horizon, so detection
        // and voting are unaffected — measured against the applied tip's slot.
        if let Point::Specific { slot, .. } = &point {
            let slot_cutoff = slot.saturating_sub(self.security_param_k);
            if slot_cutoff > 0 {
                self.header_hashes_by_slot_issuer
                    .retain(|(s, _), _| *s >= slot_cutoff);
                self.equivocating_rb_slots.retain(|s| *s >= slot_cutoff);
            }
        }
        // Try switching to chain_tree's best tip, then evaluate peers.
        if let Some(best) = self.chain_tree.best_tip_hash() {
            self.try_switch_and_execute_internal(best, &mut fx);
        }
        self.evaluate_and_fetch_internal(now, &mut fx);
        fx
    }

    /// Validator reported an Apply failure.  Rewind the queue
    /// projection so the next submission realigns with the ledger.
    pub fn on_block_apply_failed(&mut self, point: Point, error: String) {
        let hash = match &point {
            Point::Specific { hash, .. } => *hash,
            _ => return,
        };
        self.in_flight.remove(&point);
        self.in_flight_validation.remove(&hash);
        warn!(
            node_id = %self.node_id,
            %point,
            %error,
            "ledger apply failed; rewinding to last validated tip"
        );
        self.queued_validator_tip = self.last_validated_tip;
        self.adopted_tip_hash = self.last_validated_tip;
        self.validated.remove(&hash);
    }

    /// Validator reported a successful Rollback.  Mirror it in the
    /// chain store.
    pub fn on_block_rolled_back(&mut self, target: Point) -> Vec<PraosEffect> {
        let mut fx = Vec::new();
        if target == Point::Origin {
            self.last_validated_tip = None;
            info!(
                node_id = %self.node_id,
                "ledger rolled back to Origin, clearing chain store"
            );
            fx.push(PraosEffect::InjectRollback {
                target: Point::Origin,
            });
            return fx;
        }
        let hash = match &target {
            Point::Specific { hash, .. } => *hash,
            _ => return fx,
        };
        self.last_validated_tip = Some(hash);
        info!(
            node_id = %self.node_id,
            %target,
            "ledger rolled back, rolling chain store"
        );
        fx.push(PraosEffect::InjectRollback { target });
        fx
    }

    /// Take (consume) the depth of the most recent adopted rollback, if one
    /// occurred since the last call. Net-node reads this right after processing
    /// a `RolledBack` outcome to stamp the depth onto the telemetry event.
    pub fn take_last_rollback_depth(&mut self) -> Option<u64> {
        self.last_rollback_depth.take()
    }

    /// Take (consume) the EB slots at which certificate equivocation was detected
    /// since the last call. Net-node drains this after processing received blocks
    /// to emit `CertEquivocationDetected` for the `certificate_equivocation`
    /// safety sensor.
    pub fn take_cert_equivocations(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.cert_equivocations)
    }

    /// Node-side certificate-equivocation detection (CIP-0164 safety). Records
    /// the first cert hash seen per election `eb_slot`; a later cert for the same
    /// slot with a DIFFERENT `eb_hash` means two conflicting certificates exist
    /// for one election — the highest-severity safety breach (only possible with
    /// adversarial committee weight ≥ 2·τ−1 = 0.5). Detections accumulate in
    /// `cert_equivocations` for the caller to drain. Bounds `cert_seen` to
    /// [`CERT_SEEN_CAP`], dropping the oldest elections.
    fn note_cert_for_equivocation(&mut self, eb_slot: u64, eb_hash: [u8; 32]) {
        match self.cert_seen.get(&eb_slot) {
            Some(prev) if *prev != eb_hash => {
                tracing::error!(
                    node_id = %self.node_id,
                    eb_slot,
                    first = %hex32(prev),
                    second = %hex32(&eb_hash),
                    "CERTIFICATE EQUIVOCATION: two conflicting certs for one election"
                );
                // Report each equivocating slot at most once per drain window —
                // several conflicting certs for one slot must not spam the
                // downstream certificate_equivocation safety sensor.
                if !self.cert_equivocations.contains(&eb_slot) {
                    self.cert_equivocations.push(eb_slot);
                }
            }
            Some(_) => {} // duplicate of the same cert — not equivocation
            None => {
                self.cert_seen.insert(eb_slot, eb_hash);
                while self.cert_seen.len() > CERT_SEEN_CAP {
                    if let Some((&oldest, _)) = self.cert_seen.iter().next() {
                        self.cert_seen.remove(&oldest);
                    } else {
                        break;
                    }
                }
            }
        }
    }

    /// Deliberately roll the *own* adopted chain back by `depth` blocks
    /// and re-anchor at that ancestor, abandoning the suffix, so the next
    /// block produced forks from there.  Emits `InjectRollback` so the
    /// served chain store mirrors it — downstream followers then see a
    /// `RollBackward(depth)` + `RollForward(fork)`.
    ///
    /// This is a deliberate self-reorg trigger (the `DeepReorg`
    /// behaviour); it is *not* part of honest consensus.  No-op if there
    /// is no adopted tip or the chain is shorter than `depth`.
    pub fn force_rollback(&mut self, depth: u64) -> Vec<PraosEffect> {
        let mut fx = Vec::new();
        if depth == 0 {
            return fx;
        }
        let tip = match self.adopted_tip_hash {
            Some(h) => h,
            None => return fx,
        };
        // ancestors() yields [tip, parent, grandparent, …]; index `depth`
        // is the block `depth` steps back.
        let ancestors = self.chain_tree.ancestors(tip);
        let target_hash = match ancestors.get(depth as usize) {
            Some(h) => *h,
            None => return fx, // chain too short to roll back this far
        };
        let target = match self.chain_tree.point(&target_hash) {
            Some(p) => p.clone(),
            None => return fx,
        };
        let target_bn = self.chain_tree.block_number(&target_hash).unwrap_or(0);

        // Re-anchor every chain-state pointer at the target.
        self.adopted_tip_hash = Some(target_hash);
        self.last_validated_tip = Some(target_hash);
        self.queued_validator_tip = Some(target_hash);
        // Drop the abandoned suffix so it can't be re-selected as best tip.
        self.chain_tree.remove_above(target_bn);
        // Evict the suffix from the cache too.  The dedup at the top of
        // `on_block_received` short-circuits when a hash is already in
        // `block_cache` / `validated` / `in_flight_validation`, so a peer
        // re-offering an abandoned block after the reorg would be silently
        // dropped — `chain_tree` would never re-acquire it and the node
        // would be pinned on its dead fork.  Mirror the k-prune retention
        // pattern in `on_block_applied`, opposite direction.
        self.block_cache.retain(|_, cb| cb.block_no <= target_bn);
        self.validated.retain(|h| self.block_cache.contains_key(h));
        self.in_flight_validation
            .retain(|h| self.block_cache.contains_key(h));
        self.header_first_seen
            .retain(|h, _| self.block_cache.contains_key(h));

        // A deliberate self-reorg of exactly `depth` blocks (ancestors.get(depth)
        // succeeded, so the chain was long enough). Record it for the sensor.
        self.last_rollback_depth = Some(depth);
        info!(
            node_id = %self.node_id,
            %target,
            depth,
            "force rollback: self-reorg, abandoning chain suffix"
        );
        fx.push(PraosEffect::InjectRollback { target });
        fx
    }

    // -- Periodic retry -----------------------------------------------------

    /// Periodic slot-driven retry: evict stale in-flight fetches and
    /// re-run chain selection.  Bridges chain_tree gaps when needed.
    pub fn retry_select_chain(&mut self, now: Instant) -> Vec<PraosEffect> {
        let mut fx = Vec::new();
        let before = self.in_flight.len();
        self.evict_stale_in_flight(now);
        let evicted = before - self.in_flight.len();

        if let Some(best) = self.chain_tree.best_tip_hash() {
            self.try_switch_and_execute_internal(best, &mut fx);
        }
        if evicted > 0 || !self.in_flight.is_empty() {
            self.evaluate_and_fetch_internal(now, &mut fx);
        }
        // Bridge a chain_tree gap between best_tip and adopted, if any.
        if let Some(best) = self.chain_tree.best_tip_hash() {
            if let Err(Some(gap_point)) = self.try_switch_to(best) {
                let tip = self.chain_tree.best_tip().unwrap();
                let adopted_tip = hex_prefix_option(self.adopted_tip_hash.as_ref());
                tracing::info!("Bridging gap between {gap_point}..{}/{}; adopted tip hash {adopted_tip}",
                    tip.0, tip.1
                );

                // Only bridge when we have a real lower-bound block: a
                // range anchored at Origin is rejected (and reset) by a
                // standard Cardano server, so we cannot bridge a gap
                // with no adopted tip to anchor against.
                let from = self
                    .adopted_tip_hash
                    .and_then(|h| self.chain_tree.point(&h).cloned());
                let from_slot = match from.as_ref() {
                    Some(Point::Specific { slot, .. }) => *slot,
                    _ => 0,
                };
                let to_slot = match &gap_point {
                    Point::Specific { slot, .. } => *slot,
                    _ => 0,
                };
                if let Some(from) = from {
                    tracing::info!("Bridging gap from {from}...");

                    // Rate-limit the bridge: skip if we recently bridged from
                    // this same adopted tip.  An advancing best_tip changes
                    // `gap_point` every tick and defeats the in-flight dedup,
                    // so without this the whole range re-fetches continuously.
                    let bridge_cooling = matches!(
                        &self.bridge_cooldown,
                        Some((cooled_from, until)) if *cooled_from == from && now < *until
                    );
                    if to_slot > from_slot
                        && !self.in_flight.contains_key(&gap_point)
                        && !bridge_cooling
                    {
                        let peers = self.choose_block_fetch_peers(&gap_point, None);
                        info!(
                            node_id = %self.node_id,
                            %from,
                            to = %gap_point,
                            peer_count = peers.len(),
                            "retry: fetching gap to bridge chain_tree"
                        );
                        self.in_flight.insert(gap_point.clone(), now);
                        self.bridge_cooldown = Some((from.clone(), now + BRIDGE_COOLDOWN));
                        fx.push(PraosEffect::FetchBlockRange {
                            from,
                            to: gap_point,
                            peers,
                        });
                    }
                }
            }
        }
        self.maybe_emit_stuck_warning(now);
        fx
    }

    /// Synthesised once-per-minute WARN that surfaces a wedged-chain
    /// diagnosis without forcing an operator to grep across the per-event
    /// INFO traffic.  Fires when:
    ///
    /// - we've validated at least one block (otherwise we're still
    ///   booting, not stuck),
    /// - some peer announces a strictly-better tip than the one we've
    ///   adopted (otherwise there's nothing to be stuck on), *and that tip
    ///   has stayed available and unadopted* for [`STUCK_THRESHOLD`] or
    ///   longer, and
    /// - the throttle ([`STUCK_WARNING_INTERVAL`]) has elapsed since the
    ///   last emission.
    ///
    /// The "stuck for" clock runs from [`Self::better_tip_since`] — set the
    /// first time a better tip is seen unadopted, cleared on every apply
    /// (progress) and whenever no peer is ahead.  Measuring from there
    /// rather than from `last_validated_at` is deliberate: at low block
    /// rates the gap between blocks is exponentially distributed and
    /// routinely exceeds the threshold, so a time-since-validation trigger
    /// cries wolf on every long *production* gap (there was simply no block
    /// to adopt).  A better tip that sits unadopted while we make no
    /// progress is the real wedge signal.
    ///
    /// The diagnostic also counts how many entries in that peer's announced
    /// replay carry a `prev_hash` we don't have locally (neither in
    /// `chain_tree` nor in `block_cache`) — a nonzero count means the peer's
    /// chain has parents we never received (gappy forwarding); a zero count
    /// with a persistent warning points instead at a fetch/selection stall
    /// for a tip whose ancestry we do hold.
    fn maybe_emit_stuck_warning(&mut self, now: Instant) {
        if self.last_validated_at.is_none() {
            return;
        }
        let our_block_no = self
            .adopted_tip_hash
            .and_then(|h| self.chain_tree.block_number(&h))
            .unwrap_or(0);
        // Pick the peer with the highest announced tip strictly above ours
        // (ties broken by PeerId for a stable choice) and gather its
        // diagnostics as owned values, releasing the `peer_chains` borrow
        // before we touch `better_tip_since`.
        //
        // "Unreachable" means we have no record of the parent anywhere in
        // our local view — the whole `chain_tree` (every fork we've heard
        // of, not just adopted ancestry) plus `block_cache` (fetched bodies
        // not yet in the tree).  Restricting to adopted ancestors would
        // false-positive whenever the peer forks off a branch we hold but
        // haven't adopted.
        let diag = {
            let best = self
                .peer_chains
                .iter()
                .filter_map(|(pid, chain)| {
                    chain.iter().next_back().map(|e| (*pid, e.block_no, chain))
                })
                .filter(|(_, bn, _)| *bn > our_block_no)
                .max_by_key(|(pid, bn, _)| (*bn, *pid));
            best.map(|(peer_id, peer_tip_block_no, peer_chain)| {
                let unreachable_parents = peer_chain
                    .iter()
                    .filter(|e| match e.prev_hash {
                        Some(p) => {
                            self.chain_tree.block_number(&p).is_none()
                                && !self.block_cache.contains_key(&p)
                        }
                        None => false,
                    })
                    .count();
                (
                    peer_id,
                    peer_tip_block_no,
                    unreachable_parents,
                    peer_chain.iter().count(),
                )
            })
        };
        let (peer_id, peer_tip_block_no, unreachable_parents, peer_chain_len) = match diag {
            Some(d) => d,
            None => {
                // No peer is ahead of us: we're at the tip of everything we
                // know, not stuck.  Re-arm the clock.
                self.better_tip_since = None;
                return;
            }
        };
        // A strictly-better tip is available.  Start (or continue) the clock;
        // it's reset on every apply, so this measures "behind AND making no
        // progress", which a normal production gap never sustains.
        let since = *self.better_tip_since.get_or_insert(now);
        let stuck_for = now.saturating_duration_since(since);
        if stuck_for < STUCK_THRESHOLD {
            return;
        }
        if let Some(last) = self.last_stuck_warning_at {
            if now.saturating_duration_since(last) < STUCK_WARNING_INTERVAL {
                return;
            }
        }
        warn!(
            node_id = %self.node_id,
            stuck_secs = stuck_for.as_secs(),
            adopted_tip_block_no = our_block_no,
            %peer_id,
            peer_tip_block_no,
            unreachable_parent_hashes = unreachable_parents,
            peer_chain_len,
            "chain stuck: a strictly-better tip has stayed available but unadopted while we made no progress (not just waiting on block production)"
        );
        self.last_stuck_warning_at = Some(now);
    }

    // -- Pure algorithm queries (also used by tests) ------------------------

    /// Walk backward from `start_hash` following `prev_hash` links,
    /// using `chain_tree` first and falling back to `block_cache` when
    /// a block is cached but not yet in chain_tree.
    /// `self.origin_hash` is used, when we know that blocks before this hash (previous blocks)
    /// are not available -- intended usage is syncing from the middle of chain
    /// (sync_method = Tip or hash)
    pub fn walk_ancestors_hybrid(&self, start_hash: [u8; 32]) -> HybridWalk {
        let mut chain = vec![start_hash];
        let mut current = start_hash;
        let reached_origin;
        loop {
            let parent_opt = if self.chain_tree.is_chain_origin(&current) {
                reached_origin = Some(OriginKind::ChainOrigin);
                break;
            } else if self.chain_tree.block_number(&current).is_some() {
                self.chain_tree.prev_hash(&current)
            } else if let Some(cached) = self.block_cache.get(&current) {
                cached.prev_hash
            } else {
                reached_origin = None;
                break;
            };

            match parent_opt {
                None => {
                    reached_origin = Some(OriginKind::Genesis);
                    break;
                }
                Some(parent) => {
                    if self.chain_tree.is_chain_origin(&parent) {
                        reached_origin = Some(OriginKind::ChainOrigin);
                        chain.push(parent);
                        break;
                    }

                    let in_tree = self.chain_tree.block_number(&parent).is_some();
                    let in_cache = self.block_cache.contains_key(&parent);
                    if !in_tree && !in_cache {
                        reached_origin = None;
                        break;
                    }
                    chain.push(parent);
                    current = parent;
                }
            }
        }
        HybridWalk {
            chain,
            reached_origin,
        }
    }

    /// The leading contiguous run of not-yet-held blocks in an ordered
    /// (ancestor→tip) replay: skip any already-held prefix, take missing
    /// blocks until the first held block, then stop.
    ///
    /// `BlockFetch` returns the whole `[from..to]` span inclusive, so a fetch
    /// range that spans already-held blocks re-streams them. When a peer's
    /// missing set is sparse — which happens under multi-peer sync, where
    /// blocks arrive out of order and leave scattered gaps — a flat
    /// `[first_missing..last_missing]` range re-fetches every held block in the
    /// gaps, an order-of-magnitude bandwidth amplification that stalls deep
    /// catch-up. Restricting each fetch to the leading gap-free run keeps every
    /// issued range tight; the remaining runs are fetched on subsequent ticks,
    /// and as blocks arrive in order the run grows contiguous (matching the
    /// efficient single-peer case).
    fn leading_missing_run(&self, replay: &[(Point, [u8; 32])]) -> Vec<Point> {
        let mut run = Vec::new();
        let mut started = false;
        for (p, h) in replay {
            let held = self.validated.contains(h) || self.block_cache.contains_key(h);
            if held {
                if started {
                    break; // end of the leading missing run
                }
            } else {
                started = true;
                run.push(p.clone());
            }
        }
        run
    }

    /// One pass of Haskell-aligned chain selection.  Pure: does not
    /// mutate state.  Tests call this directly to assert classification.
    pub fn select_chain_once_impl(&self, skip: &HashSet<PeerId>) -> SelectionDecision {
        // A block in the adopted chain may have been blacklisted *after* we
        // adopted it, invalidating the tip and every heir above the
        // blacklisted block. The effective adopted tip is the deepest
        // ancestor of the adopted tip that is still clean (neither
        // blacklisted nor an heir of a blacklisted block); it — not the raw
        // adopted tip — is the baseline chain selection must compare against
        // and the point we minimally roll back to. `ancestors` yields
        // `[tip, parent, …]`, so the first non-blacklisted entry is the
        // highest clean block. `None` means the whole adopted chain (down to
        // its root in the tree) is tainted.
        let effective_adopted: Option<[u8; 32]> = self.adopted_tip_hash.and_then(|tip| {
            self.chain_tree
                .ancestors(tip)
                .into_iter()
                .find(|h| !self.chain_tree.is_blacklisted(*h))
        });

        let (adopted_hash, adopted_bn, adopted_set) = match effective_adopted {
            Some(h) => (h, self.chain_tree.block_number(&h).unwrap_or(0), true),
            None => ([0u8; 32], 0, false),
        };

        // True when a newly-blacklisted ancestor forces us to abandon part
        // (or all) of the adopted chain, even if no peer has a better one.
        if self.adopted_tip_hash.is_some() && effective_adopted != self.adopted_tip_hash {
            return SelectionDecision::RollbackTainted {
                ancestor: adopted_hash,
                tip_block_no: adopted_bn,
            };
        }

        let best = self
            .peer_chains
            .iter()
            .filter(|(peer_id, _)| !skip.contains(peer_id))
            .filter_map(|(peer_id, chain)| {
                // A ChainSync fragment need not contain the exact blacklisted
                // block (its anchor/oldest parent may already be above it).
                // Propagate taint through the fragment's prev links so heirs
                // cannot be selected merely because the direct hash is absent.
                let mut tainted = self.chain_tree.get_blacklist().clone();
                for entry in chain.iter() {
                    let parent_tainted = entry.prev_hash.is_some_and(|parent| {
                        tainted.contains(&parent) || self.chain_tree.is_blacklisted(parent)
                    });
                    if parent_tainted || self.chain_tree.is_blacklisted(entry.hash) {
                        tainted.insert(entry.hash);
                    }
                }
                let chain = chain.trim_by_blacklist(&tainted);
                let tip = chain.tip()?.clone();
                if !adopted_set || self.candidate_is_better(tip.block_no, &tip.hash, adopted_bn, &adopted_hash)
                {
                    Some((*peer_id, chain, tip))
                } else {
                    None
                }
            })
            .max_by(|a, b| {
                self.compare_candidates(a.2.block_no, &a.2.hash, b.2.block_no, &b.2.hash)
            });

        let Some((peer_id, candidate, candidate_tip)) = best else {
            return SelectionDecision::NoBetterChain;
        };

        let adopted_ancestors: HashSet<[u8; 32]> = effective_adopted
            .map(|h| self.chain_tree.ancestors(h).into_iter().collect())
            .unwrap_or_default();

        let mut replay_rev: Vec<&PeerChainEntry> = Vec::new();
        let mut ancestor: Option<[u8; 32]> = None;
        for entry in candidate.iter().rev() {
            if adopted_ancestors.contains(&entry.hash) {
                ancestor = Some(entry.hash);
                break;
            }
            replay_rev.push(entry);
        }
        if ancestor.is_none() {
            if let Some(oldest) = candidate.iter().next() {
                match oldest.prev_hash {
                    None => {
                        // Candidate's oldest entry claims genesis as its
                        // parent.  Genesis is a universal common ancestor —
                        // every valid chain descends from it — so accept it
                        // here regardless of whether we have an adopted tip.
                        // Without this, a fork that diverges all the way
                        // back at block 1 produces a permanent
                        // OrphanCandidate verdict and the two sides never
                    // reconcile when the Praos comparison picks a winner.
                        ancestor = Some([0u8; 32]);
                    }
                    Some(parent) => {
                        // Two paths to accept the parent as ancestor:
                        // either it's already in the adopted chain's
                        // ancestry, or we have no adopted chain (fresh
                        // node) so any parent is acceptable.
                        if adopted_ancestors.contains(&parent) || !adopted_set {
                            ancestor = Some(parent);
                        }
                    }
                }
            }
        }
        if ancestor.is_none() {
            if let Some(anchor) = candidate.anchor() {
                if anchor.hash == [0u8; 32] && !adopted_set {
                    ancestor = Some([0u8; 32]);
                } else if adopted_ancestors.contains(&anchor.hash) {
                    ancestor = Some(anchor.hash);
                }
            }
        }
        // Final fallback: trust the ChainSync intersection anchor as the
        // common ancestor even when it isn't in `adopted_ancestors`.  This
        // is the multi-peer reconnect-handover case: after reconnecting to
        // a peer on a divergent fork, our per-peer fragment is too short to
        // reach the fork point and `adopted_ancestors` may be truncated by
        // pruning — but `find_intersection` already probed back to genesis,
        // so its anchor is authoritative.  Bound the switch by k (Praos
        // finality): a reorg deeper than the security parameter would roll
        // back settled blocks, so it is refused (the peer is left
        // unresolved → OrphanCandidate → cooldown, no spin).
        //
        // Restricted to a *real block we hold* (not Origin): a switch that
        // shares only genesis needs a full re-sync from block 1, which the
        // range-fetch path can't anchor at Origin — that is out of scope
        // here and not the round-robin-backend case (those share real
        // history at the fork point).
        if ancestor.is_none() {
            if let Some(anchor) = candidate.anchor() {
                if anchor.hash != [0u8; 32] {
                    if let Some(anchor_bn) = self.chain_tree.block_number(&anchor.hash) {
                        let reorg_depth = adopted_bn.saturating_sub(anchor_bn);
                        if reorg_depth <= self.security_param_k {
                            info!(
                                node_id = %self.node_id,
                                %peer_id,
                                reorg_depth,
                                "select_chain: trusting intersection anchor as common ancestor (reorg within k)"
                            );
                            ancestor = Some(anchor.hash);
                        } else {
                            info!(
                                node_id = %self.node_id,
                                %peer_id,
                                reorg_depth,
                                k = self.security_param_k,
                                "select_chain: refusing reorg deeper than k (settled blocks); skipping peer"
                            );
                        }
                    }
                }
            }
        }
        let ancestor = match ancestor {
            Some(a) => a,
            None => {
                let hex_tail = short_hash;
                let hex_tail_opt = |h: &Option<[u8; 32]>| {
                    h.as_ref().map(hex_tail).unwrap_or_else(|| "<none>".into())
                };
                let oldest = candidate.iter().next();
                let newest = candidate.iter().next_back();
                let oldest_prev_in_ancestors = oldest
                    .and_then(|e| e.prev_hash)
                    .map(|p| adopted_ancestors.contains(&p))
                    .unwrap_or(false);
                info!(
                    node_id = %self.node_id,
                    %peer_id,
                    peer_tip_block_no = candidate_tip.block_no,
                    adopted_block_no = adopted_bn,
                    adopted_hash = hex_tail(&adopted_hash),
                    peer_chain_len = candidate.len(),
                    adopted_ancestors_len = adopted_ancestors.len(),
                    oldest_block_no = oldest.map(|e| e.block_no),
                    oldest_hash = oldest.map(|e| hex_tail(&e.hash)),
                    oldest_prev_hash = hex_tail_opt(&oldest.and_then(|e| e.prev_hash)),
                    oldest_prev_in_ancestors,
                    newest_block_no = newest.map(|e| e.block_no),
                    newest_hash = newest.map(|e| hex_tail(&e.hash)),
                    newest_prev_hash = hex_tail_opt(&newest.and_then(|e| e.prev_hash)),
                    "select_chain: orphan — no common ancestor found"
                );
                return SelectionDecision::OrphanCandidate {
                    peer_id,
                    tip_block_no: candidate_tip.block_no,
                };
            }
        };

        let replay: Vec<(Point, [u8; 32])> = replay_rev
            .into_iter()
            .rev()
            .map(|e| (e.point.clone(), e.hash))
            .collect();

        let missing: Vec<Point> = self.leading_missing_run(&replay);

        let anchor_point = candidate.anchor().and_then(|a| {
            let oldest_prev = candidate.iter().next().and_then(|e| e.prev_hash);
            if a.hash == ancestor && oldest_prev != Some(ancestor) {
                Some(a.point.clone())
            } else {
                None
            }
        });

        if missing.is_empty() {
            let replay_hashes: Vec<[u8; 32]> = replay.iter().map(|(_, h)| *h).collect();
            if let Some(&last_hash) = replay_hashes.last() {
                let walk_result = self.walk_ancestors_hybrid(last_hash);
                let walk: HashSet<[u8; 32]> = walk_result.chain.iter().copied().collect();
                let all_on_chain = replay_hashes.iter().all(|h| walk.contains(h));
                if !all_on_chain {
                    debug!(
                        node_id = %self.node_id,
                        %peer_id,
                        tip_block_no = candidate_tip.block_no,
                        replay_len = replay_hashes.len(),
                        "select_chain: non-contiguous replay (mixed forks); skipping peer"
                    );
                    return SelectionDecision::OrphanCandidate {
                        peer_id,
                        tip_block_no: candidate_tip.block_no,
                    };
                }
                let reaches_ancestor = if ancestor == [0u8; 32] {
                    walk_result.reached_origin.is_some()
                } else {
                    walk.contains(&ancestor)
                };
                if !reaches_ancestor {
                    info!(
                        node_id = %self.node_id,
                        %peer_id,
                        tip_block_no = candidate_tip.block_no,
                        ancestor = %short_hash(&ancestor),
                        "select_chain: fork mismatch (replay doesn't reach ancestor); skipping peer"
                    );
                    return SelectionDecision::OrphanCandidate {
                        peer_id,
                        tip_block_no: candidate_tip.block_no,
                    };
                }
            }
            SelectionDecision::Switched {
                peer_id,
                ancestor,
                replay: replay_hashes,
                tip_block_no: candidate_tip.block_no,
            }
        } else {
            SelectionDecision::WaitingForBlocks {
                peer_id,
                ancestor,
                anchor_point,
                missing,
                tip_block_no: candidate_tip.block_no,
            }
        }
    }

    pub fn select_chain_once(&self, skip: &HashSet<PeerId>) -> SelectionDecision {
        let decision = self.select_chain_once_impl(skip);
        info!("select_chain_once: {decision}");
        decision
    }

    /// Try to switch to a specific block as chain tip.  Walks back
    /// through chain_tree from `tip_hash` to `adopted_tip` and returns
    /// the contiguous prefix of cached blocks as a replay sequence.
    #[allow(clippy::type_complexity)]
    pub fn try_switch_to(
        &self,
        tip_hash: [u8; 32],
    ) -> Result<([u8; 32], Vec<[u8; 32]>), Option<Point>> {
        let adopted = self.adopted_tip_hash.unwrap_or([0u8; 32]);
        if tip_hash == adopted {
            return Err(None);
        }
        // `try_switch_to` is also entered from the cached chain-tree best-tip
        // path, independently of peer-chain trimming. Never replay a branch
        // containing a blacklisted block.
        if self.chain_tree.is_blacklisted(tip_hash) {
            return Err(None);
        }
        let tip_bn = match self.chain_tree.block_number(&tip_hash) {
            Some(bn) => bn,
            None => return Err(None),
        };
        let adopted_bn = self
            .adopted_tip_hash
            .and_then(|h| self.chain_tree.block_number(&h))
            .unwrap_or(0);
        if self.adopted_tip_hash.is_some() && !self.candidate_is_better(tip_bn, &tip_hash, adopted_bn, &adopted) {
            return Err(None);
        }
        let walk = self.chain_tree.ancestors(tip_hash);
        let adopted_ancestors: HashSet<[u8; 32]> = self
            .adopted_tip_hash
            .map(|h| self.chain_tree.ancestors(h).into_iter().collect())
            .unwrap_or_default();
        let ancestor_pos = walk
            .iter()
            .position(|h| *h == adopted || adopted_ancestors.contains(h));
        let ancestor_pos = match ancestor_pos {
            Some(p) => p,
            None if self.adopted_tip_hash.is_none() => match walk.last() {
                Some(h) if self.chain_tree.prev_hash(h).is_none() => walk.len(),
                _ => {
                    let gap_hash = walk.last().copied();
                    let gap_point = gap_hash.and_then(|h| self.chain_tree.point(&h).cloned());
                    return Err(gap_point);
                }
            },
            None => {
                let gap_hash = walk.last().copied();
                let gap_point = gap_hash.and_then(|h| self.chain_tree.point(&h).cloned());
                return Err(gap_point);
            }
        };
        let ancestor = if ancestor_pos < walk.len() {
            walk[ancestor_pos]
        } else {
            [0u8; 32]
        };
        let replay: Vec<[u8; 32]> = walk[..ancestor_pos].iter().rev().copied().collect();
        if replay.is_empty() {
            return Err(None);
        }
        let prefix: Vec<[u8; 32]> = replay
            .into_iter()
            .take_while(|h| {
                !self.in_flight_validation.contains(h)
                    && (self.validated.contains(h) || self.block_cache.contains_key(h))
            })
            .collect();
        if prefix.is_empty() {
            return Err(None);
        }
        Ok((ancestor, prefix))
    }

    // -- Internal effect-emitting helpers -----------------------------------

    fn evict_stale_in_flight(&mut self, now: Instant) {
        self.in_flight
            .retain(|_, started| now.duration_since(*started) < IN_FLIGHT_TTL);
    }

    fn evaluate_and_fetch_internal(&mut self, now: Instant, fx: &mut Vec<PraosEffect>) {
        let mut skip: HashSet<PeerId> = self
            .orphan_cooldown
            .iter()
            .filter(|(_, until)| **until > now)
            .map(|(p, _)| *p)
            .collect();
        self.orphan_cooldown.retain(|_, until| *until > now);
        // Peers that recently failed a fetch are excluded too — gives
        // the fetch policy room to pick someone else.
        for (p, until) in &self.block_fetch_cooldown {
            if *until > now {
                skip.insert(*p);
            }
        }
        self.block_fetch_cooldown.retain(|_, until| *until > now);

        loop {
            match self.select_chain_once(&skip) {
                SelectionDecision::NoBetterChain => return,
                SelectionDecision::RollbackTainted {
                    ancestor,
                    tip_block_no,
                } => {
                    info!(
                        node_id = %self.node_id,
                        tip_block_no,
                        ancestor = %short_hash(&ancestor),
                        "select_chain: rolling back blacklist-tainted adopted chain to the deepest clean ancestor"
                    );
                    // Minimal rollback: drop the tainted suffix with an empty
                    // replay — no blocks are re-applied, we just re-anchor at
                    // the clean ancestor (or Origin when `ancestor` is zero).
                    let before = self.adopted_tip_hash;
                    self.execute_switch_internal(ancestor, Vec::new(), fx);
                    if self.adopted_tip_hash == before {
                        return; // rollback did not take effect; don't spin
                    }
                    continue;
                }
                SelectionDecision::OrphanCandidate {
                    peer_id,
                    tip_block_no,
                } => {
                    if let Some(chain) = self.peer_chains.get_mut(&peer_id) {
                        chain.clear_entries();
                    }
                    let already_cooling = self.orphan_cooldown.contains_key(&peer_id);
                    self.orphan_cooldown.insert(peer_id, now + ORPHAN_COOLDOWN);
                    skip.insert(peer_id);
                    if !already_cooling {
                        info!(
                            node_id = %self.node_id,
                            %peer_id,
                            tip_block_no,
                            "select_chain: orphan, clearing entries and requesting re-intersection"
                        );
                        fx.push(PraosEffect::ReIntersect { peer_id });
                    }
                    continue;
                }
                SelectionDecision::Switched {
                    peer_id,
                    ancestor,
                    replay,
                    tip_block_no,
                } => {
                    info!(
                        node_id = %self.node_id,
                        %peer_id,
                        tip_block_no,
                        replay_len = replay.len(),
                        ancestor = %short_hash(&ancestor),
                        "select_chain: fork switch"
                    );
                    self.execute_switch_internal(ancestor, replay, fx);
                    return;
                }
                SelectionDecision::WaitingForBlocks {
                    peer_id,
                    ancestor,
                    anchor_point,
                    missing,
                    tip_block_no,
                    ..
                } => {
                    debug!(
                        node_id = %self.node_id,
                        %peer_id,
                        tip_block_no,
                        missing_len = missing.len(),
                        has_anchor_gap = anchor_point.is_some(),
                        ancestor = %short_hash(&ancestor),
                        "select_chain: fetching missing blocks"
                    );
                    let now2 = now;
                    self.issue_fetch_internal(missing, anchor_point, Some(peer_id), now2, fx);
                    return;
                }
            }
        }
    }

    fn try_switch_and_execute_internal(
        &mut self,
        tip_hash: [u8; 32],
        fx: &mut Vec<PraosEffect>,
    ) -> bool {
        if let Ok((ancestor, replay)) = self.try_switch_to(tip_hash) {
            info!(
                node_id = %self.node_id,
                replay_len = replay.len(),
                ancestor = %short_hash(&ancestor),
                "chain selection: switching to stored blocks"
            );
            self.execute_switch_internal(ancestor, replay, fx);
            true
        } else {
            false
        }
    }

    fn execute_switch_internal(
        &mut self,
        ancestor: [u8; 32],
        replay: Vec<[u8; 32]>,
        fx: &mut Vec<PraosEffect>,
    ) {
        let needs_rollback = ancestor != [0u8; 32] || self.adopted_tip_hash.is_some();
        if needs_rollback && self.queued_validator_tip != Some(ancestor) {
            // Capture the rollback depth BEFORE re-anchoring adopted_tip_hash:
            // old height minus the ancestor's height. Feeds the
            // bounded_rollback_violation safety sensor via take_last_rollback_depth.
            let old_bn = self
                .adopted_tip_hash
                .and_then(|h| self.chain_tree.block_number(&h))
                .unwrap_or(0);
            if ancestor == [0u8; 32] {
                self.last_rollback_depth = Some(old_bn);
                fx.push(PraosEffect::ValidatorRollback {
                    target: Point::Origin,
                });
                self.queued_validator_tip = None;
                self.adopted_tip_hash = None;
            } else {
                let ancestor_point = match self.chain_tree.point(&ancestor) {
                    Some(p) => p.clone(),
                    None => {
                        warn!(
                            node_id = %self.node_id,
                            ancestor = %short_hash(&ancestor),
                            "select_chain: ancestor point not in chain_tree; aborting switch"
                        );
                        return;
                    }
                };
                let ancestor_bn = self.chain_tree.block_number(&ancestor).unwrap_or(old_bn);
                self.last_rollback_depth = Some(old_bn.saturating_sub(ancestor_bn));
                fx.push(PraosEffect::ValidatorRollback {
                    target: ancestor_point,
                });
                self.queued_validator_tip = Some(ancestor);
                self.adopted_tip_hash = Some(ancestor);
            }
        }
        for hash in replay {
            let (point, body, prev_hash) = match self.block_cache.get(&hash) {
                Some(cb) => (cb.point.clone(), cb.body.clone(), cb.prev_hash),
                None => {
                    warn!(
                        node_id = %self.node_id,
                        hash = %short_hash(&hash),
                        "select_chain: replay block not in cache; aborting switch"
                    );
                    return;
                }
            };
            self.submit_for_validation_internal(point, body, prev_hash, fx);
        }
    }

    fn submit_for_validation_internal(
        &mut self,
        point: Point,
        body: Vec<u8>,
        prev_hash: Option<[u8; 32]>,
        fx: &mut Vec<PraosEffect>,
    ) {
        let new_hash = match &point {
            Point::Specific { hash, .. } => *hash,
            _ => return,
        };
        if self.chain_tree.is_blacklisted(new_hash) {
            info!(
                node_id = %self.node_id,
                %point,
                "not submitting block for validation because its branch is blacklisted"
            );
            return;
        }
        if prev_hash != self.queued_validator_tip {
            if let Some(parent_hash) = prev_hash {
                if let Some(parent_point) = self.chain_tree.point(&parent_hash).cloned() {
                    fx.push(PraosEffect::ValidatorRollback {
                        target: parent_point,
                    });
                    self.queued_validator_tip = Some(parent_hash);
                } else {
                    debug!(
                        node_id = %self.node_id,
                        parent = %short_hash(&parent_hash),
                        queued_tip = self
                            .queued_validator_tip
                            .as_ref()
                            .map(short_hash)
                            .as_deref()
                            .unwrap_or("<none>"),
                        block = format!("{}", point),
                        "parent not in chain_tree — skipping rollback"
                    );
                }
            }
        }
        let self_produced = self.self_produced.contains(&point);
        fx.push(PraosEffect::ValidatorApply {
            point: point.clone(),
            body,
            prev_hash,
            self_produced,
        });
        self.queued_validator_tip = Some(new_hash);
        self.adopted_tip_hash = Some(new_hash);
        self.in_flight_validation.insert(new_hash);
    }

    fn issue_fetch_internal(
        &mut self,
        missing: Vec<Point>,
        anchor_point: Option<Point>,
        peer_id: Option<PeerId>,
        now: Instant,
        fx: &mut Vec<PraosEffect>,
    ) {
        if missing.is_empty() {
            return;
        }
        self.evict_stale_in_flight(now);

        // Only fetch blocks that aren't already part of an outstanding
        // request.  `in_flight` is keyed per block — every block we ask
        // for is recorded below and removed as it arrives (see
        // `on_block_received`) — so filtering here collapses the request
        // to the *frontier* gap.  Without it, every ChainSync roll-forward
        // re-issues a range from the anchor to the new tip, re-fetching the
        // whole not-yet-validated backlog; during deep catch-up (a follower
        // thousands of blocks behind a live peer) that amplifies block
        // traffic super-linearly.
        // Fetch the first contiguous in-flight-free run: skip any leading
        // in-flight blocks, then take until the next in-flight block (issue
        // #34). A plain `.filter()` would drop in-flight blocks from the
        // *middle* of the run, leaving a gap that the issued `[from..to]` range
        // spans — so BlockFetch re-streams the in-flight block. Skipping a
        // leading in-flight prefix is safe (those blocks sit below `from`, not
        // inside the range); only a middle gap causes over-fetch. The remainder
        // beyond the next in-flight block follows on a later tick.
        let to_fetch: Vec<Point> = missing
            .iter()
            .skip_while(|p| self.in_flight.contains_key(p))
            .take_while(|p| !self.in_flight.contains_key(p))
            .cloned()
            .collect();
        if to_fetch.is_empty() {
            return;
        }

        // The BlockFetch range lower bound must be a real block point.
        // A standard Cardano server rejects — and resets the bearer on —
        // a range anchored at Origin, since genesis carries no block.
        // Use the supplied anchor only when the frontier still begins at
        // the oldest missing block (no in-flight prefix was filtered off);
        // otherwise start at the first block we actually still need so the
        // range doesn't overlap an outstanding request.
        let frontier_is_oldest = to_fetch.first() == missing.first();
        let from = match anchor_point {
            Some(p) if frontier_is_oldest && !matches!(p, Point::Origin) => p,
            _ => to_fetch.first().unwrap().clone(),
        };
        let to = to_fetch.last().unwrap().clone();

        // Record every block in the issued range as in flight so later
        // roll-forwards skip it until it arrives or its marker goes stale.
        for p in &to_fetch {
            self.in_flight.insert(p.clone(), now);
        }
        let peers = self.choose_block_fetch_peers(&to, peer_id);
        debug!(
            node_id = %self.node_id,
            %from,
            %to,
            fetch_len = to_fetch.len(),
            peer_count = peers.len(),
            "fetching missing chain blocks"
        );
        fx.push(PraosEffect::FetchBlockRange { from, to, peers });
    }

    /// Resolve the candidate peer set for a Praos block fetch and run
    /// it through the configured [`BlockFetchPolicy`].
    ///
    /// `hint` is the peer whose chain selection drove us to this fetch
    /// — if its peer-chain still references the target point, it stays
    /// in the candidate pool; otherwise the candidate set is the union
    /// of every peer whose announced chain contains `point`.  The
    /// policy then picks one or more from that pool.
    fn choose_block_fetch_peers(&self, point: &Point, hint: Option<PeerId>) -> Vec<PeerId> {
        let mut candidates: Vec<PeerId> = self
            .peer_chains
            .iter()
            .filter(|(_, chain)| chain.iter().any(|e| e.point == *point))
            .map(|(p, _)| *p)
            .collect();
        // If the hint isn't already in the candidate set (the
        // triggering peer's chain may not extend to `point`), include
        // it as a fallback.
        if let Some(h) = hint {
            if !candidates.contains(&h) {
                candidates.push(h);
            }
        }
        self.block_policy
            .pick(point, &candidates, self.rtt.as_ref())
    }

    /// Push a `FetchAnnouncedEb` for `eb_point`, picking the fetch peer(s) by
    /// RTT across connected upstreams (any of which is on this chain). No-op if
    /// no peer is connected.
    pub fn push_eb_fetch(&self, eb_point: Point, fx: &mut Vec<PraosEffect>) {
        let candidates: Vec<PeerId> = self.peer_chains.keys().copied().collect();
        let peers = self
            .block_policy
            .pick(&eb_point, &candidates, self.rtt.as_ref());
        if !peers.is_empty() {
            fx.push(PraosEffect::FetchAnnouncedEb { eb_point, peers });
        }
    }
}

/// Encode a 32-byte hash as a 64-char lowercase hex string with one
/// allocation.  Used on the per-block log path; avoids the per-byte
/// `format!` allocations the naive `iter().map(format!).collect()`
/// pattern incurs.
fn hex32(h: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(64);
    for b in h {
        let _ = write!(s, "{b:02x}");
    }
    s
}

// ---------------------------------------------------------------------------
// Logical header info passed in by the I/O wrapper
// ---------------------------------------------------------------------------

/// Header metadata extracted from a wire-format header by the I/O
/// wrapper.  This crate never parses headers itself.
#[derive(Debug, Clone, Default)]
pub struct ParsedHeaderInfo {
    pub block_number: u64,
    pub slot: u64,
    pub prev_hash: Option<[u8; 32]>,
    /// EB hash this header announces, if any (CIP-0164 Leios extension).
    pub announced_eb_hash: Option<[u8; 32]>,
    /// Byte size of the announced EB as declared in the header
    /// (CIP-0164 Leios extension: the `eb_size` field on the
    /// `announced_eb` tuple).  `None` when `announced_eb_hash` is
    /// `None`.  Useful as operator telemetry to compare against
    /// `rb_body_max_bytes` and confirm the producer overflowed
    /// correctly.
    pub announced_eb_size: Option<u32>,
    /// CIP-0164 Leios extension: whether this RB certifies the parent
    /// RB's announced EB.  The EB being certified is the parent's
    /// `announced_eb_hash`; chain context (`parent_announced_eb`)
    /// resolves the hash at apply time.
    pub certified_eb: bool,
    /// Producer identity (issuer verification key in real Cardano;
    /// `NodeId` bytes in sim).  Used for CIP-0164 RB-header
    /// equivocation detection: two distinct header hashes with the
    /// same `(slot, issuer)` tuple are an equivocation, and honest
    /// voters must abstain from voting on any EB associated with
    /// that slot.  Empty bytes disable detection for this header
    /// (preserves behavior for callers that haven't populated it).
    pub issuer: Vec<u8>,
    /// Certified, unified VRF output and operational certificate issue number.
    /// Both must be present to compare equal-height chains.
    pub vrf_output: Option<[u8; 64]>,
    pub opcert_issue_no: Option<u64>,
}

impl ParsedHeaderInfo {
    pub fn tiebreak_view(&self) -> Option<PraosTiebreakerView> {
        Some(PraosTiebreakerView {
            slot: self.slot,
            issuer: (!self.issuer.is_empty()).then(|| self.issuer.clone())?,
            issue_no: self.opcert_issue_no?,
            vrf_output: self.vrf_output?,
        })
    }
}

// ---------------------------------------------------------------------------
// Logical body info passed in by the I/O wrapper
// ---------------------------------------------------------------------------

/// Body metadata extracted from a wire-format Praos `merged_block` by
/// the I/O wrapper.  `Default::default()` represents "couldn't parse"
/// (opaque or Byron blocks): every field is zero / None.
///
/// Grouping these fields into one struct keeps `on_block_received`'s
/// signature stable as the CIP-0164 prototype evolves — adding a new
/// per-block telemetry field is a struct edit, not a signature change
/// rippling through every test and adapter.
#[derive(Debug, Clone, Default)]
pub struct ParsedBodyInfo {
    /// Number of transaction bodies in the Praos body (`merged_block`'s
    /// `transaction_bodies` array length).
    pub tx_count: u32,
    /// Outer `merged_block` array length, e.g. 5 for the Conway+ base
    /// `[header, tx_bodies, tx_witness_sets, aux_data_set,
    /// invalid_transactions]` and 7 when both Leios+Peras trailing
    /// optional slots are present (per cardano-ledger leios-prototype
    /// `DijkstraBlockBody`).
    pub field_count: u32,
    /// Summary of the `eb_certificate` decoded from the body's first
    /// trailing optional field (CIP-0164 `leios_certificate`), when
    /// present and shape-matches the CDDL
    /// `[slot_no, endorser_block_hash, signers : bytes,
    /// aggregated_signature : leios_bls_signature]` where
    /// `leios_bls_signature = bytes .size 48`.
    pub eb_certificate: Option<LeiosCertSummary>,
    /// True when the `eb_certificate` slot is present as the unit
    /// placeholder (`array(0)`, i.e. `[]`).  Per Sebastian
    /// (2026-06-15) the leios-prototype emits this when the block
    /// asserts "there *is* a cert here" but the cert encoding isn't
    /// finished yet — distinct from CBOR-null "no cert at this
    /// slot".  Mutually exclusive with `eb_certificate`.
    pub eb_certificate_pending: bool,
    /// True when the second trailing optional (`peras_cert`) slot is
    /// present as the same `[]` unit placeholder.  Same intent
    /// signalling as `eb_certificate_pending` but for Peras.
    pub peras_cert_pending: bool,
}

/// Compact view of a CIP-0164 `leios_certificate` extracted from a
/// Praos block body.  Carries just enough to cross-reference against
/// earlier header-side `announced_eb` records; the heavy bitfield and
/// BLS aggregate signature stay in the raw bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeiosCertSummary {
    /// `slot_no` field of the CIP-0164 `leios_certificate`.
    pub eb_slot: u64,
    /// `endorser_block_hash` field of the CIP-0164 `leios_certificate`.
    pub eb_hash: [u8; 32],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_decision_display_uses_hex_prefixes_for_hashes() {
        let decision = SelectionDecision::Switched {
            peer_id: PeerId(3),
            ancestor: [0xab; 32],
            replay: vec![[0xcd; 32], [0xef; 32]],
            tip_block_no: 8,
        };

        assert_eq!(
            decision.to_string(),
            "Switched { peer_id: peer-3, ancestor: abababababababab, replay: [cdcdcdcdcdcdcdcd, efefefefefefefef], tip_block_no: 8 }"
        );
    }

    #[test]
    fn apply_control_stores_praos_domain_slice() {
        use crate::behaviour::tree::control::ControlSignal;
        let mut s = PraosState::new("test".to_string(), 100);
        assert_eq!(s.control.praos.reorg_depth, None);
        assert!(!s.control.praos.drop_inbound);
        let mut cs = ControlSignal::default();
        cs.praos.reorg_depth = Some(7);
        cs.praos.drop_inbound = true;
        let _ = s.apply_control(&cs, Instant::now());
        assert_eq!(s.control.praos.reorg_depth, Some(7));
        assert!(s.control.praos.drop_inbound);
    }

    #[test]
    fn apply_control_resolves_rb_blacklist_offset_into_chain_tree() {
        use crate::behaviour::tree::control::ControlSignal;
        let mut s = fresh();
        for seed in 1..=5 {
            let prev = (seed > 1).then(|| h(seed - 1));
            s.chain_tree.insert(
                h(seed),
                pt(seed as u64, seed),
                seed as u64,
                seed as u64,
                prev,
                0,
                None,
                false,
            );
        }
        let mut cs = ControlSignal::default();
        cs.praos.rb_blacklist_tip = h(5);
        cs.praos.rb_blacklist_offset = 2;
        let _ = s.apply_control(&cs, Instant::now());
        assert!(s.chain_tree.get_blacklist().contains(&h(3)));
        assert_eq!(s.chain_tree.get_blacklist().len(), 1);

        // An honest control signal has an unknown zero tip and clears it again.
        let _ = s.apply_control(&ControlSignal::default(), Instant::now());
        assert!(s.chain_tree.get_blacklist().is_empty());
    }

    #[test]
    fn apply_control_clears_blacklist_for_unknown_tip_or_large_offset() {
        use crate::behaviour::tree::control::ControlSignal;
        let mut s = fresh();
        s.chain_tree
            .insert(h(1), pt(1, 1), 1, 1, None, 0, None, false);

        let mut cs = ControlSignal::default();
        cs.praos.rb_blacklist_tip = h(9);
        let _ = s.apply_control(&cs, Instant::now());
        assert!(s.chain_tree.get_blacklist().is_empty());

        cs.praos.rb_blacklist_tip = h(1);
        cs.praos.rb_blacklist_offset = 1;
        let _ = s.apply_control(&cs, Instant::now());
        assert!(s.chain_tree.get_blacklist().is_empty());
    }

    #[test]
    fn apply_control_reanchors_adopted_tip_when_blacklist_changes() {
        use crate::behaviour::tree::control::ControlSignal;

        let mut s = fresh();
        for seed in 1..=5 {
            install_validated_block(
                &mut s,
                99 + seed as u64,
                seed,
                seed as u64,
                (seed > 1).then(|| seed - 1),
            );
        }
        s.adopted_tip_hash = Some(h(5));
        s.queued_validator_tip = Some(h(5));
        s.last_validated_tip = Some(h(5));

        let mut cs = ControlSignal::default();
        cs.praos.rb_blacklist_tip = h(5);
        cs.praos.rb_blacklist_offset = 2; // blacklist block 3
        let fx = s.apply_control(&cs, Instant::now());

        assert_eq!(s.chain_tree.best_tip_hash(), Some(h(2)));
        assert_eq!(s.adopted_tip_hash, Some(h(2)));
        assert_eq!(s.queued_validator_tip, Some(h(2)));
        assert_eq!(s.last_validated_tip, Some(h(5)));
        assert!(matches!(
            fx.as_slice(),
            [PraosEffect::ValidatorRollback { target }] if *target == pt(101, 2)
        ));
    }

    fn h(seed: u8) -> [u8; 32] {
        [seed; 32]
    }

    fn pt(slot: u64, hash_seed: u8) -> Point {
        Point::Specific {
            slot,
            hash: h(hash_seed),
        }
    }

    fn hi(block_number: u64, slot: u64, prev_seed: Option<u8>) -> ParsedHeaderInfo {
        ParsedHeaderInfo {
            announced_eb_hash: None,
            announced_eb_size: None,
            block_number,
            slot,
            prev_hash: prev_seed.map(h),
            certified_eb: false,
            issuer: Vec::new(),
            vrf_output: None,
            opcert_issue_no: None,
        }
    }

    fn fresh() -> PraosState {
        PraosState::new("test".to_string(), 100)
    }

    /// Pre-populate chain_tree + block_cache + validated as if the block
    /// had been fetched, applied, and adopted.  Avoids driving every
    /// scenario through the public API.
    fn install_validated_block(
        state: &mut PraosState,
        slot: u64,
        seed: u8,
        block_no: u64,
        prev_seed: Option<u8>,
    ) {
        let hash = h(seed);
        let point = pt(slot, seed);
        let prev_hash = prev_seed.map(h);
        state.chain_tree.insert(
            hash,
            point.clone(),
            block_no,
            slot,
            prev_hash,
            0,
            None,
            false,
        );
        state.block_cache.insert(
            hash,
            CachedBlock {
                point,
                block_no,
                prev_hash,
                header: vec![],
                body: vec![],
                announced_eb_hash: None,
                certified_eb: false,
            },
        );
        state.validated.insert(hash);
    }

    // -- Construction & queries ------------------------------------------

    #[test]
    fn new_state_is_empty() {
        let s = fresh();
        assert_eq!(s.tip_hash(), None);
        // Genesis child is block 0 (genesis is "before block 0").
        assert_eq!(s.next_block_number_after(&s.adopted_tip_hash), 0);
        assert_eq!(s.local_tip(), None);
    }

    #[test]
    fn peer_chain_cap_floor_is_64() {
        let small = PraosState::new("test".to_string(), 0);
        assert_eq!(small.peer_chain_cap(), 64);
        let large = PraosState::new("test".to_string(), 1000);
        assert_eq!(large.peer_chain_cap(), 2000);
    }

    #[test]
    fn next_block_number_extends_adopted() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 5, None);
        s.adopted_tip_hash = Some(h(1));
        assert_eq!(s.next_block_number_after(&s.adopted_tip_hash), 6);
    }

    #[test]
    fn local_tip_returns_chain_tree_best() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 5, None);
        let (point, block_no) = s.local_tip().expect("tip set after insert");
        assert_eq!(point, pt(100, 1));
        assert_eq!(block_no, 5);
    }

    #[test]
    fn chain_tree_snapshot_with_tip() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 5, None);
        s.adopted_tip_hash = Some(h(1));
        let (entries, block_no, tip_hex) = s.chain_tree_snapshot(|_| None);
        assert!(!entries.is_empty());
        assert_eq!(block_no, Some(5));
        assert!(tip_hex.is_some());
    }

    // -- Peer-event mutations (no effects) -------------------------------

    #[test]
    fn record_peer_tip_appends_entry() {
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(100, 1), 1, 1, h(1), 100, None);
        let chain = s.peer_chains.get(&pid).expect("peer chain present");
        assert_eq!(chain.tip().unwrap().block_no, 1);
    }

    #[test]
    fn record_peer_intersection_sets_anchor() {
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_intersection(pid, pt(50, 1), false, None);
        let chain = s.peer_chains.get(&pid).expect("peer chain present");
        assert!(chain.anchor().is_some());
    }

    #[test]
    fn initial_intersection_at_tip_adopts_anchor() {
        // Sync-at-tip cold start: an initial intersection carrying the tip
        // height adopts the anchor directly, so a fresh producer sits at the
        // real tip (no genesis back-fill) and forges the next block number.
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_intersection(pid, pt(2000, 9), true, Some(84_000));
        assert_eq!(s.adopted_tip_hash, Some(h(9)), "anchor adopted as tip");
        assert_eq!(
            s.chain_tree.block_number(&h(9)),
            Some(84_000),
            "anchor height set from the intersection tip"
        );
        assert_eq!(s.tip_hash(), Some(h(9)));
        assert_eq!(s.next_block_number_after(&s.adopted_tip_hash), 84_001, "forge extends the real tip");
    }

    #[test]
    fn initial_intersection_without_height_does_not_adopt() {
        // A non-tip initial intersection (no known height) still inserts the
        // anchor but does NOT adopt it — the node falls back to the k-bounded
        // anchor-trust path, exactly as before sync-at-tip adoption existed.
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_intersection(pid, pt(2000, 9), true, None);
        assert_eq!(s.adopted_tip_hash, None, "no adoption without a height");
        assert!(s.chain_tree.is_chain_origin(&h(9)), "anchor still inserted");
    }

    #[test]
    fn initial_intersection_at_tip_does_not_adopt_blacklisted_anchor() {
        let mut s = fresh();
        let pid = PeerId(7);
        s.chain_tree.update_blacklist(&[h(9)]);

        s.record_peer_intersection(pid, pt(2000, 9), true, Some(84_000));

        assert_eq!(s.adopted_tip_hash, None, "blacklisted anchor must not be adopted");
        assert_eq!(
            s.tip_hash(),
            None,
            "tip stays at Origin when the sync-at-tip anchor is tainted"
        );
    }

    #[test]
    fn record_peer_rollback_truncates() {
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(100, 1), 1, 1, h(1), 100, None);
        s.record_peer_tip(pid, pt(101, 2), 2, 2, h(2), 101, Some(h(1)));
        s.record_peer_rollback(pid, &pt(100, 1));
        let chain = s.peer_chains.get(&pid).unwrap();
        assert_eq!(chain.tip().unwrap().block_no, 1);
    }

    #[test]
    fn record_peer_disconnected_clears_chain_and_cooldown() {
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(100, 1), 1, 1, h(1), 100, None);
        s.orphan_cooldown
            .insert(pid, Instant::now() + Duration::from_secs(60));
        s.record_peer_disconnected(pid);
        assert!(!s.peer_chains.contains_key(&pid));
        assert!(!s.orphan_cooldown.contains_key(&pid));
    }

    #[test]
    fn stuck_warning_ignores_production_gaps_and_fires_only_on_sustained_unadopted_tip() {
        let mut s = fresh();
        let t0 = Instant::now();
        // We have adopted block 5.
        install_validated_block(&mut s, 105, 5, 5, Some(4));
        s.adopted_tip_hash = Some(h(5));
        s.last_validated_at = Some(t0);

        // A long production gap: no peer is ahead of us. Even well past the
        // threshold we are not "stuck" — there is simply no block to adopt.
        let gap = t0 + STUCK_THRESHOLD + Duration::from_secs(60);
        s.maybe_emit_stuck_warning(gap);
        assert!(s.last_stuck_warning_at.is_none());
        assert!(s.better_tip_since.is_none());

        // Block 6 is now produced and a peer announces it — long after our
        // last validation. The old time-since-validation trigger would fire
        // here on the production gap alone; the new one must not, because the
        // better tip has only just become available.
        s.record_peer_tip(PeerId(7), pt(106, 6), 6, 6, h(6), 106, Some(h(5)));
        s.maybe_emit_stuck_warning(gap);
        assert_eq!(
            s.better_tip_since,
            Some(gap),
            "clock starts when the better tip first appears"
        );
        assert!(
            s.last_stuck_warning_at.is_none(),
            "a freshly-announced better tip is not a wedge"
        );

        // The same tip is still unadopted a threshold later -> genuine wedge.
        let wedged = gap + STUCK_THRESHOLD + Duration::from_secs(1);
        s.maybe_emit_stuck_warning(wedged);
        assert_eq!(s.last_stuck_warning_at, Some(wedged));

        // Progress re-arms the clock: an apply clears better_tip_since, so a
        // still-ahead peer restarts the countdown rather than warning again.
        s.better_tip_since = None; // on_block_applied does this on every apply
        s.last_stuck_warning_at = None;
        s.maybe_emit_stuck_warning(wedged + Duration::from_secs(1));
        assert_eq!(s.better_tip_since, Some(wedged + Duration::from_secs(1)));
        assert!(s.last_stuck_warning_at.is_none());
    }

    // -- CIP-0164 RB-header equivocation detection ----------------------

    fn parsed_with_issuer(slot: u64, issuer: u8) -> ParsedHeaderInfo {
        ParsedHeaderInfo {
            block_number: slot,
            slot,
            prev_hash: None,
            announced_eb_hash: None,
            announced_eb_size: None,
            certified_eb: false,
            issuer: vec![issuer; 4],
            vrf_output: None,
            opcert_issue_no: None,
        }
    }

    #[test]
    fn two_distinct_headers_same_slot_issuer_flag_slot() {
        let mut s = fresh();
        s.on_block_received(
            pt(100, 1),
            vec![],
            vec![],
            Some(parsed_with_issuer(100, 0xAA)),
            ParsedBodyInfo::default(),
        );
        s.on_block_received(
            pt(100, 2),
            vec![],
            vec![],
            Some(parsed_with_issuer(100, 0xAA)),
            ParsedBodyInfo::default(),
        );
        assert!(s.is_equivocating_slot(100));
        assert!(s.equivocating_rb_slots.contains(&100));
    }

    #[test]
    fn distinct_headers_same_slot_different_issuers_no_flag() {
        // Two different producers winning the same slot via VRF is a
        // legitimate Praos fork — not equivocation by CIP-0164.
        let mut s = fresh();
        s.on_block_received(
            pt(100, 1),
            vec![],
            vec![],
            Some(parsed_with_issuer(100, 0xAA)),
            ParsedBodyInfo::default(),
        );
        s.on_block_received(
            pt(100, 2),
            vec![],
            vec![],
            Some(parsed_with_issuer(100, 0xBB)),
            ParsedBodyInfo::default(),
        );
        assert!(!s.is_equivocating_slot(100));
    }

    #[test]
    fn empty_issuer_disables_detection() {
        // Pre-issuer callers (issuer = Vec::new()) get no-op detection,
        // preserving legacy behavior.
        let mut s = fresh();
        s.on_block_received(
            pt(100, 1),
            vec![],
            vec![],
            Some(hi(100, 100, None)),
            ParsedBodyInfo::default(),
        );
        s.on_block_received(
            pt(100, 2),
            vec![],
            vec![],
            Some(hi(100, 100, None)),
            ParsedBodyInfo::default(),
        );
        assert!(!s.is_equivocating_slot(100));
    }

    #[test]
    fn duplicate_header_hash_same_issuer_does_not_flag() {
        // Same hash arriving twice (e.g., from two peers) isn't
        // equivocation — it's the same header.
        let mut s = fresh();
        s.on_block_received(
            pt(100, 1),
            vec![],
            vec![],
            Some(parsed_with_issuer(100, 0xAA)),
            ParsedBodyInfo::default(),
        );
        // Second on_block_received with the same hash is a no-op via
        // the block_cache dedup; manually probe the tracker invariant.
        s.note_header_for_equivocation(100, &[0xAA; 4], h(1));
        assert!(!s.is_equivocating_slot(100));
    }

    #[test]
    fn self_produced_equivocation_flags_slot() {
        // A producer that registers two distinct self-produced
        // headers at the same slot equivocates against itself; the
        // tracker honors that.
        let mut s = fresh();
        s.register_self_produced(
            pt(100, 1),
            vec![],
            vec![],
            Some(parsed_with_issuer(100, 0xAA)),
            0,
        );
        s.register_self_produced(
            pt(100, 2),
            vec![],
            vec![],
            Some(parsed_with_issuer(100, 0xAA)),
            0,
        );
        assert!(s.is_equivocating_slot(100));
    }

    // -- Self-production --------------------------------------------------

    #[test]
    fn register_self_produced_emits_validator_apply() {
        let mut s = fresh();
        let fx = s.register_self_produced(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(1, 100, None)),
            0,
        );
        assert_eq!(fx.len(), 1);
        match &fx[0] {
            PraosEffect::ValidatorApply {
                point,
                body,
                prev_hash,
                self_produced,
            } => {
                assert_eq!(*point, pt(100, 1));
                assert_eq!(body, &vec![0xBB]);
                assert_eq!(*prev_hash, None);
                // The flag a simulated validator uses to skip charging CPU
                // cost for a block we forged: getting it wrong here delays
                // publishing our own block and loses the diffusion race.
                assert!(self_produced, "our own block must be flagged self-produced");
            }
            other => panic!("expected ValidatorApply, got {other:?}"),
        }
        assert_eq!(s.adopted_tip_hash, Some(h(1)));
        assert_eq!(s.queued_validator_tip, Some(h(1)));
        assert!(s.in_flight_validation.contains(&h(1)));
        assert!(s.self_produced.contains(&pt(100, 1)));
    }

    #[test]
    fn register_self_produced_opaque_header_skips_chain_tree() {
        let mut s = fresh();
        let fx = s.register_self_produced(pt(100, 1), vec![0xAA], vec![0xBB], None, 0);
        assert_eq!(fx.len(), 1);
        assert!(matches!(fx[0], PraosEffect::ValidatorApply { .. }));
        assert!(s.chain_tree.block_number(&h(1)).is_none());
    }

    #[test]
    fn adopted_tip_accessors_track_announced_eb() {
        let mut s = fresh();
        let mut info = hi(1, 100, None);
        info.announced_eb_hash = Some(h(0xEB));
        s.register_self_produced(pt(100, 1), vec![0xAA], vec![0xBB], Some(info), 0);
        // Without note_header_first_seen, the accessor falls back to
        // the RB's own slot.
        assert_eq!(s.adopted_tip_header_arrival_slot(), Some(100));
        assert_eq!(s.adopted_tip_announced_eb(), Some(h(0xEB)));
    }

    #[test]
    fn adopted_tip_accessors_none_when_no_tip() {
        let s = fresh();
        assert_eq!(s.adopted_tip_header_arrival_slot(), None);
        assert_eq!(s.adopted_tip_announced_eb(), None);
    }

    #[test]
    fn adopted_tip_announced_eb_none_for_pre_leios_header() {
        let mut s = fresh();
        s.register_self_produced(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(1, 100, None)),
            0,
        );
        // hi() defaults announced_eb_hash to None.
        assert_eq!(s.adopted_tip_announced_eb(), None);
    }

    #[test]
    fn note_header_first_seen_is_used_for_arrival() {
        let mut s = fresh();
        s.register_self_produced(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(1, 100, None)),
            0,
        );
        // Wrapper observed the header at slot 102 (e.g., body arrived
        // 2 slots after the RB's own slot via fetch).
        s.note_header_first_seen(h(1), 102);
        assert_eq!(s.adopted_tip_header_arrival_slot(), Some(102));
    }

    #[test]
    fn note_header_first_seen_is_idempotent() {
        let mut s = fresh();
        s.register_self_produced(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(1, 100, None)),
            0,
        );
        s.note_header_first_seen(h(1), 105);
        // Subsequent calls don't overwrite — only the first arrival counts.
        s.note_header_first_seen(h(1), 200);
        assert_eq!(s.adopted_tip_header_arrival_slot(), Some(105));
    }

    #[test]
    fn register_self_produced_origin_point_is_noop() {
        let mut s = fresh();
        let fx = s.register_self_produced(Point::Origin, vec![], vec![], Some(hi(1, 0, None)), 0);
        assert!(fx.is_empty());
        assert!(s.self_produced.contains(&Point::Origin));
    }

    // -- Validation outcomes ---------------------------------------------

    #[test]
    fn on_block_applied_emits_inject_block() {
        let mut s = fresh();
        s.register_self_produced(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(1, 100, None)),
            0,
        );
        let fx = s.on_block_applied(pt(100, 1), Instant::now());
        assert!(matches!(fx[0], PraosEffect::InjectBlock { .. }));
        assert!(s.validated.contains(&h(1)));
        assert_eq!(s.last_validated_tip, Some(h(1)));
    }

    #[test]
    fn authentic_header_overrides_body_reconstructed_on_cache() {
        // The wire ChainSync header (era tag 7) and the body-reconstructed
        // header (era tag 8) hash to the same block, but differ in bytes.
        // The cached — and later forwarded — header must be the wire bytes.
        let mut s = fresh();
        let wire_header = vec![0x82, 0x07, 0xAA, 0xBB];
        let body_reconstructed = vec![0x82, 0x08, 0xAA, 0xBB];

        s.note_authentic_header(h(1), 1, wire_header.clone());
        s.on_block_received(
            pt(100, 1),
            body_reconstructed.clone(),
            vec![0xCC],
            Some(hi(1, 100, None)),
            ParsedBodyInfo::default(),
        );

        let cached = s.block_cache.get(&h(1)).expect("block cached");
        assert_eq!(cached.header, wire_header, "must cache the wire header");
        assert_ne!(cached.header, body_reconstructed);
        // Consumed: no longer pending after the block is cached.
        assert!(!s.authentic_headers.contains_key(&h(1)));

        // And the InjectBlock we emit downstream carries the wire bytes.
        let fx = s.on_block_applied(pt(100, 1), Instant::now());
        let injected = fx.iter().find_map(|e| match e {
            PraosEffect::InjectBlock { header, .. } => Some(header.clone()),
            _ => None,
        });
        assert_eq!(injected, Some(wire_header));
    }

    #[test]
    fn body_reconstructed_header_used_when_no_authentic_recorded() {
        // Fallback path: a block never announced to us first (no authentic
        // header) keeps the body-reconstructed bytes the wrapper passes.
        let mut s = fresh();
        let body_reconstructed = vec![0x82, 0x08, 0xAA, 0xBB];
        s.on_block_received(
            pt(100, 1),
            body_reconstructed.clone(),
            vec![0xCC],
            Some(hi(1, 100, None)),
            ParsedBodyInfo::default(),
        );
        let cached = s.block_cache.get(&h(1)).expect("block cached");
        assert_eq!(cached.header, body_reconstructed);
    }

    #[test]
    fn authentic_header_corrects_body_first_cache_in_place() {
        // Body fetched/cached first (era-8 reconstruction), authentic wire
        // header arrives afterward: it must correct the cached header in
        // place rather than stash an entry that never gets consumed.
        let mut s = fresh();
        s.on_block_received(
            pt(100, 1),
            vec![0x82, 0x08, 0xAA, 0xBB],
            vec![0xCC],
            Some(hi(1, 100, None)),
            ParsedBodyInfo::default(),
        );
        let wire_header = vec![0x82, 0x07, 0xAA, 0xBB];
        s.note_authentic_header(h(1), 1, wire_header.clone());
        assert_eq!(s.block_cache.get(&h(1)).unwrap().header, wire_header);
        // No orphan stashed for an already-cached block.
        assert!(!s.authentic_headers.contains_key(&h(1)));
    }

    #[test]
    fn k_prune_keeps_recent_pending_authentic_headers() {
        // Pending (not-yet-fetched) authentic headers must survive the
        // k-prune as long as their block is within k of the adopted tip.
        let mut s = PraosState::new("test".to_string(), 2); // k = 2
                                                            // Adopt a tip at block 5 so the prune window is block_no >= 3.
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        install_validated_block(&mut s, 102, 3, 3, Some(2));
        install_validated_block(&mut s, 103, 4, 4, Some(3));
        install_validated_block(&mut s, 104, 5, 5, Some(4));
        s.adopted_tip_hash = Some(h(5)); // bn=5, k=2 ⇒ prune window bn >= 3
                                         // A recent pending header (block 5) and a stale one (block 1).
        s.note_authentic_header(h(20), 5, vec![0x82, 0x07, 0x01]);
        s.note_authentic_header(h(21), 1, vec![0x82, 0x07, 0x02]);
        s.on_block_applied(pt(104, 5), Instant::now());
        assert!(s.authentic_headers.contains_key(&h(20)), "recent kept");
        assert!(!s.authentic_headers.contains_key(&h(21)), "stale dropped");
    }

    #[test]
    fn on_block_applied_uncached_block_is_noop() {
        let mut s = fresh();
        let fx = s.on_block_applied(pt(100, 1), Instant::now());
        assert!(fx.is_empty());
        assert!(!s.validated.contains(&h(1)));
    }

    #[test]
    fn cert_equivocation_detects_conflicting_certs_per_election() {
        let mut s = PraosState::new("test".to_string(), 100);
        // First cert for election slot 10 — recorded, no detection.
        s.note_cert_for_equivocation(10, h(1));
        assert!(s.take_cert_equivocations().is_empty());
        // Duplicate (same slot, same hash) — not equivocation.
        s.note_cert_for_equivocation(10, h(1));
        assert!(s.take_cert_equivocations().is_empty());
        // Different EB hash, SAME election slot — EQUIVOCATION.
        s.note_cert_for_equivocation(10, h(2));
        assert_eq!(s.take_cert_equivocations(), vec![10]);
        // Drain consumes it.
        assert!(s.take_cert_equivocations().is_empty());
        // A cert for a different slot is an independent election — no detection.
        s.note_cert_for_equivocation(11, h(3));
        assert!(s.take_cert_equivocations().is_empty());
        // Several conflicting certs for ONE slot before a drain are reported
        // only once — no duplicate spam to the safety sensor.
        s.note_cert_for_equivocation(12, h(3)); // first for slot 12 — recorded
        s.note_cert_for_equivocation(12, h(4)); // conflict -> flag 12
        s.note_cert_for_equivocation(12, h(5)); // another conflict, same slot
        assert_eq!(s.take_cert_equivocations(), vec![12]);
    }

    #[test]
    fn on_block_applied_prunes_below_k() {
        let mut s = PraosState::new("test".to_string(), 2); // k = 2
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        install_validated_block(&mut s, 102, 3, 3, Some(2));
        // Stage block 4 in cache (not yet validated).
        s.chain_tree
            .insert(h(4), pt(103, 4), 4, 103, Some(h(3)), 0, None, false);
        s.block_cache.insert(
            h(4),
            CachedBlock {
                point: pt(103, 4),
                block_no: 4,
                prev_hash: Some(h(3)),
                header: vec![],
                body: vec![],
                announced_eb_hash: None,
                certified_eb: false,
            },
        );
        s.adopted_tip_hash = Some(h(4));

        let _ = s.on_block_applied(pt(103, 4), Instant::now());

        // bn=4 - k=2 = 2 ⇒ blocks with bn < 2 dropped (block 1 only).
        assert!(!s.block_cache.contains_key(&h(1)));
        assert!(s.block_cache.contains_key(&h(2)));
        assert!(s.block_cache.contains_key(&h(3)));
        assert!(s.block_cache.contains_key(&h(4)));
    }

    #[test]
    fn equivocation_maps_pruned_at_k_slots() {
        let mut s = PraosState::new("test".to_string(), 2); // k = 2 slots
        // Equivocation at old slot 1, plus a recent slot 100 observation.
        s.note_header_for_equivocation(1, b"issuerA", h(1));
        s.note_header_for_equivocation(1, b"issuerA", h(2));
        s.note_header_for_equivocation(100, b"issuerB", h(3));
        assert!(s.equivocating_rb_slots.contains(&1));
        assert!(s.header_hashes_by_slot_issuer.keys().any(|(sl, _)| *sl == 1));

        // Apply a block at slot 100 ⇒ cutoff = 100 - k(2) = 98; slots < 98 drop.
        install_validated_block(&mut s, 100, 5, 1, None);
        s.adopted_tip_hash = Some(h(5));
        let _ = s.on_block_applied(pt(100, 5), Instant::now());

        // Old slot 1 gone from both maps; recent slot 100 retained.
        assert!(!s.equivocating_rb_slots.contains(&1));
        assert!(!s.header_hashes_by_slot_issuer.keys().any(|(sl, _)| *sl == 1));
        assert!(s.header_hashes_by_slot_issuer.keys().any(|(sl, _)| *sl == 100));
    }

    #[test]
    fn tip_hot_retention_prunes_bodies_but_keeps_structure() {
        // k large so the k-prune never fires; body window = 2 blocks.
        let mut s = PraosState::new("test".to_string(), 1000);
        s.set_block_body_retention_blocks(Some(2));
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        install_validated_block(&mut s, 102, 3, 3, Some(2));
        install_validated_block(&mut s, 103, 4, 4, Some(3));
        install_validated_block(&mut s, 104, 5, 5, Some(4));
        s.adopted_tip_hash = Some(h(5));

        let _ = s.on_block_applied(pt(104, 5), Instant::now());

        // Body window = bn(5) - 2 = 3 ⇒ bodies for blocks 1,2 dropped, 3–5 kept.
        assert!(!s.block_cache.contains_key(&h(1)));
        assert!(!s.block_cache.contains_key(&h(2)));
        assert!(s.block_cache.contains_key(&h(3)));
        assert!(s.block_cache.contains_key(&h(5)));
        // `validated` follows the body cache (the invariant that keeps the
        // "held" check and the re-fetch dedup correct).
        assert!(!s.validated.contains(&h(1)));
        assert!(!s.validated.contains(&h(2)));
        assert!(s.validated.contains(&h(3)));
        // Chain structure is retained at k — headers / block numbers survive
        // even though the bodies were dropped.
        assert_eq!(s.chain_tree.block_number(&h(1)), Some(1));
        assert_eq!(s.chain_tree.block_number(&h(2)), Some(2));
    }

    #[test]
    fn pruned_body_is_flagged_missing_so_a_switch_refetches() {
        // A block we validated then pruned (body dropped, structure kept)
        // must register as "missing" for replay so a fork switch that needs
        // it issues a BlockFetch instead of silently wedging.
        let mut s = PraosState::new("test".to_string(), 1000);
        s.set_block_body_retention_blocks(Some(2));
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        install_validated_block(&mut s, 102, 3, 3, Some(2));
        install_validated_block(&mut s, 103, 4, 4, Some(3));
        install_validated_block(&mut s, 104, 5, 5, Some(4));
        s.adopted_tip_hash = Some(h(5));
        let _ = s.on_block_applied(pt(104, 5), Instant::now());

        // Block 2's body is pruned, but it is still in the chain tree.
        assert!(!s.block_cache.contains_key(&h(2)));
        assert_eq!(s.chain_tree.block_number(&h(2)), Some(2));

        // A replay that needs block 2 flags it missing (→ fetch), not held.
        let missing = s.leading_missing_run(&[(pt(101, 2), h(2))]);
        assert_eq!(missing, vec![pt(101, 2)]);

        // `on_block_received`'s dedup keys on exactly these three sets; the
        // pruned block is absent from all, so a re-fetched copy is accepted
        // (not dropped) and can re-populate the cache — no wedge.
        assert!(!s.block_cache.contains_key(&h(2)));
        assert!(!s.validated.contains(&h(2)));
        assert!(!s.in_flight_validation.contains(&h(2)));
    }

    #[test]
    fn on_block_apply_failed_rewinds_to_last_validated() {
        let mut s = fresh();
        s.register_self_produced(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(1, 100, None)),
            0,
        );
        let _ = s.on_block_applied(pt(100, 1), Instant::now());
        s.register_self_produced(
            pt(101, 2),
            vec![0xAA],
            vec![0xBC],
            Some(hi(2, 101, Some(1))),
            0,
        );
        s.on_block_apply_failed(pt(101, 2), "ledger error".to_string());
        assert_eq!(s.queued_validator_tip, Some(h(1)));
        assert_eq!(s.adopted_tip_hash, Some(h(1)));
        assert!(!s.validated.contains(&h(2)));
    }

    #[test]
    fn on_block_rolled_back_origin_clears_last_validated() {
        let mut s = fresh();
        s.last_validated_tip = Some(h(1));
        let fx = s.on_block_rolled_back(Point::Origin);
        assert_eq!(fx.len(), 1);
        match &fx[0] {
            PraosEffect::InjectRollback { target } => assert_eq!(*target, Point::Origin),
            other => panic!("expected InjectRollback, got {other:?}"),
        }
        assert_eq!(s.last_validated_tip, None);
    }

    #[test]
    fn on_block_rolled_back_specific_emits_inject_rollback() {
        let mut s = fresh();
        let fx = s.on_block_rolled_back(pt(50, 9));
        assert_eq!(fx.len(), 1);
        match &fx[0] {
            PraosEffect::InjectRollback { target } => assert_eq!(*target, pt(50, 9)),
            other => panic!("expected InjectRollback, got {other:?}"),
        }
        assert_eq!(s.last_validated_tip, Some(h(9)));
    }

    // -- on_block_received ------------------------------------------------

    #[test]
    fn on_block_received_dedups_via_cache() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        let (fx, _lx) = s.on_block_received(pt(100, 1), vec![], vec![], None, ParsedBodyInfo::default());
        assert!(fx.is_empty());
    }

    #[test]
    fn on_block_received_origin_point_is_noop() {
        let mut s = fresh();
        let (fx, _lx) = s.on_block_received(
            Point::Origin,
            vec![],
            vec![],
            None,
            ParsedBodyInfo::default(),
        );
        assert!(fx.is_empty());
    }

    #[test]
    fn on_block_received_inserts_and_emits_validator_apply() {
        let mut s = fresh();
        let (fx, _lx) = s.on_block_received(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(1, 100, None)),
            ParsedBodyInfo::default(),
        );
        assert!(fx
            .iter()
            .any(|e| matches!(e, PraosEffect::ValidatorApply { .. })));
        assert!(s.block_cache.contains_key(&h(1)));
        assert_eq!(s.chain_tree.block_number(&h(1)), Some(1));
    }

    #[test]
    fn on_block_received_announced_eb_emits_fetch() {
        // Volatile region (block within tip-k): an RB announcing an EB must
        // trigger a fetch at (this RB's slot, announced hash) from a connected
        // upstream. Here tip≈2, k=100 ⇒ boundary 0, so block 2 is volatile.
        let mut s = fresh();
        let pid = PeerId(7);
        // A connected upstream (populates peer_chains → fetch candidate).
        s.record_peer_tip(pid, pt(101, 2), 2, 2, h(2), 101, Some(h(1)));

        let eb_hash = [0xEE; 32];
        let mut info = hi(2, 101, Some(1));
        info.announced_eb_hash = Some(eb_hash);
        let (fx, _lx) = s.on_block_received(
            pt(101, 2),
            vec![0xAA],
            vec![0xBB],
            Some(info),
            ParsedBodyInfo::default(),
        );

        let fetched = fx.iter().find_map(|e| match e {
            PraosEffect::FetchAnnouncedEb { eb_point, peers } => {
                Some((eb_point.clone(), peers.clone()))
            }
            _ => None,
        });
        assert_eq!(
            fetched,
            Some((
                Point::Specific {
                    slot: 101,
                    hash: eb_hash
                },
                vec![pid]
            )),
            "announced EB must be fetched at (RB slot, EB hash) from the connected peer"
        );
    }

    #[test]
    fn on_block_received_no_announced_eb_no_fetch() {
        // An RB with no announced EB must not emit a fetch.
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(101, 2), 2, 2, h(2), 101, Some(h(1)));
        let (fx, _lx) = s.on_block_received(
            pt(101, 2),
            vec![0xAA],
            vec![0xBB],
            Some(hi(2, 101, Some(1))), // announced_eb_hash = None
            ParsedBodyInfo::default(),
        );
        assert!(!fx
            .iter()
            .any(|e| matches!(e, PraosEffect::FetchAnnouncedEb { .. })));
    }

    #[test]
    fn on_block_received_immutable_announced_eb_not_fetched_without_cert() {
        // Immutable region (block older than tip-k): an announced-but-not-yet-
        // certified EB must NOT be fetched — it may be a dropped EB with no
        // historical use. Network tip 1000, k=100 ⇒ boundary 900; block 500 is
        // immutable.
        let mut s = fresh();
        let pid = PeerId(7);
        // Peer reports a network tip of 1000 (sets highest_tip_block_no).
        s.record_peer_tip(pid, pt(9000, 9), 1000, 1000, h(9), 9000, None);

        let mut info = hi(500, 5000, None);
        info.announced_eb_hash = Some([0xEE; 32]); // announces, but not certified
        let (fx, _lx) = s.on_block_received(
            pt(5000, 5),
            vec![0xAA],
            vec![0xBB],
            Some(info),
            ParsedBodyInfo::default(),
        );
        assert!(
            !fx.iter()
                .any(|e| matches!(e, PraosEffect::FetchAnnouncedEb { .. })),
            "immutable announced-but-uncertified EB must not be fetched"
        );
    }

    #[test]
    fn on_block_received_immutable_eb_fetched_on_certification() {
        // Immutable region: an EB is fetched only when a later RB certifies it.
        // Parent P (block 500, slot 5000) announces EB_p; child C (block 501)
        // certifies it. The fetch fires on C, at (P.slot, EB_p hash).
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(9000, 9), 1000, 1000, h(9), 9000, None);

        // P announces EB_p (immutable ⇒ no fetch on its own arrival).
        let eb_p = [0xEE; 32];
        let mut p_info = hi(500, 5000, None);
        p_info.announced_eb_hash = Some(eb_p);
        let (fx_p, _lx_p) = s.on_block_received(
            pt(5000, 1),
            vec![0xAA],
            vec![0xBB],
            Some(p_info),
            ParsedBodyInfo::default(),
        );
        assert!(
            !fx_p
                .iter()
                .any(|e| matches!(e, PraosEffect::FetchAnnouncedEb { .. })),
            "immutable announcer must not fetch on announcement"
        );

        // C (child of P) certifies P's announced EB.
        let mut c_info = hi(501, 5001, Some(1)); // prev = P (h(1))
        c_info.certified_eb = true;
        let (fx_c, _lx_c) = s.on_block_received(
            pt(5001, 2),
            vec![0xAA],
            vec![0xBB],
            Some(c_info),
            ParsedBodyInfo::default(),
        );
        let fetched = fx_c.iter().find_map(|e| match e {
            PraosEffect::FetchAnnouncedEb { eb_point, .. } => Some(eb_point.clone()),
            _ => None,
        });
        assert_eq!(
            fetched,
            Some(Point::Specific {
                slot: 5000,
                hash: eb_p
            }),
            "certifying block must fetch its parent's announced EB at (parent slot, EB hash)"
        );
    }

    #[test]
    fn on_block_received_cert_via_body_cert_fetched_out_of_order() {
        // Out-of-order delivery: a certifier arrives before its announcer
        // (parent NOT in the cache). With a real decoded body certificate the
        // EB is still fetched, at the cert's own (slot, hash) — no parent
        // lookup needed. This is what the body-cert path buys over resolving
        // via the parent's announced EB (which would fail here).
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(9000, 9), 1000, 1000, h(9), 9000, None);

        let eb_hash = [0xAB; 32];
        let body = ParsedBodyInfo {
            eb_certificate: Some(LeiosCertSummary {
                eb_slot: 5000,
                eb_hash,
            }),
            ..ParsedBodyInfo::default()
        };
        // Certifier at block 501 (announcer bn 500 <= immutable_max 900), with
        // NO parent cached. prev_hash is irrelevant: the body cert resolves the
        // EB directly, short-circuiting the parent-announced fallback.
        let (fx, _lx) = s.on_block_received(
            pt(5001, 2),
            vec![0xAA],
            vec![0xBB],
            Some(hi(501, 5001, None)),
            body,
        );
        let fetched = fx.iter().find_map(|e| match e {
            PraosEffect::FetchAnnouncedEb { eb_point, .. } => Some(eb_point.clone()),
            _ => None,
        });
        assert_eq!(
            fetched,
            Some(Point::Specific {
                slot: 5000,
                hash: eb_hash
            }),
            "real body cert must fetch the EB by its own (slot, hash) without the parent cached"
        );
    }

    #[test]
    fn on_block_received_opaque_header_no_chain_tree_insert() {
        let mut s = fresh();
        let (fx, _lx) = s.on_block_received(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            None,
            ParsedBodyInfo::default(),
        );
        // No chain_tree entry, so try_switch fails silently.
        assert!(fx.is_empty());
        assert!(s.chain_tree.block_number(&h(1)).is_none());
        assert!(s.block_cache.contains_key(&h(1)));
    }

    #[test]
    fn body_pending_cert_marks_certified_without_header_bit() {
        // Relay bug: header leaves `certified_eb` false, but the body carries
        // the `array(0)` "pending" eb_certificate placeholder. We must still
        // treat the block as certifying its parent's announced EB.
        let mut s = fresh();
        let body = ParsedBodyInfo {
            eb_certificate_pending: true,
            ..ParsedBodyInfo::default()
        };
        s.on_block_received(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(5, 100, None)),
            body,
        );
        assert!(
            s.block_cache.get(&h(1)).unwrap().certified_eb,
            "pending body cert should set certified_eb"
        );
    }

    #[test]
    fn body_real_cert_marks_certified_without_header_bit() {
        let mut s = fresh();
        let body = ParsedBodyInfo {
            eb_certificate: Some(LeiosCertSummary {
                eb_slot: 99,
                eb_hash: [7u8; 32],
            }),
            ..ParsedBodyInfo::default()
        };
        s.on_block_received(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(5, 100, None)),
            body,
        );
        assert!(s.block_cache.get(&h(1)).unwrap().certified_eb);
    }

    #[test]
    fn no_cert_signal_stays_uncertified() {
        // Neither header bit nor body cert → not certified (regression guard).
        let mut s = fresh();
        s.on_block_received(
            pt(100, 1),
            vec![0xAA],
            vec![0xBB],
            Some(hi(5, 100, None)),
            ParsedBodyInfo::default(),
        );
        assert!(!s.block_cache.get(&h(1)).unwrap().certified_eb);
    }

    // -- Chain selection (pure) ------------------------------------------

    #[test]
    fn select_chain_no_better_when_no_peers() {
        let s = fresh();
        let decision = s.select_chain_once(&HashSet::new());
        assert!(matches!(decision, SelectionDecision::NoBetterChain));
    }

    #[test]
    fn select_chain_switched_when_peer_ahead_and_cached() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        s.adopted_tip_hash = Some(h(1));
        // Block 2 cached and validated but not yet adopted.
        install_validated_block(&mut s, 101, 2, 2, Some(1));

        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(101, 2), 2, 2, h(2), 101, Some(h(1)));

        match s.select_chain_once(&HashSet::new()) {
            SelectionDecision::Switched {
                peer_id,
                ancestor,
                replay,
                tip_block_no,
            } => {
                assert_eq!(peer_id, pid);
                assert_eq!(ancestor, h(1));
                assert_eq!(replay, vec![h(2)]);
                assert_eq!(tip_block_no, 2);
            }
            other => panic!("expected Switched, got {other:?}"),
        }
    }

    #[test]
    fn select_chain_waiting_when_blocks_missing() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        s.adopted_tip_hash = Some(h(1));

        let pid = PeerId(7);
        // Peer announces block 2 (prev=h(1)) but we don't have it cached.
        s.record_peer_tip(pid, pt(101, 2), 2, 2, h(2), 101, Some(h(1)));

        match s.select_chain_once(&HashSet::new()) {
            SelectionDecision::WaitingForBlocks {
                peer_id,
                ancestor,
                missing,
                tip_block_no,
                ..
            } => {
                assert_eq!(peer_id, pid);
                assert_eq!(ancestor, h(1));
                assert_eq!(missing, vec![pt(101, 2)]);
                assert_eq!(tip_block_no, 2);
            }
            other => panic!("expected WaitingForBlocks, got {other:?}"),
        }
    }

    #[test]
    fn leading_missing_run_stops_at_first_held_block() {
        // A sparse missing set (held block in the middle) must not be fetched
        // as one gap-spanning BlockFetch range — that re-streams the held
        // blocks in the gaps. The leading run stops at the first held block.
        let mut s = fresh();
        // Hold blocks 1 (prefix) and 3 (the gap); 2, 4, 5 are missing.
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 102, 3, 3, Some(2));
        let replay = vec![
            (pt(100, 1), h(1)), // held prefix — skipped
            (pt(101, 2), h(2)), // missing — start of run
            (pt(102, 3), h(3)), // HELD — run ends here
            (pt(103, 4), h(4)), // missing — NOT included (would span block 3)
            (pt(104, 5), h(5)),
        ];
        assert_eq!(
            s.leading_missing_run(&replay),
            vec![pt(101, 2)],
            "must fetch only the leading gap-free run, not the full sparse set"
        );

        // Fully contiguous missing → whole run (single-peer case, unchanged).
        let replay2 = vec![(pt(101, 2), h(2)), (pt(103, 4), h(4)), (pt(104, 5), h(5))];
        assert_eq!(
            s.leading_missing_run(&replay2),
            vec![pt(101, 2), pt(103, 4), pt(104, 5)]
        );

        // All held → empty (drives the Switched branch, not WaitingForBlocks).
        let replay3 = vec![(pt(100, 1), h(1)), (pt(102, 3), h(3))];
        assert!(s.leading_missing_run(&replay3).is_empty());
    }

    #[test]
    fn select_chain_orphan_when_no_common_ancestor() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        s.adopted_tip_hash = Some(h(1));

        let pid = PeerId(7);
        // Peer chain references a parent we've never heard of.
        s.record_peer_tip(pid, pt(200, 99), 5, 5, h(99), 200, Some(h(88)));

        assert!(matches!(
            s.select_chain_once(&HashSet::new()),
            SelectionDecision::OrphanCandidate { .. }
        ));
    }

    #[test]
    fn select_chain_genesis_rooted_fork_is_not_orphan() {
        // Local node has adopted block 1. A peer announces a competing
        // block 1 with a lower VRF output and
        // prev_hash=None (rooted at genesis). The peer's tip wins and
        // the fork's only entry roots at genesis — so we should treat
        // genesis as the common ancestor and request the peer's body,
        // not declare the chain an orphan.
        let mut s = fresh();
        install_validated_block(&mut s, 100, 0xFF, 1, None);
        s.adopted_tip_hash = Some(h(0xFF));
        s.header_tiebreak.insert(h(0xFF), PraosTiebreakerView {
            slot: 100, issuer: vec![1; 32], issue_no: 0, vrf_output: [9; 64],
        });
        s.header_tiebreak.insert(h(1), PraosTiebreakerView {
            slot: 100, issuer: vec![2; 32], issue_no: 0, vrf_output: [1; 64],
        });

        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(100, 1), 1, 1, h(1), 100, None);

        match s.select_chain_once(&HashSet::new()) {
            SelectionDecision::WaitingForBlocks {
                peer_id,
                ancestor,
                missing,
                tip_block_no,
                ..
            } => {
                assert_eq!(peer_id, pid);
                assert_eq!(ancestor, [0u8; 32]);
                assert_eq!(missing, vec![pt(100, 1)]);
                assert_eq!(tip_block_no, 1);
            }
            other => panic!("expected WaitingForBlocks, got {other:?}"),
        }
    }

    #[test]
    fn cached_equal_height_switch_uses_vrf_in_both_arrival_orders() {
        for (incumbent, candidate, should_switch) in [(1, 2, true), (2, 1, false)] {
            let mut s = fresh();
            s.max_tiebreak_slot_distance = Some(5);
            install_validated_block(&mut s, 99, 0, 0, None);
            install_validated_block(&mut s, 100, 1, 1, Some(0));
            install_validated_block(&mut s, 100, 2, 1, Some(0));
            s.adopted_tip_hash = Some(h(incumbent));
            for (seed, vrf) in [(1, 9), (2, 1)] {
                s.header_tiebreak.insert(h(seed), PraosTiebreakerView {
                    slot: 100, issuer: vec![seed; 32], issue_no: 0, vrf_output: [vrf; 64],
                });
            }
            assert_eq!(s.try_switch_to(h(candidate)).is_ok(), should_switch);
        }
    }

    #[test]
    fn equal_height_missing_metadata_retains_incumbent_but_longer_chain_wins() {
        let mut s = fresh();
        install_validated_block(&mut s, 99, 0, 0, None);
        install_validated_block(&mut s, 100, 1, 1, Some(0));
        install_validated_block(&mut s, 100, 2, 1, Some(0));
        s.adopted_tip_hash = Some(h(1));
        assert!(s.try_switch_to(h(2)).is_err());
        install_validated_block(&mut s, 101, 3, 2, Some(2));
        assert!(s.try_switch_to(h(3)).is_ok());
    }

    #[test]
    fn local_incumbent_obeys_issue_number_and_slot_window() {
        let mut s = fresh();
        s.max_tiebreak_slot_distance = Some(5);
        let local = PraosTiebreakerView {
            slot: 100, issuer: vec![1; 32], issue_no: 2, vrf_output: [9; 64],
        };
        s.header_tiebreak.insert(h(1), local.clone());
        s.header_tiebreak.insert(h(2), PraosTiebreakerView {
            issue_no: 3, vrf_output: [10; 64], ..local.clone()
        });
        assert!(s.candidate_is_better(1, &h(2), 1, &h(1)));
        s.header_tiebreak.insert(h(3), PraosTiebreakerView {
            slot: 106, issuer: vec![2; 32], issue_no: 0, vrf_output: [1; 64],
        });
        assert!(!s.candidate_is_better(1, &h(3), 1, &h(1)));
        s.header_tiebreak.get_mut(&h(3)).unwrap().slot = 105;
        assert!(s.candidate_is_better(1, &h(3), 1, &h(1)));
    }

    #[test]
    fn select_chain_skip_filters_peers() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        s.adopted_tip_hash = Some(h(1));
        install_validated_block(&mut s, 101, 2, 2, Some(1));

        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(101, 2), 2, 2, h(2), 101, Some(h(1)));

        let mut skip = HashSet::new();
        skip.insert(pid);
        assert!(matches!(
            s.select_chain_once(&skip),
            SelectionDecision::NoBetterChain
        ));
    }
    #[test]
    fn evaluate_drops_peer_chain_at_blacklisted_block() {
        // Peer 1 announces a 5-block chain [1,2,3,4,5]. We first adopt the
        // whole chain, then block 3 is blacklisted. On re-evaluation chain
        // selection must trim the peer's chain at the first blacklisted block,
        // so only [1,2] stays eligible and block 2 becomes the adopted tip —
        // blocks 3,4,5 are dropped from the adopted tip.
        let mut s = fresh();

        // All five blocks are fetched and validated, held locally and ready to
        // adopt. Nothing is adopted yet.
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        install_validated_block(&mut s, 102, 3, 3, Some(2));
        install_validated_block(&mut s, 103, 4, 4, Some(3));
        install_validated_block(&mut s, 104, 5, 5, Some(4));

        // Peer 1 announces the full chain [1,2,3,4,5] (tip = block 5).
        let pid = PeerId(1);
        s.record_peer_tip(pid, pt(104, 5), 5, 1, h(1), 100, None);
        s.record_peer_tip(pid, pt(104, 5), 5, 2, h(2), 101, Some(h(1)));
        s.record_peer_tip(pid, pt(104, 5), 5, 3, h(3), 102, Some(h(2)));
        s.record_peer_tip(pid, pt(104, 5), 5, 4, h(4), 103, Some(h(3)));
        s.record_peer_tip(pid, pt(104, 5), 5, 5, h(5), 104, Some(h(4)));
        assert_eq!(s.peer_chains.get(&pid).unwrap().len(), 5);

        // First evaluation: no blacklist, so the whole chain is adopted.
        let mut fx = Vec::new();
        s.evaluate_and_fetch_internal(Instant::now(), &mut fx);

        // The adopted tip now spans all five blocks.
        assert_eq!(
            s.adopted_tip_hash,
            Some(h(5)),
            "the whole announced chain is adopted up to block 5"
        );
        assert_eq!(
            s.walk_ancestors_hybrid(h(5)).chain,
            vec![h(5), h(4), h(3), h(2), h(1)],
            "adopted tip has all 5 blocks in its ancestry"
        );

        // Block 3 gets blacklisted.
        s.chain_tree.update_blacklist(&vec![h(3)]);

        // Second evaluation: the peer chain is trimmed before block 3.
        let mut fx2 = Vec::new();
        s.evaluate_and_fetch_internal(Instant::now(), &mut fx2);

        // Block 2 becomes the adopted tip; blocks 3,4,5 are dropped.
        assert_eq!(
            s.adopted_tip_hash,
            Some(h(2)),
            "adopted tip drops back to block 2, before the blacklisted block 3"
        );
        // The rollback is minimal: a single rollback that re-anchors at block
        // 2's point, with no re-apply of the still-valid blocks 1 and 2 (no
        // deep rollback to Origin + replay).
        assert_eq!(fx2.len(), 1, "exactly one effect: the minimal rollback");
        match &fx2[0] {
            PraosEffect::ValidatorRollback { target } => {
                assert_eq!(*target, pt(101, 2), "roll back only to block 2's point");
            }
            other => panic!("expected a single ValidatorRollback, got {other:?}"),
        }
    }

    #[test]
    fn select_chain_rejects_fragment_inheriting_blacklisted_parent() {
        let mut s = fresh();
        for seed in 1..=5 {
            install_validated_block(
                &mut s,
                99 + seed as u64,
                seed,
                seed as u64,
                (seed > 1).then(|| seed - 1),
            );
        }
        s.adopted_tip_hash = Some(h(2));
        s.chain_tree.update_blacklist(&[h(3)]);

        // The peer's retained fragment starts *after* the directly-blacklisted
        // block: [4,5], with 4 -> 3. Exact-hash trimming alone misses it.
        let pid = PeerId(1);
        s.record_peer_tip(pid, pt(104, 5), 5, 4, h(4), 103, Some(h(3)));
        s.record_peer_tip(pid, pt(104, 5), 5, 5, h(5), 104, Some(h(4)));

        assert!(matches!(
            s.select_chain_once_impl(&HashSet::new()),
            SelectionDecision::NoBetterChain
        ));
    }

    #[test]
    fn pending_apply_on_blacklisted_branch_is_not_published() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        s.adopted_tip_hash = Some(h(1));
        s.chain_tree.update_blacklist(&[h(2)]);

        let fx = s.on_block_applied(pt(101, 2), Instant::now());
        assert!(
            !fx.iter().any(|effect| matches!(effect, PraosEffect::InjectBlock { .. })),
            "a queued Apply may finish, but a now-tainted block must not be re-offered"
        );
    }

    #[test]
    fn blacklisted_branch_is_not_submitted_for_validation() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        s.adopted_tip_hash = Some(h(1));
        s.queued_validator_tip = Some(h(1));
        s.chain_tree.update_blacklist(&[h(2)]);

        let mut fx = Vec::new();
        s.submit_for_validation_internal(pt(101, 2), vec![], Some(h(1)), &mut fx);

        assert!(fx.is_empty());
        assert_eq!(s.adopted_tip_hash, Some(h(1)));
        assert_eq!(s.queued_validator_tip, Some(h(1)));
    }

    // -- try_switch_to and walk_ancestors_hybrid -------------------------

    #[test]
    fn try_switch_to_self_returns_err_none() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        s.adopted_tip_hash = Some(h(1));
        assert!(matches!(s.try_switch_to(h(1)), Err(None)));
    }

    #[test]
    fn try_switch_to_rejects_blacklisted_descendant() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        install_validated_block(&mut s, 102, 3, 3, Some(2));
        s.adopted_tip_hash = Some(h(1));
        s.chain_tree.update_blacklist(&[h(2)]);

        assert!(matches!(s.try_switch_to(h(3)), Err(None)));
    }

    #[test]
    fn try_switch_to_unknown_returns_err_none() {
        let s = fresh();
        assert!(matches!(s.try_switch_to(h(99)), Err(None)));
    }

    #[test]
    fn walk_ancestors_hybrid_traverses_chain_tree() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        install_validated_block(&mut s, 102, 3, 3, Some(2));

        let walk = s.walk_ancestors_hybrid(h(3));
        assert_eq!(walk.chain, vec![h(3), h(2), h(1)]);
        assert!(walk.reached_origin.is_some());
    }

    #[test]
    fn walk_ancestors_hybrid_falls_back_to_block_cache() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        // Block 2 is cached but missing from chain_tree.
        s.block_cache.insert(
            h(2),
            CachedBlock {
                point: pt(101, 2),
                block_no: 2,
                prev_hash: Some(h(1)),
                header: vec![],
                body: vec![],
                announced_eb_hash: None,
                certified_eb: false,
            },
        );
        let walk = s.walk_ancestors_hybrid(h(2));
        assert_eq!(walk.chain, vec![h(2), h(1)]);
        assert!(walk.reached_origin.is_some());
    }

    #[test]
    fn walk_ancestors_hybrid_unknown_terminates() {
        let s = fresh();
        let walk = s.walk_ancestors_hybrid(h(99));
        assert_eq!(walk.chain, vec![h(99)]);
        assert!(walk.reached_origin.is_none());
    }

    // -- Periodic + retry paths ------------------------------------------

    #[test]
    fn retry_select_chain_evicts_stale_in_flight() {
        let mut s = fresh();
        let stale = Instant::now() - IN_FLIGHT_TTL - Duration::from_secs(1);
        s.in_flight.insert(pt(100, 1), stale);
        let _ = s.retry_select_chain(Instant::now());
        assert!(s.in_flight.is_empty());
    }

    #[test]
    fn force_rollback_reanchors_and_abandons_suffix() {
        // Deliberate self-reorg: roll back `depth` blocks, abandon the
        // suffix, and emit InjectRollback so the served chain mirrors it.
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        install_validated_block(&mut s, 101, 2, 2, Some(1));
        install_validated_block(&mut s, 102, 3, 3, Some(2));
        install_validated_block(&mut s, 103, 4, 4, Some(3));
        install_validated_block(&mut s, 104, 5, 5, Some(4));
        s.adopted_tip_hash = Some(h(5));
        s.last_validated_tip = Some(h(5));

        let fx = s.force_rollback(2); // 5 -> 3

        assert_eq!(s.adopted_tip_hash, Some(h(3)), "re-anchored 2 blocks back");
        assert_eq!(
            s.chain_tree.best_tip_hash(),
            Some(h(3)),
            "abandoned suffix pruned; best tip is the target"
        );
        assert!(
            s.chain_tree.block_number(&h(4)).is_none(),
            "block 4 abandoned"
        );
        assert!(
            s.chain_tree.block_number(&h(5)).is_none(),
            "block 5 abandoned"
        );
        // Cache and validated set must also drop the suffix, otherwise the
        // on_block_received dedup would block re-adoption when a peer
        // re-offers blocks 4/5.
        assert!(
            !s.block_cache.contains_key(&h(4)),
            "block 4 evicted from cache"
        );
        assert!(
            !s.block_cache.contains_key(&h(5)),
            "block 5 evicted from cache"
        );
        assert!(
            s.block_cache.contains_key(&h(3)),
            "target block kept in cache"
        );
        assert!(
            !s.validated.contains(&h(4)),
            "block 4 cleared from validated"
        );
        assert!(
            !s.validated.contains(&h(5)),
            "block 5 cleared from validated"
        );
        assert!(
            s.validated.contains(&h(3)),
            "target block kept in validated"
        );
        match fx.as_slice() {
            [PraosEffect::InjectRollback { target }] => assert_eq!(*target, pt(102, 3)),
            other => panic!("expected single InjectRollback to block 3, got {other:?}"),
        }

        // Too-deep / zero rollbacks are no-ops.
        assert!(s.force_rollback(0).is_empty());
        assert!(s.force_rollback(999).is_empty());
    }

    #[test]
    fn select_chain_trusts_intersection_anchor_within_k() {
        // Reconnect-handover: the peer is on a divergent fork; our fragment
        // doesn't reach the fork point and adopted_ancestors is truncated,
        // but the ChainSync intersection anchor points at a real block we
        // hold, within k.  Trust it and switch (WaitingForBlocks), don't
        // declare orphan.
        let mut s = fresh(); // k = 100
                             // Adopted tip = block 10, but its parent (9) is absent → ancestors(10)
                             // = {10} (truncated, as after pruning).
        install_validated_block(&mut s, 110, 10, 10, Some(9));
        s.adopted_tip_hash = Some(h(10));
        // A real block 5 we hold — the would-be common ancestor, reorg depth 5.
        install_validated_block(&mut s, 105, 5, 5, Some(4));

        let pid = PeerId(7);
        s.record_peer_intersection(pid, pt(105, 5), false, None); // anchor = block 5
                                                     // Peer fragment: divergent blocks 11, 12 (prev not in our ancestry).
        s.record_peer_tip(pid, pt(111, 11), 11, 11, h(11), 111, Some(h(99)));
        s.record_peer_tip(pid, pt(112, 12), 12, 12, h(12), 112, Some(h(11)));

        match s.select_chain_once(&HashSet::new()) {
            SelectionDecision::WaitingForBlocks {
                ancestor,
                anchor_point,
                ..
            } => {
                assert_eq!(ancestor, h(5), "trusts the intersection anchor as ancestor");
                assert_eq!(
                    anchor_point,
                    Some(pt(105, 5)),
                    "fetch range anchored at the intersection block"
                );
            }
            other => panic!("expected WaitingForBlocks (anchor-trust switch), got {other:?}"),
        }
    }

    #[test]
    fn select_chain_refuses_reorg_deeper_than_k() {
        // Same shape, but the intersection anchor is deeper than k below the
        // adopted tip → a settled-block reorg, which must be refused.
        let mut s = fresh(); // k = 100
        install_validated_block(&mut s, 300, 200, 200, Some(199));
        s.adopted_tip_hash = Some(h(200));
        install_validated_block(&mut s, 150, 50, 50, Some(49)); // depth 150 > k

        let pid = PeerId(7);
        s.record_peer_intersection(pid, pt(150, 50), false, None);
        s.record_peer_tip(pid, pt(301, 201), 201, 201, h(201), 301, Some(h(99)));

        assert!(
            matches!(
                s.select_chain_once(&HashSet::new()),
                SelectionDecision::OrphanCandidate { .. }
            ),
            "reorg of depth 150 > k=100 must be refused"
        );
    }

    #[test]
    fn retry_select_chain_keeps_fresh_in_flight() {
        let mut s = fresh();
        s.in_flight.insert(pt(100, 1), Instant::now());
        let _ = s.retry_select_chain(Instant::now());
        assert!(s.in_flight.contains_key(&pt(100, 1)));
    }

    #[test]
    fn on_block_fetch_failed_drops_in_flight() {
        let mut s = fresh();
        s.in_flight.insert(pt(100, 1), Instant::now());
        s.in_flight.insert(pt(101, 2), Instant::now());
        let now = Instant::now();
        let pid = PeerId(7);
        let _ = s.on_block_fetch_failed(pid, &pt(100, 1), &pt(101, 2), now);
        assert!(!s.in_flight.contains_key(&pt(100, 1)));
        assert!(!s.in_flight.contains_key(&pt(101, 2)));
        assert!(s.block_fetch_cooldown.contains_key(&pid));
    }

    #[test]
    fn block_fetch_cooldown_excludes_peer_from_selection() {
        let mut s = fresh();
        let pid = PeerId(3);
        s.block_fetch_cooldown
            .insert(pid, Instant::now() + Duration::from_secs(10));
        let mut fx = Vec::new();
        s.evaluate_and_fetch_internal(Instant::now(), &mut fx);
        // No fetch effects should target the cooled peer.  We can't
        // observe `skip` directly, but the cooldown's entry remains
        // (not yet expired) and `select_chain_once` would have been
        // called with it in `skip` — see `select_chain_skip_filters_peers`
        // for the underlying skip-set semantics.
        assert!(s.block_fetch_cooldown.contains_key(&pid));
    }

    // -- High-level handlers --------------------------------------------

    #[test]
    fn on_tip_advanced_better_peer_emits_fetch() {
        let mut s = fresh();
        let pid = PeerId(7);
        let fx = s.on_tip_advanced(
            pid,
            pt(100, 1),
            1,
            1,
            h(1),
            100,
            None,
            &[0xAA; 4],
            Instant::now(),
        );
        assert!(fx
            .iter()
            .any(|e| matches!(e, PraosEffect::FetchBlockRange { .. })));
    }

    #[test]
    fn deep_catch_up_does_not_refetch_in_flight_blocks() {
        // Regression: during catch-up, successive roll-forwards must fetch
        // only the new frontier block, not re-issue a range back to the
        // anchor.  The old behaviour re-fetched the whole not-yet-validated
        // backlog on every roll-forward, amplifying block traffic
        // super-linearly against a far-ahead peer.
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        s.adopted_tip_hash = Some(h(1));
        let now = Instant::now();
        let pid = PeerId(7);

        let range_of = |fx: &[PraosEffect]| {
            fx.iter().find_map(|e| match e {
                PraosEffect::FetchBlockRange { from, to, .. } => Some((from.clone(), to.clone())),
                _ => None,
            })
        };

        // First roll-forward: peer announces block 2 (prev = adopted block 1).
        let fx1 = s.on_tip_advanced(
            pid,
            pt(101, 2),
            2,
            2,
            h(2),
            101,
            Some(h(1)),
            &[0xAA; 4],
            now,
        );
        assert_eq!(
            range_of(&fx1),
            Some((pt(101, 2), pt(101, 2))),
            "first roll-forward fetches block 2"
        );
        assert!(s.in_flight.contains_key(&pt(101, 2)));

        // Second roll-forward BEFORE block 2 validates: peer announces block
        // 3 (prev = block 2).  Block 2 is still in flight, so the new fetch
        // must cover only block 3 — not the overlapping range [2, 3].
        let fx2 = s.on_tip_advanced(
            pid,
            pt(102, 3),
            3,
            3,
            h(3),
            102,
            Some(h(2)),
            &[0xAA; 4],
            now,
        );
        assert_eq!(
            range_of(&fx2),
            Some((pt(102, 3), pt(102, 3))),
            "second fetch must not re-include the in-flight block 2"
        );
    }

    #[test]
    fn on_peer_disconnected_with_no_others_emits_no_effects() {
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(100, 1), 1, 1, h(1), 100, None);
        let fx = s.on_peer_disconnected(pid, Instant::now());
        assert!(fx.is_empty());
        assert!(!s.peer_chains.contains_key(&pid));
    }

    #[test]
    fn on_peer_rolled_back_truncates_and_re_evaluates() {
        let mut s = fresh();
        let pid = PeerId(7);
        s.record_peer_tip(pid, pt(100, 1), 1, 1, h(1), 100, None);
        s.record_peer_tip(pid, pt(101, 2), 2, 2, h(2), 101, Some(h(1)));
        let _ = s.on_peer_rolled_back(pid, &pt(100, 1), Instant::now());
        assert_eq!(s.peer_chains.get(&pid).unwrap().tip().unwrap().block_no, 1);
    }

    #[test]
    fn orphan_classification_pushes_re_intersect_and_clears_entries() {
        let mut s = fresh();
        install_validated_block(&mut s, 100, 1, 1, None);
        s.adopted_tip_hash = Some(h(1));

        let pid = PeerId(7);
        // Peer announces a block whose parent we've never heard of.
        let fx = s.on_tip_advanced(
            pid,
            pt(200, 99),
            5,
            5,
            h(99),
            200,
            Some(h(88)),
            &[0xAA; 4],
            Instant::now(),
        );
        assert!(fx
            .iter()
            .any(|e| matches!(e, PraosEffect::ReIntersect { peer_id } if *peer_id == pid)));
        // Entries cleared, peer placed on cooldown.
        assert!(s.peer_chains.get(&pid).unwrap().tip().is_none());
        assert!(s.orphan_cooldown.contains_key(&pid));
    }
}

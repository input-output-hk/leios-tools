//! Transaction mempool — sans-IO state machine.
//!
//! Holds pending transactions for inclusion in a block (RB body or EB
//! body) plus the per-peer "already advertised" sets that prevent
//! re-announcing the same tx to the same peer.  Bounded by a tx count
//! capacity; the oldest tx is evicted on overflow.
//!
//! Tx bodies live in two compartments under one roof:
//!
//! - `txs` — the FIFO queue of free txs, drained for the next RB body
//!   and advertised through TxSubmission.
//! - `eb_pinned` — bodies pinned because they're referenced by an EB
//!   that hasn't been settled yet.  Lookups (LeiosFetch BlockTxs server,
//!   the CIP-0164 `MissingTX` voting predicate) consult both
//!   transparently via [`MempoolState::has_tx`] /
//!   [`MempoolState::get_body_by_id`].
//!
//! Validation crosses this crate's boundary as an effect / response pair,
//! the same pattern Praos uses for block validation and Leios uses for
//! EB / vote validation:
//!
//! ```text
//!  on_tx_received(tx_id, body)    →  emit ValidateTx
//!                                    (wrapper validates)
//!  on_tx_validated(tx_id, size)   →  admit + (caller pulls advertise list)
//!  on_tx_validation_failed(...)   →  emit TxRejected
//! ```
//!
//! Locally-generated transactions skip the dance via
//! [`MempoolState::admit_validated`].

use crate::behaviour::tree::control::TxWithholdingPolicy;
use crate::peer::PeerId;
use crate::types::hex_prefix;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tracing::info;

static FLAG_ALLOW_DUPLICATE_TXS: AtomicBool = AtomicBool::new(false);

/// Set the process-wide mempool test flag at startup.
pub fn set_flag_allow_duplicate_txs(enabled: bool) {
    FLAG_ALLOW_DUPLICATE_TXS.store(enabled, Ordering::Relaxed);
}

/// Read the process-wide mempool test flag, which defaults to `false`.
pub fn flag_allow_duplicate_txs() -> bool {
    FLAG_ALLOW_DUPLICATE_TXS.load(Ordering::Relaxed)
}

/// Slot-window retention for EB-pinned bodies.  Holds wide enough that
/// every active voting / certification window stays serveable; pruned
/// entries are dropped on every EB observation.
pub const DEFAULT_EB_RETENTION_SLOTS: u64 = 100;

/// Identifier for an Endorser Block: `(slot, hash)`.  The `hash` half
/// is a Blake2b-256 over the EB's wire bytes — the wrapper picks the
/// hash scheme and supplies it on every entry path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EbKey {
    pub slot: u64,
    pub hash: [u8; 32],
}

impl Display for EbKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.slot, hex_prefix(&self.hash))
    }
}

impl EbKey {
    pub fn new(slot: u64, hash: [u8; 32]) -> Self {
        Self { slot, hash }
    }
}

/// Opaque transaction identifier.  Conventionally Blake2b-256 of the
/// body, but this crate doesn't enforce that — the wrapper picks the hash
/// scheme and supplies it on every entry path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TxId(Arc<[u8; 32]>);

impl TxId {
    /// Copies slice bytes into the inner array.
    pub fn new_with_slice(bytes: &[u8; 32]) -> Self {
        Self(Arc::new(*bytes))
    }

    /// Moves array to inner one.
    pub fn new_with_array(bytes: [u8; 32]) -> Self {
        Self(Arc::new(bytes))
    }

    /// Return a short hex representation of the first 4 bytes.
    pub fn hex_short(&self) -> String {
        self.0
            .iter()
            .take(4)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    }

    pub fn get_bytes(&self) -> &[u8] {
        self.0.as_slice()
    }
}

#[derive(Debug, Clone, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct TxBody(Arc<[u8]>);

impl TxBody {
    pub fn new_with_vec(body: Vec<u8>) -> TxBody {
        TxBody(body.into())
    }

    pub fn new_with_slice(body: &[u8]) -> TxBody {
        TxBody(body.to_vec().into())
    }

    pub fn get_slice(&self) -> &[u8] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Blake2b-256 over arbitrary bytes. Matches the tx-id derivation used
    /// by the consensus layer: `blake2b_simd::Params::new().hash_length(32)`.
    pub fn get_blake2b_256(&self) -> [u8; 32] {
        let result = blake2b_simd::Params::new()
            .hash_length(32)
            .hash(self.get_slice());
        let mut out = [0u8; 32];
        out.copy_from_slice(result.as_bytes());
        out
    }

    pub fn get_blake2b_txid(&self) -> TxId {
        TxId::new_with_array(self.get_blake2b_256())
    }
}

/// Structure, which describes a transaction inside net-rs node.
#[derive(Debug, Clone, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct TxInfo {
    pub tx_id: TxId,
    pub body: TxBody,
    pub size: u32,
}

impl TxInfo {
    /// Build a `TxInfo` from raw bytes received from a peer.
    /// The tx_id is the `TxHash` (blake2b of the whole tx) — the id Leios EBs
    /// reference, and the node's internal mempool key. The canonical Praos `TxId`
    /// (body only) is derived separately at the TxSubmission wire boundary.
    pub fn new_with_body(body: TxBody) -> Arc<Self> {
        let hash = body.get_blake2b_256();
        let size = body.len() as u32;
        Arc::new(Self {
            tx_id: TxId::new_with_array(hash),
            body,
            size,
        })
    }
}

/// A transaction body the mempool is holding.
#[derive(Debug, Clone, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct MempoolTx {
    pub tx: Arc<TxInfo>,

    /// True if Tx is generated by the current node
    pub ours: bool,

    /// Slot of acceptance into mempool.
    pub slot: u64,
}

impl MempoolTx {
    pub fn id(&self) -> &TxId {
        &self.tx.tx_id
    }

    pub fn body(&self) -> &TxBody {
        &self.tx.body
    }

    pub fn size(&self) -> usize {
        self.tx.size as usize
    }
}

// ---------------------------------------------------------------------------
// Effect type
// ---------------------------------------------------------------------------

/// What the I/O layer should do as a result of a state mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MempoolEffect {
    /// Submit `body` to the wrapper's transaction validator.  When the
    /// validator returns, the wrapper calls
    /// [`MempoolState::on_tx_validated`] or
    /// [`MempoolState::on_tx_validation_failed`].
    ValidateTx { tx_id: TxId, body: TxBody },
    /// A tx was dropped before reaching the mempool (overflow,
    /// validation failure) or evicted from it.  Telemetry only — the
    /// wrapper forwards this to its events sink.
    TxRejected { tx_id: TxId, reason: TxRejectReason },
}

/// Why a tx was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxRejectReason {
    /// Mempool was at capacity; the oldest tx was evicted to admit a
    /// newly-validated tx.  The evicted tx_id is the one carried in
    /// the `TxRejected` effect.
    QueueFull,
    /// The wrapper's validator returned a failure.
    ValidationFailed(String),
    /// Already in the mempool or already pending validation; the
    /// duplicate body was discarded.
    AlreadyKnown,
    /// The tx was pinned under an EB whose manifest aged past the
    /// retention window (`eb_retention_slots` slots behind
    /// `max_eb_slot`).  No surviving manifest referenced this body, so
    /// it was released from `eb_pinned`.  Sim adapters map this to
    /// their `EBExpired` tx-loss reason.
    EbClosurePruned,
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// Transaction mempool.
///
/// Fields are `pub` for adapter inspection, matching the convention
/// of [`crate::praos::PraosState`] and [`crate::leios::LeiosState`].
/// Treat them as state-machine internals: prefer the public methods,
/// which preserve invariants.
pub struct MempoolState {
    // Bounded replay filter; conservative across rollback, like receipt-time pruning.
    applied: BTreeSet<TxId>,
    applied_order: VecDeque<TxId>,
    /// Admitted transactions in arrival order — the "free" pool drained
    /// for RB body inclusion.
    pub txs: VecDeque<MempoolTx>,
    /// Membership index over `txs`, kept in lockstep with every push /
    /// pop / retain so `contains` and `current_tx_ids` are `O(log n)`
    /// instead of a linear scan.
    pub tx_index: BTreeSet<TxId>,
    /// Sum of `tx.size` across `txs`.
    pub total_bytes: usize,
    /// Maximum transaction count for `txs`.
    pub capacity: usize,
    /// Per-peer "already advertised to this peer" set, so the
    /// TxSubmission server never re-announces the same tx to the same
    /// peer.
    pub peer_advertised: BTreeMap<PeerId, BTreeSet<TxId>>,
    /// Per-peer "still owed to this peer" set — the inverse partition of
    /// `peer_advertised` over the current mempool.  Lazily seeded on
    /// the first peer-facing call (peek or mark), then maintained by
    /// admit fan-out and pruned alongside `peer_advertised`.  Lets the
    /// TxSubmission server return in `O(log P)` when the peer is
    /// caught up, instead of scanning the entire mempool to find that
    /// out.
    pub peer_unannounced: BTreeMap<PeerId, BTreeSet<TxId>>,
    /// Bodies currently with the validator.  Cleared on
    /// `on_tx_validated` (body moves to `txs`) or
    /// `on_tx_validation_failed` (body dropped).
    pub pending_validation: BTreeMap<TxId, TxBody>,
    /// Per-EB ordered tx-hash list — the "EB Body" in CIP-0164 terms.
    /// Producers populate this from `produce_eb`; receivers from
    /// `record_eb_manifest` after decoding a fetched EB body.
    pub eb_manifests: BTreeMap<EbKey, Vec<TxId>>,
    /// EB-pinned bodies, keyed by `tx_id`.  A body lands here when the
    /// producer drains it into an EB (so it leaves `txs` but stays
    /// serveable) or when a receiver fetches it via LeiosFetch.  Drops
    /// out of the slot retention window prune away EBs whose manifests
    /// no longer reference a body in here.
    pub eb_pinned: BTreeMap<TxId, MempoolTx>,
    /// Highest EB slot observed.  Drives slot-window retention.
    pub max_eb_slot: u64,
    /// At most one applied chain tip can still have its EB certified by the
    /// next block. Retain its manifest and closure across arbitrarily long
    /// slot gaps, independently of newer out-of-order EB announcements.
    protected_chain_tip_eb: Option<EbKey>,
    /// EB retention window in slots.  Manifests + pinned bodies older
    /// than `max_eb_slot - eb_retention_slots` are evicted on every
    /// `record_eb_manifest` / `produce_eb` call.
    pub eb_retention_slots: u64,
    /// The full control signal applied by the BT tick each slot
    /// (`apply_control`). Honest by default; actuators read it instead of
    /// calling behaviour hooks.
    pub control: crate::behaviour::tree::control::ControlSignal,
    pub control_stats: [usize; 2],
}

/// Snapshot of the sizes of every internal mempool collection, plus the
/// byte pools that dominate its footprint (`total_bytes` for the free
/// pool, `eb_pinned_bytes` for the EB-pinned pool).  Mirrors
/// `PraosStateSizes`; emitted per slot via telemetry so mempool memory
/// can be plotted independently of run length — the free/EB-pinned byte
/// pools are the mempool's real footprint and were previously invisible
/// to the structured `MemorySizes` event.
#[derive(Debug, Clone, Serialize)]
pub struct MempoolStateSizes {
    /// Free-pool transaction count (`txs`).
    pub txs: usize,
    /// Membership index size (`tx_index`).
    pub tx_index: usize,
    /// Bytes held in the free pool.
    pub total_bytes: usize,
    /// Free-pool count ceiling (FIFO eviction above this).
    pub capacity: usize,
    /// Peers with a non-empty advertised set.
    pub peer_advertised: usize,
    /// Total advertised-set entries across all peers.
    pub peer_advertised_total: usize,
    /// Largest single-peer advertised set.
    pub peer_advertised_max: usize,
    /// Peers with a non-empty owed set.
    pub peer_unannounced: usize,
    /// Total owed-set entries across all peers.
    pub peer_unannounced_total: usize,
    /// Largest single-peer owed set.
    pub peer_unannounced_max: usize,
    /// Bodies currently with the validator.
    pub pending_validation: usize,
    /// Retained EB manifests.
    pub eb_manifests: usize,
    /// Total tx-hash entries across all retained manifests.
    pub eb_manifest_entries_total: usize,
    /// EB-pinned body count.
    pub eb_pinned: usize,
    /// Bytes held by EB-pinned bodies — untracked before this and the
    /// first place to look when node RSS climbs.
    pub eb_pinned_bytes: usize,
}

impl MempoolState {
    pub fn new(capacity: usize) -> Self {
        Self::new_with_eb_retention(capacity, DEFAULT_EB_RETENTION_SLOTS)
    }

    /// Construct with an explicit EB-body retention window.
    pub fn new_with_eb_retention(capacity: usize, eb_retention_slots: u64) -> Self {
        Self {
            txs: VecDeque::new(),
            applied: BTreeSet::new(),
            applied_order: VecDeque::new(),
            tx_index: BTreeSet::new(),
            total_bytes: 0,
            capacity,
            peer_advertised: BTreeMap::new(),
            peer_unannounced: BTreeMap::new(),
            pending_validation: BTreeMap::new(),
            eb_manifests: BTreeMap::new(),
            eb_pinned: BTreeMap::new(),
            max_eb_slot: 0,
            protected_chain_tip_eb: None,
            eb_retention_slots,
            control: crate::behaviour::tree::control::ControlSignal::default(),
            control_stats: [0; 2],
        }
    }

    /// Apply the per-slot [`ControlSignal`](crate::behaviour::tree::ControlSignal)
    /// produced by the BT tick, storing the mempool-domain slice. Called once
    /// per slot by the I/O wrapper.
    pub fn apply_control(&mut self, control: &crate::behaviour::tree::control::ControlSignal) {
        self.control = control.clone();
    }

    // -- Validation outcomes -----------------------------------------------

    /// Admit a tx that's already been validated externally — typically
    /// a locally-produced tx the wrapper has validated against its own
    /// ledger view, or a test fixture.
    ///
    /// `ours` records the provenance stamped onto [`MempoolTx::ours`]:
    /// `true` for a tx this node generated, `false` for a peer-sent tx
    /// the wrapper validated inline.
    /// `slot` is the moment (=slot) of tx receiving/generating.
    ///
    /// If the tx is already held, it is rejected as `AlreadyKnown` —
    /// unless the process-wide duplicate-tx test flag is on, in which
    /// case the stored copy is kept, the id is re-owed to every peer
    /// (re-announcement), and no rejection is emitted so the caller's
    /// admit fan-out still announces it.
    pub fn admit_validated(
        &mut self,
        tx_id: TxId,
        body: TxBody,
        size: u32,
        slot: u64,
        ours: bool,
    ) -> Vec<MempoolEffect> {
        if self.contains(&tx_id) {
            if !flag_allow_duplicate_txs() {
                return vec![MempoolEffect::TxRejected {
                    tx_id,
                    reason: TxRejectReason::AlreadyKnown,
                }];
            }
            // Duplicate re-admission (duplicate-tx test flag on): keep
            // the stored copy — queueing a second body would desync `txs`
            // from `tx_index` (the first drain or eviction drops the id
            // while a copy is still queued, and the duplicate can satisfy
            // `peek_unannounced_for_peer`'s early return, starving another
            // owed tx).  Re-announcement only needs the id re-owed to every
            // peer.
            for set in self.peer_unannounced.values_mut() {
                set.insert(tx_id.clone());
            }
            return Vec::new();
        }
        // If a validation was in flight for this id, drop it — the
        // local admission supersedes.
        self.pending_validation.remove(&tx_id);
        self.admit_internal(tx_id, body, size, slot, ours)
    }

    // -- Block lifecycle ---------------------------------------------------

    /// A block was applied — the listed txs are now on-chain.  Drops
    /// them from the mempool (their inputs are spent).  No-op for ids
    /// not in the mempool.
    pub fn on_block_applied(&mut self, eb_key: &Option<EbKey>, included_tx_ids: &[TxId]) {
        if included_tx_ids.is_empty() {
            let eb_key = eb_key
                .map(|k| k.to_string())
                .unwrap_or("(none)".to_string());
            info!(
                "Applying EB {eb_key}: empty EB, {} remaining txs in mempool",
                self.txs.len()
            );
            return;
        }

        for id in included_tx_ids {
            if self.applied.insert(id.clone()) {
                self.applied_order.push_back(id.clone());
                // Enforce the bound per insertion, including large remote blocks.
                if self.applied_order.len() > 65_536 {
                    if let Some(old) = self.applied_order.pop_front() {
                        self.applied.remove(&old);
                    }
                }
            }
            self.pending_validation.remove(id);
        }
        let included: BTreeSet<&TxId> = included_tx_ids.iter().collect();
        let before = self.txs.len();
        self.txs.retain(|tx| !included.contains(&tx.id()));
        let after = self.txs.len();
        if after != before {
            for tx_id in included_tx_ids {
                self.tx_index.remove(tx_id);
            }
            self.total_bytes = self.txs.iter().map(|tx| tx.size()).sum();
            for tx_id in included_tx_ids {
                self.prune_from_peer_sets(tx_id);
            }
        }
        let eb_key = eb_key
            .map(|k| k.to_string())
            .unwrap_or("(none)".to_string());
        info!(
            "Applying EB {eb_key}: has {} txs, removed {} txs from mempool, {after} remaining txs",
            included_tx_ids.len(),
            before as i64 - after as i64
        );
    }

    /// A block was rolled back.  Mempool entries that were dropped on
    /// `on_block_applied` stay dropped. The bounded replay filter deliberately
    /// survives rollback, matching conservative receipt-time pruning. Re-admission
    /// is possible after 65,536 distinct later applied IDs evict the marker.
    /// A ledger-aware rollback/revalidation policy is outside this pool's scope.
    /// No-op today; here for parity with the Praos / Leios surface
    /// and to give wrappers a hook for future re-admit logic.
    pub fn on_block_rolled_back(&mut self) {}

    // -- Peer lifecycle ----------------------------------------------------

    /// Drop per-peer advertised state on disconnect.
    pub fn forget_peer(&mut self, peer_id: PeerId) {
        self.peer_advertised.remove(&peer_id);
        self.peer_unannounced.remove(&peer_id);
    }

    // -- Pure queries ------------------------------------------------------

    /// All admitted tx ids.  Used by the Leios layer's MissingTX
    /// voting predicate (via the snapshot the wrapper passes into
    /// `LeiosState::on_slot`).
    pub fn current_tx_ids(&self) -> BTreeSet<TxId> {
        self.tx_index.clone()
    }

    /// True iff `tx_id` is in the mempool.
    pub fn contains(&self, tx_id: &TxId) -> bool {
        self.tx_index.contains(tx_id)
    }

    /// Look up a tx by its id across both compartments — the EB-pinned
    /// pool (an indexed `O(log n)` map) and the free FIFO pool.  The
    /// indexed pool is checked first so pinned lookups avoid the linear
    /// scan over `txs`; the free-pool scan only runs when the id isn't
    /// pinned.  Mempool sizes this prototype targets keep it acceptable.
    fn get_record_by_id(&self, tx_id: &TxId) -> Option<MempoolTx> {
        if let Some(record) = self.eb_pinned.get(tx_id) {
            return Some(record.clone());
        }
        self.txs.iter().find(|tx| tx.id() == tx_id).cloned()
    }

    /// Look up a tx body by id.
    pub fn get_body_by_id(&self, id: &TxId) -> Option<TxBody> {
        self.get_record_by_id(id)
            .map(|record| record.body().clone())
    }

    /// Check current transaction WRT filtering rules.
    /// Return true if the tx should remain; false if it should not be transmitted.
    pub fn filter_transaction(
        &self,
        current_slot: u64,
        tx_id: &TxId,
        is_leios_fetch: bool,
    ) -> bool {
        let (delay, only_ours, tx_submission, tx_fetch) =
            if let TxWithholdingPolicy::WithholdTxs {
                withholding_slots: delay_for_slots,
                tx_producer_only: only_ours,
                withhold_tx_submission: tx_submission,
                withhold_leios_fetch: tx_fetch,
            } = &self.control.mempool.tx_withholding_filter
            {
                (*delay_for_slots, *only_ours, *tx_submission, *tx_fetch)
            } else {
                return true;
            };

        // Retain transaction, if the protocol is not withheld
        if (is_leios_fetch && !tx_fetch) || (!is_leios_fetch && !tx_submission) {
            return true;
        }

        let Some(record) = self.get_record_by_id(tx_id) else {
            tracing::warn!(
                "filter_transaction: transaction {} not found in mempool",
                tx_id.hex_short()
            );

            // TODO: proper filter
            return true;
        };
        let generator_applicable = record.ours || !only_ours;
        // If delay = 0, then no delay is applicable, no filtering
        let delay_applicable = current_slot.saturating_sub(record.slot) < delay;

        // If delay and generator are applicable -- withhold tx from submitting
        let pass_tx = !(generator_applicable && delay_applicable);
        pass_tx
    }

    /// Return up to `max_count` txs not yet advertised to `peer_id`,
    /// moving each one from the per-peer "owed" set into the per-peer
    /// "advertised" set so subsequent calls skip them.  Hot path under
    /// TxSubmission pull traffic — when the peer is caught up the
    /// per-peer owed set is empty and the call returns in `O(log P)`
    /// (the BTreeMap lookup) without touching `self.txs`.
    pub fn peek_unannounced_for_peer(
        &mut self,
        peer_id: PeerId,
        max_count: usize,
        current_slot: u64,
    ) -> Vec<MempoolTx> {
        self.ensure_peer_registered(peer_id);

        let mut control_stats = [0usize; 2];
        let to_send: Vec<TxId> = {
            let unann = self
                .peer_unannounced
                .get(&peer_id)
                .expect("ensure_peer_registered");

            if unann.is_empty() || max_count == 0 {
                return Vec::new();
            }

            unann
                .iter()
                .filter(|tx| {
                    let leave = self.filter_transaction(current_slot, tx, false);
                    control_stats[leave as usize] += 1;
                    leave
                })
                .take(max_count)
                .cloned()
                .collect()
        };
        for leave in [true, false] {
            self.control_stats[leave as usize] += control_stats[leave as usize];
        }

        let unann = self
            .peer_unannounced
            .get_mut(&peer_id)
            .expect("ensure_peer_registered");

        for id in &to_send {
            unann.remove(id);
        }
        let advertised = self.peer_advertised.entry(peer_id).or_default();
        for id in &to_send {
            advertised.insert(id.clone());
        }
        // Resolve bodies.  One scan over the free pool collects every
        // id present there; eb-pinned bodies fill in for ids that have
        // already drained out of `txs` into an EB closure.  The scan
        // only runs when the owed set was non-empty — under steady
        // TxSubmission traffic with a caught-up peer this branch
        // doesn't execute at all.
        let wanted: BTreeSet<&TxId> = to_send.iter().collect();
        let mut result = Vec::with_capacity(to_send.len());
        for tx in &self.txs {
            if wanted.contains(tx.id()) {
                result.push(tx.clone());
                if result.len() == to_send.len() {
                    return result;
                }
            }
        }
        for id in &to_send {
            if result.iter().any(|tx| tx.id() == id) {
                continue;
            }
            if let Some(tx) = self.eb_pinned.get(id) {
                result.push(tx.clone());
            }
        }
        result
    }

    /// Mark `tx_id` as advertised to `peer_id`.  Returns `true` iff the
    /// peer hadn't previously been told about `tx_id` (the caller still
    /// needs to send the tx body to that peer).  Used by the
    /// admit-fan-out path to announce a single just-admitted tx to
    /// every connected peer in `O(log N)` per peer.
    pub fn mark_announced_to_peer(
        &mut self,
        peer_id: PeerId,
        tx_id: &TxId,
        current_slot: u64,
    ) -> bool {
        self.ensure_peer_registered(peer_id);

        if !self.filter_transaction(current_slot, tx_id, false) {
            return false;
            // TODO: if transaction is filtered, should we announce it later, when filter dropped?
        }

        let was_owed = self
            .peer_unannounced
            .get_mut(&peer_id)
            .expect("ensure_peer_registered")
            .remove(tx_id);

        if was_owed {
            self.peer_advertised
                .entry(peer_id)
                .or_default()
                .insert(tx_id.clone());
        }
        was_owed
    }

    /// Drain txs from the front of the queue up to `max_bytes`.  At
    /// least one tx is always returned if the queue is non-empty,
    /// even if it exceeds `max_bytes` on its own.  Used for RB body
    /// production.
    pub fn drain_up_to(&mut self, max_bytes: usize) -> Vec<MempoolTx> {
        let mut result = Vec::new();
        let mut bytes = 0usize;
        while let Some(front) = self.txs.front() {
            let next_bytes = bytes + front.size();
            if next_bytes > max_bytes && !result.is_empty() {
                break;
            }
            let tx = self.txs.pop_front().unwrap();
            self.tx_index.remove(tx.id());
            bytes = next_bytes;
            self.total_bytes -= tx.size();
            result.push(tx);
            if bytes >= max_bytes {
                break;
            }
        }
        for tx in &result {
            self.prune_from_peer_sets(tx.id());
        }
        result
    }

    /// Drain a FIFO prefix of eligible transactions. Preserve the ordinary
    /// first-oversize rule and stop at the first eligible entry that won't fit.
    pub(crate) fn drain_eligible(
        &mut self,
        max_bytes: usize,
        excluded: &BTreeSet<TxId>,
    ) -> Vec<MempoolTx> {
        if excluded.is_empty() {
            return self.drain_up_to(max_bytes);
        }
        let mut selected = Vec::new();
        let mut bytes = 0;
        let mut full = false;
        self.txs.retain(|tx| {
            if full || excluded.contains(tx.id()) {
                return true;
            }
            if !selected.is_empty() && tx.size() > max_bytes.saturating_sub(bytes) {
                full = true;
                return true;
            }
            selected.push(tx.clone());
            bytes += tx.size();
            full = bytes >= max_bytes;
            false
        });
        self.total_bytes -= bytes;
        for tx in &selected {
            self.tx_index.remove(tx.id());
            self.prune_from_peer_sets(tx.id());
        }
        selected
    }

    /// Drain everything (for EB overflow path).
    pub fn drain_all(&mut self) -> Vec<MempoolTx> {
        self.total_bytes = 0;
        let drained: Vec<MempoolTx> = self.txs.drain(..).collect();
        self.tx_index.clear();
        for tx in &drained {
            self.prune_from_peer_sets(tx.id());
        }
        drained
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn len(&self) -> usize {
        self.txs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.txs.is_empty()
    }

    /// Snapshot the sizes of every internal collection plus the free and
    /// EB-pinned byte pools.  Used by adapters to emit per-slot telemetry
    /// (the structured `MemorySizes` event) and by `log_state_sizes` for
    /// the periodic info line.
    pub fn state_sizes(&self) -> MempoolStateSizes {
        let peer_advertised_total: usize = self.peer_advertised.values().map(|s| s.len()).sum();
        let peer_advertised_max: usize = self
            .peer_advertised
            .values()
            .map(|s| s.len())
            .max()
            .unwrap_or(0);
        let peer_unannounced_total: usize = self.peer_unannounced.values().map(|s| s.len()).sum();
        let peer_unannounced_max: usize = self
            .peer_unannounced
            .values()
            .map(|s| s.len())
            .max()
            .unwrap_or(0);
        let eb_manifest_entries_total: usize = self.eb_manifests.values().map(|v| v.len()).sum();
        let eb_pinned_bytes: usize = self.eb_pinned.values().map(|tx| tx.size()).sum();
        MempoolStateSizes {
            txs: self.txs.len(),
            tx_index: self.tx_index.len(),
            total_bytes: self.total_bytes,
            capacity: self.capacity,
            peer_advertised: self.peer_advertised.len(),
            peer_advertised_total,
            peer_advertised_max,
            peer_unannounced: self.peer_unannounced.len(),
            peer_unannounced_total,
            peer_unannounced_max,
            pending_validation: self.pending_validation.len(),
            eb_manifests: self.eb_manifests.len(),
            eb_manifest_entries_total,
            eb_pinned: self.eb_pinned.len(),
            eb_pinned_bytes,
        }
    }

    /// Emit an `info!` line summarising the sizes of every internal
    /// collection.  Used by adapters to monitor memory growth — if any
    /// collection grows without bound across consecutive lines, that's
    /// the leak.
    pub fn log_state_sizes(&self, node_id: &str) {
        let s = self.state_sizes();
        info!(
            node_id,
            txs = s.txs,
            tx_index = s.tx_index,
            total_bytes = s.total_bytes,
            capacity = s.capacity,
            peer_advertised = s.peer_advertised,
            peer_advertised_total = s.peer_advertised_total,
            peer_advertised_max = s.peer_advertised_max,
            peer_unannounced = s.peer_unannounced,
            peer_unannounced_total = s.peer_unannounced_total,
            peer_unannounced_max = s.peer_unannounced_max,
            pending_validation = s.pending_validation,
            eb_manifests = s.eb_manifests,
            eb_manifest_entries_total = s.eb_manifest_entries_total,
            eb_pinned = s.eb_pinned,
            eb_pinned_bytes = s.eb_pinned_bytes,
            "mempool state sizes"
        );
    }

    // -- EB body management ------------------------------------------------

    /// Producer-side: drain the first `count` free txs, pin their
    /// bodies under the new EB key, and return the manifest (ordered
    /// tx-hash list) for the wrapper to encode into the EB's wire
    /// bytes.  The remaining free txs stay in the mempool for the
    /// next RB.  The pinned bodies stay serveable via LeiosFetch and
    /// visible to the `MissingTX` voting predicate.
    ///
    /// `count` must come from `BodyPath::manifest.len()` — pairing the
    /// size-capped manifest selection with a matching prefix drain.
    ///
    /// Returns the manifest and any `TxRejected{EbClosurePruned}`
    /// effects emitted when older EB closures aged out of the
    /// retention window.
    pub fn produce_eb(&mut self, eb_key: EbKey, count: usize) -> (Vec<TxId>, Vec<MempoolEffect>) {
        let take = count.min(self.txs.len());
        let mut drained: Vec<MempoolTx> = Vec::with_capacity(take);
        for _ in 0..take {
            let tx = self.txs.pop_front().expect("checked len");
            self.tx_index.remove(tx.id());
            self.total_bytes -= tx.size();
            // Drained txs leave the free pool and become EB-pinned; the
            // chain commits them, so they no longer need re-advertising
            // via TxSubmission.  Without this prune, every peer's
            // advertised-tx set grows unboundedly across the lifetime
            // of the producer.
            self.prune_from_peer_sets(tx.id());
            drained.push(tx);
        }
        let manifest: Vec<TxId> = drained.iter().map(|tx| tx.id().clone()).collect();
        let mut ours_cnt = 0;
        for tx in drained {
            ours_cnt += tx.ours as usize;
            self.eb_pinned.entry(tx.id().clone()).or_insert(tx);
        }
        info!(
            "Inserting (locally produced) manifest {eb_key} with {} txs ({} ours, {} non-ours)",
            manifest.len(),
            ours_cnt,
            manifest.len() - ours_cnt
        );
        self.eb_manifests.insert(eb_key, manifest.clone());
        let fx = self.bump_eb_slot(eb_key.slot);
        (manifest, fx)
    }

    /// Commit an explicitly selected manifest, which need not be a FIFO prefix.
    /// Preserve excluded entries and pinned bodies. The caller holds exclusive
    /// access between selection and this operation.
    pub fn produce_selected_eb(&mut self, eb_key: EbKey, manifest: &[TxId]) -> Vec<MempoolEffect> {
        self.pin_eb_transactions(&eb_key, manifest);
        let selected: BTreeSet<&TxId> = manifest.iter().collect();
        self.txs.retain(|tx| !selected.contains(tx.id()));
        for id in manifest {
            self.tx_index.remove(id);
            self.prune_from_peer_sets(id);
        }
        self.total_bytes = self.txs.iter().map(|tx| tx.size()).sum();
        self.record_eb_manifest(eb_key, manifest.to_vec())
    }

    /// Protect the applied chain tip's EB until its immediate child has
    /// finished application. The caller must apply the parent's transactions
    /// before moving this protection to the child (or clearing it). Only one
    /// closure is exempt from slot retention, so idle chains do not grow it.
    pub fn protect_chain_tip_eb(&mut self, eb_key: Option<EbKey>) -> Vec<MempoolEffect> {
        self.protected_chain_tip_eb = eb_key;
        self.prune_eb_slot_window()
    }

    /// Receiver-side: register the manifest of an EB whose body bytes
    /// the wrapper has just decoded.  Bodies arrive separately via
    /// `merge_eb_body` as LeiosFetch responses come in.  No-op if a
    /// manifest is already recorded for this `eb_key` (first writer
    /// wins — manifests are content-addressed via the EB hash).
    ///
    /// Returns any `TxRejected{EbClosurePruned}` effects emitted when
    /// older EB closures aged out of the retention window.
    pub fn record_eb_manifest(&mut self, eb_key: EbKey, manifest: Vec<TxId>) -> Vec<MempoolEffect> {
        self.eb_manifests.entry(eb_key).or_insert(manifest);
        self.bump_eb_slot(eb_key.slot)
    }

    pub fn pin_eb_transactions(&mut self, _eb_key: &EbKey, manifest: &[TxId]) {
        for to_pin in manifest {
            let Some(body) = self.txs.iter().find(|tx| tx.id() == to_pin) else {
                continue;
            };

            self.eb_pinned
                .entry(to_pin.clone())
                .or_insert_with(|| body.clone());
        }
    }

    /// Receiver-side: insert a body fetched via LeiosFetch.  `tx_id`
    /// must be the integrity-verified Blake2b-256 of `body` — the
    /// wrapper hashes incoming bodies and matches against the manifest
    /// before calling here.  No-op if the tx is already known via
    /// `txs` or `eb_pinned`.
    /// `slot` is the slot when tx was generated/received by the node.
    pub fn merge_eb_body(&mut self, tx: Arc<TxInfo>, ours: bool, slot: u64) {
        if self.contains(&tx.tx_id) || self.eb_pinned.contains_key(&tx.tx_id) {
            return;
        }
        self.eb_pinned
            .insert(tx.tx_id.clone(), MempoolTx { tx, ours, slot });
    }

    /// True iff the body for `tx_id` is locally available — either
    /// in the free FIFO pool or pinned under an EB.  Used by the
    /// CIP-0164 `MissingTX` voting predicate.
    pub fn has_tx(&self, tx_id: &TxId) -> bool {
        self.contains(tx_id) || self.eb_pinned.contains_key(tx_id)
    }

    /// Manifest (ordered tx-hash list) for the given EB, if recorded.
    pub fn get_eb_manifest(&self, eb_key: &EbKey) -> Option<&[TxId]> {
        self.eb_manifests.get(eb_key).map(Vec::as_slice)
    }

    /// Resolve a bitmap-of-indices request for an EB's bodies.
    /// Returns `None` if the EB's manifest isn't recorded; otherwise
    /// returns bodies for every requested index whose body is locally
    /// resolvable.  Out-of-range indices and indices whose body is
    /// missing are silently dropped (partial response).
    pub fn get_eb_bodies<I>(&self, eb_key: &EbKey, indices: I) -> Option<Vec<TxBody>>
    where
        I: IntoIterator<Item = u32>,
    {
        let manifest = self.eb_manifests.get(eb_key)?;
        let bodies: Vec<TxBody> = indices
            .into_iter()
            .filter_map(|i| {
                let tx_id = manifest.get(i as usize)?;
                self.get_body_by_id(tx_id)
            })
            .collect();
        Some(bodies)
    }

    /// Manifest indices whose body is **not** locally available.
    /// Drives a receiver's outgoing `LeiosFetch BlockTxs` bitmap.
    pub fn missing_eb_indices(&self, eb_key: &EbKey) -> Vec<u32> {
        let Some(manifest) = self.eb_manifests.get(eb_key) else {
            return Vec::new();
        };
        manifest
            .iter()
            .enumerate()
            .filter(|(_, id)| !self.has_tx(id))
            .map(|(i, _)| i as u32)
            .collect()
    }

    // -- Internal helpers --------------------------------------------------

    fn bump_eb_slot(&mut self, slot: u64) -> Vec<MempoolEffect> {
        self.max_eb_slot = self.max_eb_slot.max(slot);
        self.prune_eb_slot_window()
    }

    /// Drop EB manifests older than the retention window.  Pinned
    /// bodies that no surviving manifest references are released too —
    /// otherwise the producer's drain-into-EB path would leak them
    /// forever.  Each released body produces an `EbClosurePruned`
    /// `TxRejected` effect so consumers can record the tx loss.
    fn prune_eb_slot_window(&mut self) -> Vec<MempoolEffect> {
        let cutoff = self.max_eb_slot.saturating_sub(self.eb_retention_slots);
        if cutoff == 0 {
            return Vec::new();
        }
        let protected = self.protected_chain_tip_eb;
        self.eb_manifests
            .retain(|key, _| key.slot >= cutoff || Some(*key) == protected);
        let still_referenced: BTreeSet<TxId> = self
            .eb_manifests
            .values()
            .flat_map(|m| m.iter().cloned())
            .collect();
        let mut fx = Vec::new();
        self.eb_pinned.retain(|id, _| {
            if still_referenced.contains(id) {
                true
            } else {
                fx.push(MempoolEffect::TxRejected {
                    tx_id: id.clone(),
                    reason: TxRejectReason::EbClosurePruned,
                });
                false
            }
        });
        fx
    }

    fn admit_internal(
        &mut self,
        tx_id: TxId,
        body: TxBody,
        size: u32,
        slot: u64,
        ours: bool,
    ) -> Vec<MempoolEffect> {
        if self.applied.contains(&tx_id) {
            return vec![MempoolEffect::TxRejected {
                tx_id,
                reason: TxRejectReason::AlreadyKnown,
            }];
        }
        let mut fx = Vec::new();
        if self.txs.len() >= self.capacity {
            if let Some(old) = self.txs.pop_front() {
                self.tx_index.remove(old.id());
                self.total_bytes -= old.size() as usize;
                let evicted_id = old.id().clone();
                self.prune_from_peer_sets(&evicted_id);
                tracing::debug!(
                    evicted = ?evicted_id.hex_short(),
                    capacity = self.capacity,
                    "mempool: evicting oldest tx to make room"
                );
                fx.push(MempoolEffect::TxRejected {
                    tx_id: evicted_id,
                    reason: TxRejectReason::QueueFull,
                });
            }
        }
        self.total_bytes += size as usize;
        self.tx_index.insert(tx_id.clone());
        // Fan the new id out into every known peer's "owed" set so the
        // next TxSubmission peek returns it without rescanning `txs`.
        for set in self.peer_unannounced.values_mut() {
            set.insert(tx_id.clone());
        }
        self.txs.push_back(MempoolTx {
            tx: Arc::new(TxInfo { tx_id, body, size }),
            ours,
            slot,
        });
        fx
    }

    fn prune_from_peer_sets(&mut self, tx_id: &TxId) {
        for set in self.peer_advertised.values_mut() {
            set.remove(tx_id);
        }
        for set in self.peer_unannounced.values_mut() {
            set.remove(tx_id);
        }
    }

    /// Seed the "owed" set for `peer_id` from the current mempool the
    /// first time the peer surfaces — the catch-up backlog any new
    /// connection inherits.  Cheap re-call: skips the clone once an
    /// entry exists.
    fn ensure_peer_registered(&mut self, peer_id: PeerId) {
        if !self.peer_unannounced.contains_key(&peer_id) {
            self.peer_unannounced.insert(peer_id, self.tx_index.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serialises every test that reads or flips the process-wide
    /// duplicate-tx flag.  `cargo test` runs this module's tests on
    /// several threads in one process, so an unguarded flip would leak
    /// into concurrently running flag-sensitive tests (e.g.
    /// `admit_validated_dedup_returns_already_known`).
    static FLAG_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Take the flag-test lock.  Tests that touch the flag hold this
    /// guard for their whole body.
    fn lock_flag() -> std::sync::MutexGuard<'static, ()> {
        FLAG_GUARD
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Enables the duplicate-tx flag for the rest of the scope and
    /// restores the default (off) on exit — also on panic, so a failed
    /// flag test cannot poison the other flag-sensitive tests.
    struct DuplicateTxFlagOn;

    impl DuplicateTxFlagOn {
        fn new() -> Self {
            set_flag_allow_duplicate_txs(true);
            DuplicateTxFlagOn
        }
    }

    impl Drop for DuplicateTxFlagOn {
        fn drop(&mut self) {
            set_flag_allow_duplicate_txs(false);
        }
    }

    #[test]
    fn flag_allow_duplicate_txs_defaults_to_false_and_can_be_enabled() {
        let _guard = lock_flag();
        assert!(!flag_allow_duplicate_txs());
        set_flag_allow_duplicate_txs(true);
        let enabled = flag_allow_duplicate_txs();
        set_flag_allow_duplicate_txs(false);
        assert!(enabled);
        assert!(!flag_allow_duplicate_txs());
    }

    /// Duplicate-tx flag on: re-admitting a held tx re-announces it — the
    /// id is re-owed to a peer that already saw it — while the pool keeps
    /// exactly one stored copy (no second `txs` entry, no double-counted
    /// bytes, no eviction of an unrelated oldest tx).
    #[test]
    fn admit_validated_duplicate_with_flag_reannounces_single_copy() {
        let _guard = lock_flag();
        let _flag = DuplicateTxFlagOn::new();
        let mut s = MempoolState::new(2);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 50);
        let peer = pid(0);
        // The pool is now at capacity; the peer has seen both txs.
        assert_eq!(s.peek_unannounced_for_peer(peer, 10, 0).len(), 2);
        assert!(s.peek_unannounced_for_peer(peer, 10, 0).is_empty());
        let (dup_id, dup_body, dup_sz) = tx(1, 100);
        // Admitted, not rejected: the caller's fan-out still announces.
        assert!(s
            .admit_validated(dup_id.clone(), dup_body, dup_sz, 0, false)
            .is_empty());
        // Single stored copy each; nothing evicted at capacity.
        assert_eq!(s.len(), 2);
        assert_eq!(s.total_bytes(), 150);
        assert_eq!(s.current_tx_ids().len(), 2);
        // The already-advertised peer is offered the tx again.
        let again = s.peek_unannounced_for_peer(peer, 10, 0);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].id(), &dup_id);
    }

    /// Duplicate-tx flag on: a duplicate re-admission must not satisfy a
    /// later `peek_unannounced_for_peer` with a second copy of the same
    /// tx — every owed id resolves to its own body.
    #[test]
    fn admit_validated_duplicate_with_flag_does_not_starve_owed_txs() {
        let _guard = lock_flag();
        let _flag = DuplicateTxFlagOn::new();
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        // Re-admit the front tx, then queue a second tx behind it.
        let (dup_id, dup_body, dup_sz) = tx(1, 100);
        assert!(s
            .admit_validated(dup_id, dup_body, dup_sz, 0, false)
            .is_empty());
        admit(&mut s, 2, 50);
        // Both owed ids resolve to distinct txs in one peek.
        let got = s.peek_unannounced_for_peer(pid(0), 10, 0);
        let ids: BTreeSet<&TxId> = got.iter().map(|t| t.id()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&TxId::new_with_slice(&[1u8; 32])));
        assert!(ids.contains(&TxId::new_with_slice(&[2u8; 32])));
    }

    /// A tx body arrived from the network.  If the mempool already
    /// holds it (or it's pending validation), emits `TxRejected` with
    /// `AlreadyKnown` and discards.  Otherwise records the body and
    /// emits `ValidateTx`; the wrapper validates and reports back via
    /// [`Self::on_tx_validated`] or [`Self::on_tx_validation_failed`].
    pub fn on_tx_received(
        pool: &mut MempoolState,
        tx_id: TxId,
        body: TxBody,
    ) -> Vec<MempoolEffect> {
        if pool.pending_validation.contains_key(&tx_id) || pool.contains(&tx_id) {
            return vec![MempoolEffect::TxRejected {
                tx_id,
                reason: TxRejectReason::AlreadyKnown,
            }];
        }
        pool.pending_validation.insert(tx_id.clone(), body.clone());
        vec![MempoolEffect::ValidateTx { tx_id, body }]
    }

    /// Validator confirmed the body for `tx_id` — admit it.  If the
    /// queue is at capacity, evicts the oldest tx and emits a
    /// `TxRejected { reason: QueueFull }` for it.  No-op if the
    /// tx_id wasn't pending validation.
    pub fn on_tx_validated(
        pool: &mut MempoolState,
        tx_id: TxId,
        size: u32,
        slot: u64,
    ) -> Vec<MempoolEffect> {
        let Some(body) = pool.pending_validation.remove(&tx_id) else {
            return Vec::new();
        };
        // Arrived over the network → not locally produced.
        pool.admit_internal(tx_id, body, size, slot, false)
    }

    /// Validator rejected `tx_id`.  Drops the pending body and emits
    /// `TxRejected { ValidationFailed }`.
    pub fn on_tx_validation_failed(
        pool: &mut MempoolState,
        tx_id: TxId,
        reason: String,
    ) -> Vec<MempoolEffect> {
        pool.pending_validation.remove(&tx_id);
        vec![MempoolEffect::TxRejected {
            tx_id,
            reason: TxRejectReason::ValidationFailed(reason),
        }]
    }

    #[test]
    fn apply_control_stores_mempool_domain_slice() {
        use crate::behaviour::tree::control::{ControlSignal, TxFilterPolicy};
        let mut s = MempoolState::new(10);
        assert_eq!(s.control.mempool.tx_filter, TxFilterPolicy::None);
        let mut cs = ControlSignal::default();
        cs.mempool.tx_filter = TxFilterPolicy::ChecksumThreshold {
            vote: 42,
            non_voting: 99,
            hide_eb_tx: true,
        };
        s.apply_control(&cs);
        assert_eq!(
            s.control.mempool.tx_filter,
            TxFilterPolicy::ChecksumThreshold {
                vote: 42,
                non_voting: 99,
                hide_eb_tx: true
            }
        );
    }

    fn pid(n: u64) -> PeerId {
        PeerId(n)
    }

    fn tx(id: u8, size: u32) -> (TxId, TxBody, u32) {
        (
            TxId::new_with_slice(&[id; 32]),
            TxBody::new_with_vec(vec![0u8; size as usize]),
            size,
        )
    }

    fn admit(state: &mut MempoolState, id: u8, size: u32) -> Vec<MempoolEffect> {
        let (tx_id, body, sz) = tx(id, size);
        state.admit_validated(tx_id, body, sz, 0, false)
    }

    /// Admit a tx with an explicit acceptance `slot` and `ours` provenance,
    /// so the announcement filter can be exercised end-to-end.
    fn admit_full(state: &mut MempoolState, id: u8, size: u32, slot: u64, ours: bool) {
        let (tx_id, body, sz) = tx(id, size);
        let _ = state.admit_validated(tx_id, body, sz, slot, ours);
    }

    /// Install a `WithholdTxSubmission` announcement-filter policy.
    fn apply_withhold(state: &mut MempoolState, withholding_slots: u64, tx_producer_only: bool) {
        use crate::behaviour::tree::control::{ControlSignal, TxWithholdingPolicy};
        let mut cs = ControlSignal::default();
        cs.mempool.tx_withholding_filter = TxWithholdingPolicy::WithholdTxs {
            withholding_slots,
            tx_producer_only,
            withhold_tx_submission: true,
            withhold_leios_fetch: false,
        };
        state.apply_control(&cs);
    }

    /// Build an `Arc<TxInfo>` with an explicit tx-id (which need not match
    /// the body hash), for exercising the receiver-side `merge_eb_body` path.
    fn eb_tx(tx_id: TxId, body: TxBody, size: u32) -> Arc<TxInfo> {
        Arc::new(TxInfo { tx_id, body, size })
    }

    #[test]
    fn state_sizes_reports_free_pool_count_and_bytes() {
        let mut s = MempoolState::new(10);
        assert_eq!(s.state_sizes().txs, 0);
        assert_eq!(s.state_sizes().total_bytes, 0);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 250);
        let sizes = s.state_sizes();
        assert_eq!(sizes.txs, 2);
        assert_eq!(sizes.tx_index, 2);
        assert_eq!(sizes.total_bytes, 350, "free-pool bytes = sum of tx sizes");
        assert_eq!(sizes.capacity, 10);
        // Nothing pinned under an EB yet.
        assert_eq!(sizes.eb_pinned, 0);
        assert_eq!(sizes.eb_pinned_bytes, 0);
    }

    // -- on_tx_received → ValidateTx dance ---------------------------------

    #[test]
    fn on_tx_received_emits_validate_tx() {
        let mut s = MempoolState::new(10);
        let (tx_id, body, _) = tx(1, 100);
        let fx = on_tx_received(&mut s, tx_id.clone(), body.clone());
        assert_eq!(fx.len(), 1);
        match &fx[0] {
            MempoolEffect::ValidateTx { tx_id: id, body: b } => {
                assert_eq!(*id, tx_id);
                assert_eq!(*b, body);
            }
            other => panic!("expected ValidateTx, got {other:?}"),
        }
        assert!(s.pending_validation.contains_key(&tx_id));
    }

    #[test]
    fn on_tx_received_dedup_pending_returns_already_known() {
        let mut s = MempoolState::new(10);
        let (tx_id, body, _) = tx(1, 100);
        let _ = on_tx_received(&mut s, tx_id.clone(), body.clone());
        // Second arrival while pending.
        let fx = on_tx_received(&mut s, tx_id.clone(), body);
        assert_eq!(fx.len(), 1);
        assert!(matches!(
            fx[0],
            MempoolEffect::TxRejected {
                reason: TxRejectReason::AlreadyKnown,
                ..
            }
        ));
    }

    #[test]
    fn on_tx_received_dedup_admitted_returns_already_known() {
        let mut s = MempoolState::new(10);
        let _ = admit(&mut s, 1, 100);
        let (tx_id, body, _) = tx(1, 100);
        let fx = on_tx_received(&mut s, tx_id, body);
        assert!(matches!(
            fx[0],
            MempoolEffect::TxRejected {
                reason: TxRejectReason::AlreadyKnown,
                ..
            }
        ));
    }

    #[test]
    fn on_tx_validated_admits_to_queue() {
        let mut s = MempoolState::new(10);
        let (tx_id, body, sz) = tx(1, 100);
        let _ = on_tx_received(&mut s, tx_id.clone(), body);
        let fx = on_tx_validated(&mut s, tx_id.clone(), sz, 0);
        assert!(fx.is_empty()); // no overflow → no effect
        assert_eq!(s.len(), 1);
        assert_eq!(s.total_bytes(), 100);
        assert!(!s.pending_validation.contains_key(&tx_id));
    }

    #[test]
    fn on_tx_validated_unknown_id_is_noop() {
        let mut s = MempoolState::new(10);
        let (tx_id, _, _) = tx(99, 0);
        let fx = on_tx_validated(&mut s, tx_id, 100, 0);
        assert!(fx.is_empty());
        assert_eq!(s.len(), 0);
    }

    #[test]
    fn on_tx_validation_failed_emits_rejected() {
        let mut s = MempoolState::new(10);
        let (tx_id, body, _) = tx(1, 100);
        let _ = on_tx_received(&mut s, tx_id.clone(), body);
        let fx = on_tx_validation_failed(&mut s, tx_id.clone(), "bad signature".into());
        assert_eq!(fx.len(), 1);
        match &fx[0] {
            MempoolEffect::TxRejected {
                tx_id: id,
                reason: TxRejectReason::ValidationFailed(msg),
            } => {
                assert_eq!(*id, tx_id);
                assert_eq!(msg, "bad signature");
            }
            other => panic!("expected TxRejected ValidationFailed, got {other:?}"),
        }
        assert!(!s.pending_validation.contains_key(&tx_id));
    }

    // -- Capacity / overflow -----------------------------------------------

    #[test]
    fn admit_evicts_oldest_at_capacity() {
        let mut s = MempoolState::new(3);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 200);
        admit(&mut s, 3, 300);
        assert_eq!(s.len(), 3);
        let fx = admit(&mut s, 4, 400);
        // tx 1 evicted.
        assert_eq!(fx.len(), 1);
        match &fx[0] {
            MempoolEffect::TxRejected {
                tx_id,
                reason: TxRejectReason::QueueFull,
            } => {
                assert_eq!(*tx_id, TxId::new_with_slice(&[1u8; 32]));
            }
            other => panic!("expected TxRejected QueueFull, got {other:?}"),
        }
        assert_eq!(s.len(), 3);
        assert_eq!(s.total_bytes(), 200 + 300 + 400);
    }

    // -- Block lifecycle ---------------------------------------------------

    #[test]
    fn applied_replay_filter_is_bounded_idempotent_and_conservative_on_rollback() {
        let mut pool = MempoolState::new(10);
        let ids: Vec<_> = (0u64..65_537)
            .map(|n| {
                let mut bytes = [0; 32];
                bytes[..8].copy_from_slice(&n.to_be_bytes());
                TxId::new_with_array(bytes)
            })
            .collect();
        pool.on_block_applied(&None, &ids);
        pool.on_block_applied(&None, &ids[1..]);
        assert_eq!(pool.applied.len(), 65_536);
        assert_eq!(pool.applied_order.len(), 65_536);
        assert!(!pool.applied.contains(&ids[0]));
        pool.on_block_rolled_back();
        pool.admit_validated(ids[1].clone(), TxBody::new_with_vec(vec![0]), 1, 1, false);
        assert!(pool.is_empty());
        pool.admit_validated(ids[0].clone(), TxBody::new_with_vec(vec![0]), 1, 1, false);
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn on_block_applied_removes_included_txs() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 200);
        admit(&mut s, 3, 300);
        let included = vec![
            TxId::new_with_slice(&[1u8; 32]),
            TxId::new_with_slice(&[3u8; 32]),
        ];
        s.on_block_applied(&Some(EbKey::new(0, [0u8; 32])), &included);
        assert_eq!(s.len(), 1);
        assert_eq!(
            s.txs.front().unwrap().id(),
            &TxId::new_with_slice(&[2u8; 32])
        );
        assert_eq!(s.total_bytes(), 200);
    }

    #[test]
    fn on_block_applied_empty_is_noop() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        s.on_block_applied(&Some(EbKey::new(0, [0u8; 32])), &[]);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn on_block_applied_unknown_ids_is_noop() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        s.on_block_applied(
            &Some(EbKey::new(0, [0u8; 32])),
            &[TxId::new_with_slice(&[99u8; 32])],
        );
        assert_eq!(s.len(), 1);
    }

    // -- Drains ------------------------------------------------------------

    #[test]
    fn drain_up_to_respects_byte_limit() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 200);
        admit(&mut s, 3, 300);
        let drained = s.drain_up_to(250);
        // Tx 1 (100) fits; tx 2 would push to 300 > 250 → stop.
        assert_eq!(drained.len(), 1);
        assert_eq!(s.len(), 2);
        assert_eq!(s.total_bytes(), 500);
    }

    #[test]
    fn drain_up_to_takes_at_least_one_even_if_oversize() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 1000);
        let drained = s.drain_up_to(500);
        // First tx exceeds limit but is still taken (avoids deadlock
        // when the next tx is bigger than max_bytes).
        assert_eq!(drained.len(), 1);
        assert!(s.is_empty());
    }

    #[test]
    fn drain_all_empties() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 200);
        let drained = s.drain_all();
        assert_eq!(drained.len(), 2);
        assert!(s.is_empty());
        assert_eq!(s.total_bytes(), 0);
    }

    // -- Per-peer advertised set -------------------------------------------

    #[test]
    fn peek_unannounced_returns_each_tx_once_per_peer() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 100);
        let peer = pid(0);
        let first = s.peek_unannounced_for_peer(peer, 10, 0);
        assert_eq!(first.len(), 2);
        let second = s.peek_unannounced_for_peer(peer, 10, 0);
        assert!(second.is_empty());
    }

    #[test]
    fn peek_unannounced_independent_per_peer() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        let to_a = s.peek_unannounced_for_peer(pid(0), 10, 0);
        let to_b = s.peek_unannounced_for_peer(pid(1), 10, 0);
        assert_eq!(to_a.len(), 1);
        assert_eq!(to_b.len(), 1);
    }

    #[test]
    fn admit_after_peek_returns_only_new_tx() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        let peer = pid(0);
        assert_eq!(s.peek_unannounced_for_peer(peer, 10, 0).len(), 1);
        admit(&mut s, 2, 100);
        let next = s.peek_unannounced_for_peer(peer, 10, 0);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].id(), &TxId::new_with_slice(&[2u8; 32]));
    }

    #[test]
    fn capacity_eviction_prunes_peer_sets() {
        let mut s = MempoolState::new(2);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 100);
        let peer = pid(0);
        let _ = s.peek_unannounced_for_peer(peer, 10, 0);
        admit(&mut s, 3, 100);
        let advertised = s.peer_advertised.get(&peer).unwrap();
        assert!(!advertised.contains(&TxId::new_with_slice(&[1u8; 32])));
        assert!(advertised.contains(&TxId::new_with_slice(&[2u8; 32])));
    }

    #[test]
    fn drain_up_to_prunes_peer_sets() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 100);
        let peer = pid(0);
        let _ = s.peek_unannounced_for_peer(peer, 10, 0);
        let _ = s.drain_up_to(10_000);
        assert!(s
            .peer_advertised
            .get(&peer)
            .map(|set| set.is_empty())
            .unwrap_or(true));
    }

    #[test]
    fn on_block_applied_prunes_peer_sets() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 100);
        let peer = pid(0);
        let _ = s.peek_unannounced_for_peer(peer, 10, 0);
        s.on_block_applied(
            &Some(EbKey::new(0, [0u8; 32])),
            &[TxId::new_with_slice(&[1u8; 32])],
        );
        let advertised = s.peer_advertised.get(&peer).unwrap();
        assert!(!advertised.contains(&TxId::new_with_slice(&[1u8; 32])));
        assert!(advertised.contains(&TxId::new_with_slice(&[2u8; 32])));
    }

    #[test]
    fn forget_peer_drops_state() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        let peer = pid(0);
        let _ = s.peek_unannounced_for_peer(peer, 10, 0);
        assert!(s.peer_advertised.contains_key(&peer));
        s.forget_peer(peer);
        assert!(!s.peer_advertised.contains_key(&peer));
    }

    // -- WithholdTxSubmission announcement filter --------------------------

    #[test]
    fn no_policy_announces_everything() {
        // Sanity baseline: with the default (None) policy the filter is a
        // no-op, so provenance and slot are irrelevant.
        let mut s = MempoolState::new(10);
        admit_full(&mut s, 1, 100, 0, true);
        admit_full(&mut s, 2, 100, 42, false);
        let out = s.peek_unannounced_for_peer(pid(0), 10, 0);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn withhold_suppresses_within_delay_window() {
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, 5, false);
        admit_full(&mut s, 1, 100, 0, true);
        // current_slot 3 is inside the 5-slot window (3 - 0 = 3 < 5) → withheld.
        assert!(s.peek_unannounced_for_peer(pid(0), 10, 3).is_empty());
    }

    #[test]
    fn withhold_boundary_slot_before_delay_is_still_withheld() {
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, 5, false);
        admit_full(&mut s, 1, 100, 0, true);
        // current_slot 4: 4 - 0 = 4 < 5 → still inside the window.
        assert!(s.peek_unannounced_for_peer(pid(0), 10, 4).is_empty());
    }

    #[test]
    fn withhold_announces_after_delay_lapses() {
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, 5, false);
        admit_full(&mut s, 1, 100, 0, true);
        // current_slot 5: 5 - 0 = 5 is NOT < 5 → the window has lapsed.
        let out = s.peek_unannounced_for_peer(pid(0), 10, 5);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id(), &TxId::new_with_slice(&[1u8; 32]));
    }

    #[test]
    fn withheld_tx_stays_owed_and_is_announced_on_a_later_peek() {
        // A tx withheld inside the window must remain in the per-peer owed
        // set so a later peek (after the delay) still announces it.
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, 5, false);
        admit_full(&mut s, 1, 100, 0, true);
        let peer = pid(0);
        assert!(s.peek_unannounced_for_peer(peer, 10, 2).is_empty());
        let out = s.peek_unannounced_for_peer(peer, 10, 5);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id(), &TxId::new_with_slice(&[1u8; 32]));
    }

    #[test]
    fn withhold_producer_only_skips_peer_txs() {
        // tx_producer_only = true → the filter applies only to txs this node
        // generated; peer txs are announced even inside the window.
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, 100, true);
        admit_full(&mut s, 1, 100, 0, false); // peer tx → announced
        admit_full(&mut s, 2, 100, 0, true); // our tx → withheld
        let out = s.peek_unannounced_for_peer(pid(0), 10, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id(), &TxId::new_with_slice(&[1u8; 32]));
    }

    #[test]
    fn withhold_not_producer_only_suppresses_peer_txs_too() {
        // tx_producer_only = false → the filter applies to every tx.
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, 100, false);
        admit_full(&mut s, 1, 100, 0, false); // peer tx → withheld
        admit_full(&mut s, 2, 100, 0, true); // our tx → withheld
        assert!(s.peek_unannounced_for_peer(pid(0), 10, 0).is_empty());
    }

    #[test]
    fn withhold_slots_max_never_announces() {
        // withholding_slots = u64::MAX → the window never lapses (doc claim).
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, u64::MAX, false);
        admit_full(&mut s, 1, 100, 0, true);
        assert!(s
            .peek_unannounced_for_peer(pid(0), 10, 1_000_000)
            .is_empty());
    }

    #[test]
    fn withhold_slots_zero_announces_immediately() {
        // withholding_slots = 0 → no slot is ever inside the window, so the
        // policy degenerates to no filtering (doc claim).
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, 0, false);
        admit_full(&mut s, 1, 100, 0, true);
        let out = s.peek_unannounced_for_peer(pid(0), 10, 0);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn withheld_txs_do_not_consume_max_count_budget() {
        // Behaviour change: `take(max_count)` runs *after* the filter, so a
        // withheld tx must not eat into the per-call announcement budget.
        let mut s = MempoolState::new(10);
        apply_withhold(&mut s, 100, true); // withhold only our own txs
                                           // The owed set iterates in ascending TxId order, so the two withheld
                                           // (ours) txs — ids 1 & 2 — are visited before any announceable peer
                                           // tx (ids 3, 4, 5).
        admit_full(&mut s, 1, 100, 0, true); // ours → withheld
        admit_full(&mut s, 2, 100, 0, true); // ours → withheld
        admit_full(&mut s, 3, 100, 0, false); // peer → announceable
        admit_full(&mut s, 4, 100, 0, false); // peer → announceable
        admit_full(&mut s, 5, 100, 0, false); // peer → announceable

        // With max_count = 2 the old take-then-filter order would consume the
        // budget on ids 1 & 2 and then filter them out, yielding nothing.
        // Filter-then-take instead returns the first two announceable txs.
        let out = s.peek_unannounced_for_peer(pid(0), 2, 0);
        let ids: Vec<TxId> = out.iter().map(|t| t.id().clone()).collect();
        assert_eq!(
            ids,
            vec![
                TxId::new_with_slice(&[3u8; 32]),
                TxId::new_with_slice(&[4u8; 32]),
            ]
        );
    }

    // -- admit_validated bypass --------------------------------------------

    #[test]
    fn admit_validated_skips_validation_dance() {
        let mut s = MempoolState::new(10);
        let (tx_id, body, sz) = tx(1, 100);
        let fx = s.admit_validated(tx_id.clone(), body, sz, 0, false);
        assert!(fx.is_empty());
        assert_eq!(s.len(), 1);
        assert!(s.contains(&tx_id));
    }

    #[test]
    fn admit_validated_dedup_returns_already_known() {
        let _guard = lock_flag();
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        let (tx_id, body, sz) = tx(1, 100);
        let fx = s.admit_validated(tx_id, body, sz, 0, false);
        assert!(matches!(
            fx[0],
            MempoolEffect::TxRejected {
                reason: TxRejectReason::AlreadyKnown,
                ..
            }
        ));
    }

    #[test]
    fn admit_validated_clears_pending_validation() {
        // If the same tx was already in flight via on_tx_received,
        // admit_validated supersedes — pending entry dropped.
        let mut s = MempoolState::new(10);
        let (tx_id, body, sz) = tx(1, 100);
        let _ = on_tx_received(&mut s, tx_id.clone(), body.clone());
        assert!(s.pending_validation.contains_key(&tx_id));
        let _ = s.admit_validated(tx_id.clone(), body, sz, 0, false);
        assert!(!s.pending_validation.contains_key(&tx_id));
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn admit_stamps_ours_and_gen_slot() {
        let mut s = MempoolState::new(10);

        // Locally produced tx: ours = true, stamped with the current slot.
        let (own_id, own_body, own_sz) = tx(1, 10);
        let _ = s.admit_validated(own_id.clone(), own_body, own_sz, 42, true);
        let own = s.txs.iter().find(|t| t.id() == &own_id).unwrap();
        assert!(own.ours);
        assert_eq!(own.slot, 42);

        // Peer-sent tx admitted after validation: ours = false.
        let (peer_id, peer_body, peer_sz) = tx(2, 10);
        let _ = s.admit_validated(peer_id.clone(), peer_body, peer_sz, 42, false);
        let peer = s.txs.iter().find(|t| t.id() == &peer_id).unwrap();
        assert!(!peer.ours);
        assert_eq!(peer.slot, 42);

        // Network-validated path never marks a tx as ours.
        let (net_id, net_body, _net_sz) = tx(3, 10);
        let _ = on_tx_received(&mut s, net_id.clone(), net_body);
        let _ = on_tx_validated(&mut s, net_id.clone(), 10, 43);
        let net = s.txs.iter().find(|t| t.id() == &net_id).unwrap();
        assert!(!net.ours);
        assert_eq!(net.slot, 43);

        // EB bodies merged from peers are never ours, stamped with the slot.
        let (eb_id, eb_body, eb_sz) = tx(4, 10);
        s.merge_eb_body(
            Arc::new(TxInfo {
                tx_id: eb_id.clone(),
                body: eb_body,
                size: eb_sz,
            }),
            false,
            43,
        );
        let eb = s.eb_pinned.get(&eb_id).unwrap();
        assert!(!eb.ours);
        assert_eq!(eb.slot, 43);
    }

    // -- EB body management ------------------------------------------------

    fn eb_key(slot: u64, hash_byte: u8) -> EbKey {
        EbKey {
            slot,
            hash: [hash_byte; 32],
        }
    }

    #[test]
    fn produce_eb_drains_txs_into_pinned_and_returns_manifest() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 200);
        admit(&mut s, 3, 300);

        let eb = eb_key(50, 0xEE);
        let (manifest, evictions) = s.produce_eb(eb, 3);

        assert_eq!(
            manifest,
            vec![
                TxId::new_with_slice(&[1u8; 32]),
                TxId::new_with_slice(&[2u8; 32]),
                TxId::new_with_slice(&[3u8; 32])
            ]
        );
        assert!(evictions.is_empty(), "no older EBs to evict yet");
        assert!(s.is_empty(), "txs are drained");
        assert_eq!(s.total_bytes(), 0);
        assert!(s.eb_pinned.contains_key(&TxId::new_with_slice(&[1u8; 32])));
        assert_eq!(s.get_eb_manifest(&eb), Some(manifest.as_slice()));
    }

    #[test]
    fn has_tx_unions_free_pool_and_pinned_bodies() {
        let mut s = MempoolState::new(10);
        admit(&mut s, 1, 100);
        admit(&mut s, 2, 200);
        let eb = eb_key(10, 0x11);
        let _ = s.produce_eb(eb, 2);
        // Both still locally available, just under different roofs.
        assert!(s.has_tx(&TxId::new_with_slice(&[1u8; 32])));
        assert!(s.has_tx(&TxId::new_with_slice(&[2u8; 32])));
        assert!(!s.has_tx(&TxId::new_with_slice(&[99u8; 32])));
        // After draining into an EB, a new tx in the free pool is also has_tx-true.
        admit(&mut s, 3, 100);
        assert!(s.has_tx(&TxId::new_with_slice(&[3u8; 32])));
    }

    #[test]
    fn get_body_by_id_resolves_from_either_compartment() {
        let mut s = MempoolState::new(10);
        let (id1, body1, sz1) = tx(1, 50);
        s.admit_validated(id1.clone(), body1.clone(), sz1, 0, false);
        s.produce_eb(eb_key(5, 0x55), 1);
        // Now id1 is in eb_pinned, not txs.
        assert_eq!(s.get_body_by_id(&id1), Some(body1));
        // A fresh free tx resolves from `txs`.
        let (id2, body2, sz2) = tx(2, 60);
        s.admit_validated(id2.clone(), body2.clone(), sz2, 0, false);
        assert_eq!(s.get_body_by_id(&id2), Some(body2));
        assert_eq!(s.get_body_by_id(&TxId::new_with_slice(&[99u8; 32])), None);
    }

    #[test]
    fn record_eb_manifest_for_receiver_then_merge_bodies() {
        // Receiver-side flow: see the EB header → fetch body → decode
        // manifest → record. Bodies arrive later via merge_eb_body.
        let mut s = MempoolState::new(10);
        let id_a = TxId::new_with_slice(&[0xAAu8; 32]);
        let id_b = TxId::new_with_slice(&[0xBBu8; 32]);
        let eb = eb_key(20, 0x77);
        s.record_eb_manifest(eb, vec![id_a.clone(), id_b.clone()]);

        // Before any bodies, both indices are missing.
        assert_eq!(s.missing_eb_indices(&eb), vec![0, 1]);

        // Merge the second body first (out-of-order delivery is fine).
        s.merge_eb_body(
            eb_tx(id_b.clone(), TxBody::new_with_vec(vec![0xB0]), 1),
            false,
            0,
        );
        assert_eq!(s.missing_eb_indices(&eb), vec![0]);
        assert!(s.has_tx(&id_b));

        // Then the first.
        s.merge_eb_body(
            eb_tx(id_a.clone(), TxBody::new_with_vec(vec![0xA0]), 1),
            false,
            0,
        );
        assert!(s.missing_eb_indices(&eb).is_empty());
    }

    #[test]
    fn get_eb_bodies_returns_partial_subset_in_index_order() {
        let mut s = MempoolState::new(10);
        let ids: Vec<TxId> = (0..5)
            .map(|i| TxId::new_with_slice(&[i as u8; 32]))
            .collect();
        let eb = eb_key(30, 0x33);
        s.record_eb_manifest(eb, ids.clone());
        // Only bodies for indices 1 and 3 are locally available.
        s.merge_eb_body(
            eb_tx(ids[1].clone(), TxBody::new_with_vec(vec![0x11]), 1),
            false,
            0,
        );
        s.merge_eb_body(
            eb_tx(ids[3].clone(), TxBody::new_with_vec(vec![0x33]), 1),
            false,
            0,
        );

        // Server gets a bitmap request for [0, 1, 2, 3, 4]; returns only the
        // bodies it has, in ascending index order.
        let got = s.get_eb_bodies(&eb, 0..5).unwrap();
        assert_eq!(
            got,
            vec![
                TxBody::new_with_vec(vec![0x11]),
                TxBody::new_with_vec(vec![0x33])
            ]
        );
    }

    #[test]
    fn get_eb_bodies_returns_none_for_unknown_eb() {
        let s = MempoolState::new(10);
        let eb = eb_key(0, 0xFF);
        assert!(s.get_eb_bodies(&eb, 0..3).is_none());
    }

    #[test]
    fn merge_eb_body_idempotent_against_existing() {
        let mut s = MempoolState::new(10);
        let id = TxId::new_with_slice(&[0xCCu8; 32]);
        s.record_eb_manifest(eb_key(40, 0x40), vec![id.clone()]);
        s.merge_eb_body(
            eb_tx(id.clone(), TxBody::new_with_vec(vec![0xCC]), 1),
            false,
            0,
        );
        // Second call with a different (faked) body must not overwrite.
        s.merge_eb_body(
            eb_tx(id.clone(), TxBody::new_with_vec(vec![0xFF]), 1),
            false,
            0,
        );
        assert_eq!(
            s.get_body_by_id(&id),
            Some(TxBody::new_with_vec(vec![0xCC]))
        );
    }

    #[test]
    fn merge_eb_body_skipped_when_already_in_free_pool() {
        // If a tx is already in `txs` (via TxSubmission), don't double-store
        // it under eb_pinned.
        let mut s = MempoolState::new(10);
        let (id, body, sz) = tx(1, 100);
        s.admit_validated(id.clone(), body.clone(), sz, 0, false);
        s.merge_eb_body(eb_tx(id, body, sz), false, 0);
        assert_eq!(s.eb_pinned.len(), 0);
    }

    #[test]
    fn active_parent_survives_child_announcement_before_certificate_application() {
        let mut s = MempoolState::new_with_eb_retention(100, 100);
        let parent = eb_key(929, 1);
        let child = eb_key(1040, 2);
        let id = TxId::new_with_array([0xAA; 32]);
        let body = TxBody::new_with_vec(vec![0xAA]);
        s.admit_internal(id.clone(), body.clone(), 1, 929, false);
        s.record_eb_manifest(parent, vec![id.clone()]);
        s.pin_eb_transactions(&parent, std::slice::from_ref(&id));
        s.protect_chain_tip_eb(Some(parent));

        // The child's EB arrives first, 111 slots later. Age alone must not
        // erase the transaction identifiers needed to apply its certificate.
        s.record_eb_manifest(child, vec![]);
        assert_eq!(s.get_eb_manifest(&parent), Some(std::slice::from_ref(&id)));
        assert!(s.eb_pinned.contains_key(&id));
        let manifest = s.get_eb_manifest(&parent).unwrap().to_vec();
        s.on_block_applied(&Some(parent), &manifest);
        s.protect_chain_tip_eb(Some(child));
        assert!(s.get_eb_manifest(&parent).is_none());
        assert!(!s.eb_pinned.contains_key(&id));
        assert!(!s.contains(&id));
        s.admit_internal(id.clone(), body, 1, 1193, false);
        assert!(!s.contains(&id), "late peer replay must remain spent");

        // Protection is bounded to one EB, and clearing it restores normal
        // pruning (including a child that announces no further EB).
        s.record_eb_manifest(eb_key(2000, 3), vec![]);
        assert!(s.get_eb_manifest(&child).is_some());
        s.protect_chain_tip_eb(None);
        assert!(s.get_eb_manifest(&child).is_none());
        assert_eq!(s.eb_manifests.len(), 1);
    }

    #[test]
    fn slot_retention_drops_old_eb_manifest_and_pinned_bodies() {
        // Tight window so the test stays small.
        let mut s = MempoolState::new_with_eb_retention(100, 5);
        let old_eb = eb_key(1, 0x01);
        let evicted_id = TxId::new_with_slice(&[0xAAu8; 32]);
        let evictions_initial = s.record_eb_manifest(old_eb, vec![evicted_id.clone()]);
        assert!(evictions_initial.is_empty(), "no evictions on first record");
        s.merge_eb_body(
            eb_tx(evicted_id.clone(), TxBody::new_with_vec(vec![0xAA]), 1),
            false,
            0,
        );
        assert!(s.has_tx(&evicted_id));
        assert!(s.get_eb_manifest(&old_eb).is_some());

        // Push max_eb_slot far past the window.
        let evictions =
            s.record_eb_manifest(eb_key(100, 0x02), vec![TxId::new_with_slice(&[0xBBu8; 32])]);

        // Old EB and its body are evicted; new EB stays.
        assert!(s.get_eb_manifest(&old_eb).is_none());
        assert!(!s.has_tx(&evicted_id));
        assert!(s.get_eb_manifest(&eb_key(100, 0x02)).is_some());

        // The evicted body produces a TxRejected effect with the new
        // EbClosurePruned reason so adapters can record the tx loss.
        assert_eq!(
            evictions,
            vec![MempoolEffect::TxRejected {
                tx_id: evicted_id,
                reason: TxRejectReason::EbClosurePruned,
            }]
        );
    }

    #[test]
    fn produce_eb_emits_evictions_for_aged_pins() {
        let mut s = MempoolState::new_with_eb_retention(100, 5);
        // Old EB with a pinned body.
        let old_id = TxId::new_with_slice(&[0xAAu8; 32]);
        let _ = s.record_eb_manifest(eb_key(1, 0x01), vec![old_id.clone()]);
        s.merge_eb_body(
            eb_tx(old_id.clone(), TxBody::new_with_vec(vec![0xAA]), 1),
            false,
            0,
        );

        // Produce a new EB far past the retention window — the
        // producer-side path also evicts the aged closure.
        admit(&mut s, 9, 100);
        let (_manifest, evictions) = s.produce_eb(eb_key(100, 0x02), 1);

        assert_eq!(
            evictions,
            vec![MempoolEffect::TxRejected {
                tx_id: old_id,
                reason: TxRejectReason::EbClosurePruned,
            }]
        );
    }

    #[test]
    fn slot_retention_keeps_body_referenced_by_a_surviving_eb() {
        // Same tx referenced by two EBs — pruning one shouldn't drop
        // the body if the other still references it.
        let mut s = MempoolState::new_with_eb_retention(100, 5);
        let id = TxId::new_with_slice(&[0xCCu8; 32]);
        s.record_eb_manifest(eb_key(1, 0x01), vec![id.clone()]);
        s.record_eb_manifest(eb_key(95, 0x02), vec![id.clone()]);
        s.merge_eb_body(
            eb_tx(id.clone(), TxBody::new_with_vec(vec![0xCC]), 1),
            false,
            0,
        );
        // Bump max so the slot=1 EB falls out of the window but slot=95 stays.
        s.record_eb_manifest(eb_key(99, 0x03), vec![]);
        assert!(s.get_eb_manifest(&eb_key(1, 0x01)).is_none());
        assert!(s.get_eb_manifest(&eb_key(95, 0x02)).is_some());
        assert!(
            s.has_tx(&id),
            "body retained because the slot=95 EB still references it"
        );
    }
}

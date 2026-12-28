//! Tree of block headers for fork tracking and longest-chain selection.
//!
//! [`ChainTree`] is a HashMap-backed forest of block headers, keyed by
//! 32-byte block hash. It tracks all known block headers — from peers
//! (via `on_block_received`) and self-production (via `register_self_produced`)
//! — and maintains a cached `best_tip` for the highest-block-number chain.
//!
//! Its primary consumer is [`PraosState::select_chain_once`](crate::praos::PraosState::select_chain_once),
//! which calls [`ancestors()`](ChainTree::ancestors) to compute the adopted
//! chain's ancestry, then walks a peer's announced headers looking for a
//! hash in that ancestry set.
//!
//! # Maintained invariants
//!
//! - **No duplicate hashes**: [`insert()`](ChainTree::insert) is idempotent;
//!   re-inserting an existing hash is a no-op.
//! - **`best_tip` accuracy**: After every [`insert()`](ChainTree::insert),
//!   `best_tip` reflects the block with the highest `block_number` among all
//!   nodes (ties ordered by Praos metadata when available).
//! - **`ancestors()` termination**: The walk follows a finite HashMap and
//!   stops at the first missing parent or `None` prev_hash.
//!
//! # Known gaps
//!
//! - **No contiguity enforcement**: [`insert()`](ChainTree::insert) accepts
//!   any block regardless of whether its `prev_hash` exists in the tree.
//!   Disconnected fragments are permitted.
//! - **`ancestors()` is silent about gaps**: It stops at the first missing
//!   parent but the caller cannot distinguish "reached genesis" from "hit a
//!   gap where an intermediate block was never inserted or was pruned".
//!   A truncated ancestry causes false `OrphanCandidate` classification in
//!   `select_chain_once`. Two causes observed in practice:
//!   - Blocks validated and adopted but never inserted into chain_tree
//!     (opaque headers — partially fixed, but may still occur if the
//!     fallback `block_no` is 0).
//!   - `prune_below()` removing deep history on long-running forks.

use crate::mempool::EbKey;
use crate::praos_tiebreak::{compare_candidates, PraosTiebreakerView};
use crate::types;
use crate::types::{hex_prefix, Point};
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// A block entry in a chain tree snapshot, for UI display.
#[derive(Debug, Clone, Serialize)]
pub struct ChainTreeEntry {
    pub block_number: u64,
    pub hash: String,
    pub prev_hash: Option<String>,
    /// Number of transactions in the Praos block body.
    pub tx_count: u32,
    /// True if the block's header announces a new endorser block.
    pub announced_eb: bool,
    /// True if the block carries an EB vote certificate for the previous RB.
    pub certified_eb: bool,
    /// Length of the announced EB's tx-hash manifest, if known.
    /// `None` when the block does not announce an EB or the manifest
    /// hasn't been fetched yet.
    pub eb_tx_count: Option<u32>,
}

#[derive(Debug, Clone)]
enum ChainNodeStatus {
    Normal,

    /// Starts a chain: we know that there are nodes before this one, but they're
    /// inaccessible for us and it's not a problem.
    ChainStart,
}

/// A node in the chain tree, representing one block header.
#[derive(Debug, Clone)]
struct ChainNode {
    point: Point,
    status: ChainNodeStatus,

    block_number: u64,
    #[allow(dead_code)] // stored for future use (e.g., slot-based tiebreaking)
    slot: u64,
    prev_hash: Option<[u8; 32]>,
    /// Praos block-body tx count, for UI display. Zero when the body
    /// hasn't been parsed (opaque-header path) or when the count is
    /// genuinely zero.
    tx_count: u32,
    /// Hash of the EB this block announces, if any.  Used at snapshot
    /// time to resolve the manifest tx count from the caller's closure
    /// (fallback) or the cached value below (primary).
    announced_eb_hash: Option<[u8; 32]>,
    /// Tx count of the announced EB once its manifest has been observed
    /// locally.  `None` until [`ChainTree::record_announced_eb_tx_count`]
    /// fires (self-produce or LeiosFetch).  Cached on the node so the
    /// snapshot can still surface the count after the I/O wrapper's
    /// short-lived manifest cache has aged out.
    cached_eb_tx_count: Option<u32>,
    /// True if the block's header has `certified_eb == Some(true)`.
    certified_eb: bool,
    tiebreak: Option<PraosTiebreakerView>,
    insertion_order: u64,
}

/// Tree of block headers for fork tracking and longest-chain selection.
///
/// Blocks are keyed by their 32-byte hash. The `best_tip` is cached and
/// updated on every insert. Pruning removes blocks deeper than `k` below
/// the best tip.
///
/// See the [module-level documentation](self) for invariants and known gaps.
#[derive(Debug)]
pub struct ChainTree {
    nodes: HashMap<[u8; 32], ChainNode>,
    blacklist: HashSet<[u8; 32]>, // list of blocks, which cannot be in best chain
    best_tip: Option<(Point, u64)>, // (point, block_number)
    next_insertion_order: u64,
}

impl Default for ChainTree {
    fn default() -> Self {
        Self::new()
    }
}

impl ChainTree {
    pub fn new() -> Self {
        Self {
            nodes: HashMap::new(),
            best_tip: None,
            next_insertion_order: 0,
            blacklist: HashSet::new(),
        }
    }

    pub fn update_blacklist(&mut self, blacklist: &[[u8; 32]]) {
        let blacklist = HashSet::from_iter(blacklist.iter().copied());
        if self.blacklist == blacklist {
            return;
        }
        self.blacklist = blacklist;
        // `best_tip` is a cached query result. A policy update can invalidate
        // its current branch, or make a previously-tainted branch eligible
        // again, so both blacklist and unblacklist require recomputation.
        self.recompute_best_tip();
    }

    /// Read-only access to the blacklist set of block hashes that cannot be
    /// part of the best chain.
    pub fn get_blacklist(&self) -> &HashSet<[u8; 32]> {
        &self.blacklist
    }

    pub fn is_blacklisted(&self, mut hash: [u8; 32]) -> bool {
        if self.blacklist.is_empty() {
            return false;
        }
        loop {
            if self.blacklist.contains(&hash) {
                return true;
            }
            let Some(prev) = self.prev_hash(&hash) else {
                return false;
            };
            // Missing parents terminate the visible ancestry. A blacklisted hash
            // that is no longer present in the tree (e.g. pruned) does not
            // blacklist descendants past this gap.
            if !self.nodes.contains_key(&prev) {
                return false;
            }
            hash = prev;
        }
    }

    /// Update best tip after one block was inserted into chain_tree.
    /// `point` - block point
    /// `block_number` - inserted block number
    /// `hash` - inserted block hash (same as hash in point)
    /// Returns true if best tip was updated.
    fn update_best_tip(&mut self, point: Point, block_number: u64, hash: &[u8; 32]) -> bool {
        if self.is_blacklisted(*hash) {
            if self.best_tip_hash().is_some_and(|tip| self.is_blacklisted(tip)) {
                self.recompute_best_tip();
            }
            return false;
        }

        let is_new_best = match &self.best_tip {
            None => true,
            Some((_, best_bn)) => {
                let best_hash = self.best_tip_hash().unwrap_or([0xFF; 32]);
                self.is_better_candidate(block_number, hash, *best_bn, &best_hash)
            }
        };
        if is_new_best {
            self.best_tip = Some((point, block_number));
        }

        is_new_best
    }

    fn is_better_candidate(
        &self,
        a_bn: u64,
        a_hash: &[u8; 32],
        b_bn: u64,
        b_hash: &[u8; 32],
    ) -> bool {
        if a_bn != b_bn {
            return a_bn > b_bn;
        }
        match (self.tiebreak(a_hash), self.tiebreak(b_hash)) {
            (Some(a), Some(b)) => compare_candidates(a, b) == Ordering::Greater,
            // A missing or malformed view cannot justify replacing the incumbent.
            _ => false,
        }
    }

    pub fn tiebreak(&self, hash: &[u8; 32]) -> Option<&PraosTiebreakerView> {
        self.nodes.get(hash)?.tiebreak.as_ref()
    }

    /// Attach metadata to a previously inserted sync anchor or header.
    pub fn set_tiebreak(&mut self, hash: &[u8; 32], view: PraosTiebreakerView) {
        if let Some(node) = self.nodes.get_mut(hash) {
            node.tiebreak = Some(view);
            self.recompute_best_tip();
        }
    }

    /// Insert a sync-at-tip anchor as a bodyless `ChainStart` root.
    ///
    /// `block_number` is the anchor's real height when known (the ChainSync
    /// intersection reported it via its `tip`, i.e. sync-at-tip), or `0` when
    /// unknown (a non-tip intersection). A known height lets a cold-start node
    /// adopt the anchor immediately and report the true tip height; with `0`
    /// the node falls back to the `k`-bounded anchor-trust path. Updates
    /// `best_tip` so selection sees the anchor's height.
    pub fn insert_chain_start(
        &mut self,
        hash: [u8; 32],
        point: Point,
        slot: u64,
        block_number: u64,
    ) -> bool {
        if self.nodes.contains_key(&hash) {
            return false;
        }

        self.nodes.insert(
            hash,
            ChainNode {
                point: point.clone(),
                slot,
                status: ChainNodeStatus::ChainStart,

                prev_hash: None,
                tx_count: 0,
                announced_eb_hash: None,
                cached_eb_tx_count: None,
                block_number,
                certified_eb: false,
                tiebreak: None,
                insertion_order: self.next_insertion_order,
            },
        );
        self.next_insertion_order += 1;

        self.update_best_tip(point, block_number, &hash)
    }

    /// Insert a block. Returns true if this block becomes the new best tip.
    ///
    /// Accepts any block — does NOT check that `prev_hash` exists in the
    /// tree or that `block_number` is consistent with the parent. The tree
    /// may contain disconnected fragments after this call.
    ///
    /// Idempotent: re-inserting an existing hash returns false with no
    /// changes.
    #[allow(clippy::too_many_arguments)]
    pub fn insert(
        &mut self,
        hash: [u8; 32],
        point: Point,
        block_number: u64,
        slot: u64,
        prev_hash: Option<[u8; 32]>,
        tx_count: u32,
        announced_eb_hash: Option<[u8; 32]>,
        certified_eb: bool,
    ) -> bool {
        self.insert_with_tiebreak(
            hash,
            point,
            block_number,
            slot,
            prev_hash,
            tx_count,
            announced_eb_hash,
            certified_eb,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_with_tiebreak(
        &mut self,
        hash: [u8; 32],
        point: Point,
        block_number: u64,
        slot: u64,
        prev_hash: Option<[u8; 32]>,
        tx_count: u32,
        announced_eb_hash: Option<[u8; 32]>,
        certified_eb: bool,
        tiebreak: Option<PraosTiebreakerView>,
    ) -> bool {
        // Duplicate — no change.
        if self.nodes.contains_key(&hash) {
            return false;
        }

        self.nodes.insert(
            hash,
            ChainNode {
                point: point.clone(),
                block_number,
                slot,
                status: ChainNodeStatus::Normal,
                prev_hash,
                tx_count,
                announced_eb_hash,
                cached_eb_tx_count: None,
                certified_eb,
                tiebreak,
                insertion_order: self.next_insertion_order,
            },
        );
        self.next_insertion_order += 1;

        self.update_best_tip(point, block_number, &hash)
    }

    /// The current best tip (highest block_number).
    pub fn best_tip(&self) -> Option<(&Point, u64)> {
        self.best_tip.as_ref().map(|(p, bn)| (p, *bn))
    }

    /// Extract the hash from the best tip's Point.
    pub fn best_tip_hash(&self) -> Option<[u8; 32]> {
        match &self.best_tip {
            Some((Point::Specific { hash, .. }, _)) => Some(*hash),
            _ => None,
        }
    }

    /// Look up block_number for a given hash.
    pub fn block_number(&self, hash: &[u8; 32]) -> Option<u64> {
        self.nodes.get(hash).map(|n| n.block_number)
    }

    /// Look up the point for a given hash.
    pub fn point(&self, hash: &[u8; 32]) -> Option<&Point> {
        self.nodes.get(hash).map(|n| &n.point)
    }

    /// Look up the prev_hash for a given hash.
    pub fn prev_hash(&self, hash: &[u8; 32]) -> Option<[u8; 32]> {
        self.nodes.get(hash).and_then(|n| n.prev_hash)
    }

    /// Returns EB point if current RB has a certificate included for EB,
    /// but the EB was not seen by us.
    pub fn has_eb_if_certified(&self, hash: &[u8; 32]) -> Option<Point> {
        let current = self.nodes.get(hash)?;
        
        if !current.certified_eb {
            return None;
        }

        let Some(prev_hash) = current.prev_hash else {
            tracing::error!("No previous hash found, but EB is certified: {}", hex_prefix(hash));
            return None;
        };

        let Some(prev_node) = self.nodes.get(&prev_hash) else {
            tracing::error!("No previous block found for hash {}, EB is certified: {}", hex_prefix(&prev_hash), hex_prefix(hash));
            return None;
        };

        if prev_node.cached_eb_tx_count.is_none() {
            prev_node.announced_eb_hash.as_ref().map(|hash| Point::Specific {
                hash: hash.clone(), slot: prev_node.slot
            })
        }
        else {
            None
        }
    }
    
    pub fn is_chain_origin(&self, hash: &[u8; 32]) -> bool {
        self.nodes.get(hash).is_some_and(
            |n| matches!(n.status, ChainNodeStatus::ChainStart)
        )
    }

    /// Look up the EB hash announced by the RB at `hash`, if any.  Drives
    /// the linear-Leios cert rule: the producer of the *next* RB can only
    /// certify the EB this RB announced.
    pub fn announced_eb_hash_by(&self, hash: &[u8; 32]) -> Option<[u8; 32]> {
        self.nodes.get(hash).and_then(|n| n.announced_eb_hash)
    }

    /// Look up the EB Key (hash + slot) announced by the RB at `hash`, if any.
    /// Drives the linear-Leios cert rule: the producer of the *next* RB can only
    /// certify the EB this RB announced.
    pub fn announced_eb_key_by(&self, hash: &[u8; 32]) -> Option<EbKey> {
        self.nodes.get(hash).and_then(|n| Some(EbKey {
            slot: n.slot,
            hash: n.announced_eb_hash?
        }))
    }
    
    /// Stash the tx-count of an EB once its manifest is known.  The
    /// I/O wrapper calls this from its self-produce path (count known
    /// immediately) and its receive path (count known once the
    /// manifest has been fetched and parsed).  Looks up the RB that
    /// announced `eb_hash` and records the count there.  Idempotent;
    /// no-op if `eb_hash` isn't announced by any tree node (e.g., the
    /// RB was pruned, or this node never adopted the chain that
    /// announced it).
    pub fn record_announced_eb_tx_count(&mut self, eb_hash: &[u8; 32], count: u32) {
        // No early-out: two RBs on different forks can legitimately
        // announce the same (content-derived) EB hash, and both nodes
        // need their cache populated — otherwise the fork-side entry
        // loses its tx-count once the live manifest cache ages out.
        for (_rb_hash, node) in self.nodes.iter_mut() {
            if node.announced_eb_hash.as_ref() == Some(eb_hash) {
                node.cached_eb_tx_count = Some(count);
            }
        }
    }

    /// Number of blocks in the tree.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// True if the tree contains no blocks.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Prune blocks with block_number below the threshold.
    ///
    /// Recomputes `best_tip` if the current best was pruned. In normal
    /// operation the caller prunes at `adopted_bn - k` where `best_tip`
    /// is at or above `adopted_bn`, so the recomputation rarely fires.
    pub fn prune_below(&mut self, min_block_number: u64) {
        // If pruning removes a blacklisted node, descendant tips may become
        // newly eligible (their blacklisted ancestor disappears behind a gap),
        // so best_tip must be recomputed even when the current best tip itself
        // is not pruned.
        let pruned_blacklisted = self
            .nodes
            .iter()
            .any(|(hash, node)| node.block_number < min_block_number && self.blacklist.contains(hash));

        self.nodes
            .retain(|_, node| node.block_number >= min_block_number);

        // Recompute best_tip if it was pruned.
        let pruned = match &self.best_tip {
            Some((_, bn)) => *bn < min_block_number,
            None => false,
        };
        if pruned || pruned_blacklisted {
            self.recompute_best_tip();
        }
    }

    /// Drop every block strictly above `block_number` and recompute the
    /// best tip.  Used to abandon a chain suffix on a deliberate
    /// self-reorg (see [`crate::praos::PraosState::force_rollback`]): the
    /// rolled-back blocks must leave the tree so they aren't re-selected
    /// as the best tip.
    pub fn remove_above(&mut self, block_number: u64) {
        let before = self.nodes.len();
        self.nodes
            .retain(|_, node| node.block_number <= block_number);
        if self.nodes.len() != before {
            self.recompute_best_tip();
        }
    }

    /// Recompute `best_tip` by scanning all nodes for the highest
    /// `block_number`, using the unrestricted Praos candidate order at equal
    /// height. Equal or unavailable metadata retains the earliest insertion.
    fn recompute_best_tip(&mut self) {
        self.best_tip = None;
        let mut nodes: Vec<_> = self.nodes.iter().collect();
        nodes.sort_by_key(|(_, node)| node.insertion_order);
        for (hash, node) in nodes {
            if self.is_blacklisted(*hash) {
                // Blacklisted or heir of blacklisted cannot be a best tip.
                continue;
            }

            let is_new_best = match &self.best_tip {
                None => true,
                Some((_, best_bn)) => {
                    let best_hash = self.best_tip_hash().unwrap_or([0xFF; 32]);
                    self.is_better_candidate(node.block_number, hash, *best_bn, &best_hash)
                }
            };
            if is_new_best {
                self.best_tip = Some((node.point.clone(), node.block_number));
            }
        }
    }

    /// Test-only convenience: insert with default metadata
    /// (`tx_count = 0`, no announced EB, no certification).
    #[cfg(test)]
    fn insert_simple(
        &mut self,
        hash: [u8; 32],
        point: Point,
        block_number: u64,
        slot: u64,
        prev_hash: Option<[u8; 32]>,
    ) -> bool {
        self.insert(hash, point, block_number, slot, prev_hash, 0, None, false)
    }

    /// Test-only convenience: snapshot with a no-op EB-manifest lookup.
    #[cfg(test)]
    fn snapshot_simple(
        &self,
        tip_hash: [u8; 32],
        depth: usize,
        max_block_number: Option<u64>,
    ) -> Vec<ChainTreeEntry> {
        self.snapshot(tip_hash, depth, max_block_number, |_| None)
    }

    /// Walk the prev_hash chain from `hash` back to genesis (or a gap),
    /// collecting hashes in reverse order (tip first).
    ///
    /// Stops when:
    /// - `prev_hash` is `None` (reached genesis or an orphan root), OR
    /// - `prev_hash` points to a hash not in `nodes` (gap — intermediate
    ///   block was never inserted, or was pruned).
    ///
    /// **The caller cannot distinguish these two cases.** A truncated
    /// result may mean the chain is incomplete, not that it's short.
    /// `select_chain_once` depends on a complete ancestry to find common
    /// ancestors with peers — gaps cause false `OrphanCandidate` results.
    pub fn ancestors(&self, mut hash: [u8; 32]) -> Vec<[u8; 32]> {
        let mut chain = vec![hash];
        while let Some(node) = self.nodes.get(&hash) {
            match node.prev_hash {
                Some(parent) if self.nodes.contains_key(&parent) => {
                    chain.push(parent);
                    hash = parent;
                }
                _ => break,
            }
        }
        chain
    }

    /// Snapshot the recent chain tree for UI display.
    ///
    /// Walks backward from `tip_hash` for up to `depth` blocks on the main
    /// chain, plus any fork blocks within that window. If a fork diverges from
    /// a block below the window, the window is extended down to include that
    /// fork point. Pass the adopted tip hash (not the speculative best tip) to
    /// avoid showing disconnected blocks from unvalidated peer announcements.
    pub fn snapshot(
        &self,
        tip_hash: [u8; 32],
        depth: usize,
        max_block_number: Option<u64>,
        eb_manifest_count: impl Fn(&[u8; 32]) -> Option<u32>,
    ) -> Vec<ChainTreeEntry> {
        if !self.nodes.contains_key(&tip_hash) {
            return Vec::new();
        }

        // Walk main chain from tip backward for `depth` blocks.
        let main_chain = self.ancestors(tip_hash);
        let main_set: HashSet<[u8; 32]> = main_chain.iter().copied().collect();
        let main_window: HashSet<[u8; 32]> = main_chain.iter().take(depth).copied().collect();

        let min_block_no = main_chain
            .iter()
            .take(depth)
            .filter_map(|h| self.nodes.get(h))
            .map(|n| n.block_number)
            .min()
            .unwrap_or(0);

        let max_bn = max_block_number.unwrap_or(u64::MAX);

        // Collect fork blocks within the window.
        let mut included: HashSet<[u8; 32]> = main_window.clone();
        let mut fork_blocks: Vec<[u8; 32]> = Vec::new();
        for (hash, node) in &self.nodes {
            if !main_set.contains(hash)
                && node.block_number >= min_block_no
                && node.block_number <= max_bn
            {
                fork_blocks.push(*hash);
                included.insert(*hash);
            }
        }

        // Extend window down to include fork points (parent of fork that's on main chain).
        for hash in &fork_blocks {
            let mut cur = *hash;
            while let Some(node) = self.nodes.get(&cur) {
                match node.prev_hash {
                    Some(parent) if !included.contains(&parent) => {
                        if let Some(parent_node) = self.nodes.get(&parent) {
                            included.insert(parent);
                            // If parent is on main chain, we found the fork point -- stop.
                            if main_set.contains(&parent) {
                                break;
                            }
                            cur = parent;
                            // Also include ancestor fork blocks.
                            if parent_node.block_number < min_block_no {
                                continue;
                            }
                        } else {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        }

        // Convert to entries sorted by (block_number, hash).
        let mut entries: Vec<ChainTreeEntry> = included
            .iter()
            .filter_map(|h| {
                let node = self.nodes.get(h)?;
                // Prefer the cached count (stashed by the I/O wrapper
                // on manifest arrival).  Fall back to the closure
                // (queries the wrapper's live manifest cache) so the
                // count appears as soon as a manifest arrives, before
                // it's been stashed.
                let eb_tx_count = node
                    .cached_eb_tx_count
                    .or_else(|| node.announced_eb_hash.as_ref().and_then(&eb_manifest_count));
                Some(ChainTreeEntry {
                    block_number: node.block_number,
                    hash: types::short_hash(h),
                    prev_hash: node.prev_hash.as_ref().map(types::short_hash),
                    tx_count: node.tx_count,
                    announced_eb: node.announced_eb_hash.is_some(),
                    certified_eb: node.certified_eb,
                    eb_tx_count,
                })
            })
            .collect();
        entries.sort_by(|a, b| {
            a.block_number
                .cmp(&b.block_number)
                .then(a.hash.cmp(&b.hash))
        });
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_chain() {
        let mut tree = ChainTree::new();

        assert!(tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32]
            },
            1,
            1,
            None
        ));
        assert!(tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32]
            },
            2,
            2,
            Some([1; 32])
        ));
        assert!(tree.insert_simple(
            [3; 32],
            Point::Specific {
                slot: 3,
                hash: [3; 32]
            },
            3,
            3,
            Some([2; 32])
        ));

        let (_, bn) = tree.best_tip().unwrap();
        assert_eq!(bn, 3);
        assert_eq!(tree.len(), 3);
    }

    #[test]
    fn fork_longer_wins() {
        let mut tree = ChainTree::new();

        // Chain A: 3 blocks.
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );
        tree.insert_simple(
            [3; 32],
            Point::Specific {
                slot: 3,
                hash: [3; 32],
            },
            3,
            3,
            Some([2; 32]),
        );

        // Chain B: fork from block 1, extends to 4.
        tree.insert_simple(
            [0xB2; 32],
            Point::Specific {
                slot: 2,
                hash: [0xB2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );
        tree.insert_simple(
            [0xB3; 32],
            Point::Specific {
                slot: 3,
                hash: [0xB3; 32],
            },
            3,
            3,
            Some([0xB2; 32]),
        );
        let switched = tree.insert_simple(
            [0xB4; 32],
            Point::Specific {
                slot: 4,
                hash: [0xB4; 32],
            },
            4,
            4,
            Some([0xB3; 32]),
        );

        assert!(switched, "chain B should become best");
        let (tip, bn) = tree.best_tip().unwrap();
        assert_eq!(bn, 4);
        assert_eq!(
            *tip,
            Point::Specific {
                slot: 4,
                hash: [0xB4; 32]
            }
        );
    }

    #[test]
    fn fork_shorter_ignored() {
        let mut tree = ChainTree::new();

        // Chain A: 3 blocks.
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );
        tree.insert_simple(
            [3; 32],
            Point::Specific {
                slot: 3,
                hash: [3; 32],
            },
            3,
            3,
            Some([2; 32]),
        );

        // Chain B: fork from block 1, only 2 blocks total.
        let switched = tree.insert_simple(
            [0xC2; 32],
            Point::Specific {
                slot: 2,
                hash: [0xC2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );

        assert!(!switched, "shorter fork should not become best");
        let (_, bn) = tree.best_tip().unwrap();
        assert_eq!(bn, 3);
    }

    #[test]
    fn blacklisted_tip_descendant_is_ignored_but_clean_branch_can_win() {
        let mut tree = ChainTree::new();

        // Base chain A: 1 -> 2 -> 3 (best tip = 3).
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );
        tree.insert_simple(
            [3; 32],
            Point::Specific {
                slot: 3,
                hash: [3; 32],
            },
            3,
            3,
            Some([2; 32]),
        );

        // Side branch B starts at block 1; blacklist its first block.
        tree.insert_simple(
            [0xB2; 32],
            Point::Specific {
                slot: 2,
                hash: [0xB2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );
        tree.blacklist.insert([0xB2; 32]);

        // 1) Descendant of a blacklisted block must not become best tip.
        let switched_blacklisted_descendant = tree.insert_simple(
            [0xB4; 32],
            Point::Specific {
                slot: 4,
                hash: [0xB4; 32],
            },
            4,
            4,
            Some([0xB2; 32]),
        );
        assert!(
            !switched_blacklisted_descendant,
            "descendant of blacklisted node must be ignored"
        );
        assert_eq!(
            tree.best_tip_hash(),
            Some([3; 32]),
            "tip must stay unchanged"
        );

        // 2) Clean extension outside the blacklisted branch should work normally.
        let switched_clean = tree.insert_simple(
            [4; 32],
            Point::Specific {
                slot: 4,
                hash: [4; 32],
            },
            4,
            4,
            Some([3; 32]),
        );
        assert!(switched_clean, "non-blacklisted extension must become best tip");
        assert_eq!(tree.best_tip_hash(), Some([4; 32]));
    }

    #[test]
    fn updating_blacklist_recomputes_existing_best_tip() {
        let mut tree = ChainTree::new();
        for seed in 1..=3 {
            tree.insert_simple(
                [seed; 32],
                Point::Specific {
                    slot: seed as u64,
                    hash: [seed; 32],
                },
                seed as u64,
                seed as u64,
                (seed > 1).then(|| [seed - 1; 32]),
            );
        }
        assert_eq!(tree.best_tip_hash(), Some([3; 32]));

        tree.update_blacklist(&[[2; 32]]);
        assert_eq!(tree.best_tip_hash(), Some([1; 32]));

        tree.update_blacklist(&[]);
        assert_eq!(tree.best_tip_hash(), Some([3; 32]));
    }

    #[test]
    fn duplicate_ignored() {
        let mut tree = ChainTree::new();
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        let dup = tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        assert!(!dup);
        assert_eq!(tree.len(), 1);
    }

    #[test]
    fn tie_break_uses_vrf_without_hash_fallback() {
        let mut tree = ChainTree::new();

        let view = |vrf| PraosTiebreakerView {
            slot: 1,
            issuer: vec![vrf; 32],
            issue_no: 0,
            vrf_output: [vrf; 64],
        };
        tree.insert_with_tiebreak(
            [0xBB; 32],
            Point::Specific {
                slot: 1,
                hash: [0xBB; 32],
            },
            1,
            1,
            None, 0, None, false, Some(view(9)),
        );
        assert_eq!(tree.best_tip_hash(), Some([0xBB; 32]));

        // The higher hash has the lower VRF output and wins.
        let switched = tree.insert_with_tiebreak(
            [0xCC; 32],
            Point::Specific {
                slot: 1,
                hash: [0xCC; 32],
            },
            1,
            1,
            None, 0, None, false, Some(view(3)),
        );
        assert!(switched);
        assert_eq!(tree.best_tip_hash(), Some([0xCC; 32]));

        // A lower hash without a view cannot displace the winner.
        let not_switched = tree.insert_simple(
            [0xAA; 32],
            Point::Specific {
                slot: 1,
                hash: [0xAA; 32],
            },
            1,
            1,
            None,
        );
        assert!(!not_switched);
        assert_eq!(tree.best_tip_hash(), Some([0xCC; 32]));
    }

    #[test]
    fn pruning() {
        let mut tree = ChainTree::new();
        for i in 1..=10u64 {
            let hash = [i as u8; 32];
            let prev = if i > 1 {
                Some([(i - 1) as u8; 32])
            } else {
                None
            };
            tree.insert_simple(hash, Point::Specific { slot: i, hash }, i, i, prev);
        }
        assert_eq!(tree.len(), 10);

        tree.prune_below(6);
        assert_eq!(tree.len(), 5); // blocks 6..=10
        assert!(tree.block_number(&[1; 32]).is_none());
        assert_eq!(tree.block_number(&[6; 32]), Some(6));
        assert_eq!(tree.block_number(&[10; 32]), Some(10));
    }

    #[test]
    fn snapshot_empty_tree() {
        let tree = ChainTree::new();
        assert!(tree.snapshot_simple([1; 32], 10, None).is_empty());
    }

    #[test]
    fn snapshot_linear_chain() {
        let mut tree = ChainTree::new();
        for i in 1..=15u64 {
            let hash = [i as u8; 32];
            let prev = if i > 1 {
                Some([(i - 1) as u8; 32])
            } else {
                None
            };
            tree.insert_simple(hash, Point::Specific { slot: i, hash }, i, i, prev);
        }

        let entries = tree.snapshot_simple([15; 32], 10, None);
        assert_eq!(entries.len(), 10);
        assert_eq!(entries[0].block_number, 6);
        assert_eq!(entries[9].block_number, 15);
    }

    #[test]
    fn snapshot_includes_fork() {
        let mut tree = ChainTree::new();
        // Main chain: 1 -> 2 -> 3 -> 4 -> 5
        for i in 1..=5u64 {
            let hash = [i as u8; 32];
            let prev = if i > 1 {
                Some([(i - 1) as u8; 32])
            } else {
                None
            };
            tree.insert_simple(hash, Point::Specific { slot: i, hash }, i, i, prev);
        }
        // Fork at block 3: 3 -> F4
        tree.insert_simple(
            [0xF4; 32],
            Point::Specific {
                slot: 4,
                hash: [0xF4; 32],
            },
            4,
            4,
            Some([3; 32]),
        );

        let entries = tree.snapshot_simple([5; 32], 10, None);
        // Should include all 5 main + 1 fork = 6
        assert_eq!(entries.len(), 6);
        // Fork block should be present
        let fork = entries.iter().find(|e| e.hash == "f4f4").unwrap();
        assert_eq!(fork.block_number, 4);
        assert_eq!(fork.prev_hash.as_deref(), Some("0303"));
    }

    #[test]
    fn record_announced_eb_tx_count_survives_closure_miss() {
        let mut tree = ChainTree::new();
        // Block 1 announces EB [0xEB; 32].
        tree.insert(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
            0,
            Some([0xEB; 32]),
            false,
        );
        // Block 2 announces nothing.
        tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );

        // Before the stash, a closure returning None leaves the count
        // unresolved on block 1.
        let entries = tree.snapshot([2; 32], 10, None, |_| None);
        let block1 = entries.iter().find(|e| e.block_number == 1).unwrap();
        assert_eq!(block1.eb_tx_count, None);

        // Stash the count; the snapshot now surfaces it without help
        // from the closure (simulates the manifest cache having aged
        // out by the next poll).
        tree.record_announced_eb_tx_count(&[0xEB; 32], 42);
        let entries = tree.snapshot([2; 32], 10, None, |_| None);
        let block1 = entries.iter().find(|e| e.block_number == 1).unwrap();
        assert_eq!(block1.eb_tx_count, Some(42));
        // Block 2 announces nothing — stash must not bleed across.
        let block2 = entries.iter().find(|e| e.block_number == 2).unwrap();
        assert_eq!(block2.eb_tx_count, None);
    }

    #[test]
    fn record_announced_eb_tx_count_unknown_eb_is_noop() {
        let mut tree = ChainTree::new();
        tree.insert(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
            0,
            Some([0xEB; 32]),
            false,
        );
        // Stashing a count for an EB no node announces is a no-op.
        tree.record_announced_eb_tx_count(&[0xFF; 32], 99);
        let entries = tree.snapshot([1; 32], 10, None, |_| None);
        assert_eq!(entries[0].eb_tx_count, None);
    }

    #[test]
    fn snapshot_extends_to_fork_point() {
        let mut tree = ChainTree::new();
        // Main chain: 1 -> 2 -> ... -> 15
        for i in 1..=15u64 {
            let hash = [i as u8; 32];
            let prev = if i > 1 {
                Some([(i - 1) as u8; 32])
            } else {
                None
            };
            tree.insert_simple(hash, Point::Specific { slot: i, hash }, i, i, prev);
        }
        // Fork from block 4: 4 -> F7 (block_number 7, within the 10-block window 6..15)
        tree.insert_simple(
            [0xF7; 32],
            Point::Specific {
                slot: 7,
                hash: [0xF7; 32],
            },
            7,
            7,
            Some([4; 32]),
        );

        let entries = tree.snapshot_simple([15; 32], 10, None);
        // Window is 6..15 (10 main blocks), but fork parent is block 4.
        // Should extend down to include block 4 as fork point.
        let has_block_4 = entries.iter().any(|e| e.block_number == 4);
        assert!(has_block_4, "fork point block 4 should be included");
        let has_fork = entries.iter().any(|e| e.hash == "f7f7");
        assert!(has_fork, "fork block should be included");
    }

    // --- Invariant-encoding tests ---

    #[test]
    fn ancestors_stops_at_gap() {
        let mut tree = ChainTree::new();
        // Insert blocks 1, 2, 4, 5 — skip 3, creating a gap.
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );
        // Block 3 is missing.
        tree.insert_simple(
            [4; 32],
            Point::Specific {
                slot: 4,
                hash: [4; 32],
            },
            4,
            4,
            Some([3; 32]),
        );
        tree.insert_simple(
            [5; 32],
            Point::Specific {
                slot: 5,
                hash: [5; 32],
            },
            5,
            5,
            Some([4; 32]),
        );

        // ancestors(5) should stop at 4 because 4's prev_hash ([3;32]) is
        // not in nodes — it cannot walk past the gap.
        let anc = tree.ancestors([5; 32]);
        assert_eq!(anc, vec![[5; 32], [4; 32]]);
    }

    #[test]
    fn ancestors_reaches_genesis() {
        let mut tree = ChainTree::new();
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );
        tree.insert_simple(
            [3; 32],
            Point::Specific {
                slot: 3,
                hash: [3; 32],
            },
            3,
            3,
            Some([2; 32]),
        );

        let anc = tree.ancestors([3; 32]);
        assert_eq!(anc, vec![[3; 32], [2; 32], [1; 32]]);
    }

    #[test]
    fn prune_preserves_best_tip() {
        let mut tree = ChainTree::new();
        for i in 1..=10u64 {
            let hash = [i as u8; 32];
            let prev = if i > 1 {
                Some([(i - 1) as u8; 32])
            } else {
                None
            };
            tree.insert_simple(hash, Point::Specific { slot: i, hash }, i, i, prev);
        }
        assert_eq!(tree.best_tip().map(|(_, bn)| bn), Some(10));

        // Prune below the best tip — best_tip should survive.
        tree.prune_below(6);
        assert_eq!(tree.best_tip().map(|(_, bn)| bn), Some(10));
        assert!(tree.nodes.contains_key(&tree.best_tip_hash().unwrap()));
    }

    #[test]
    fn prune_recomputes_best_tip() {
        let mut tree = ChainTree::new();
        // Two forks: A at heights 1-3, B at heights 1-5 (best tip).
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );
        tree.insert_simple(
            [3; 32],
            Point::Specific {
                slot: 3,
                hash: [3; 32],
            },
            3,
            3,
            Some([2; 32]),
        );
        tree.insert_simple(
            [0xB4; 32],
            Point::Specific {
                slot: 4,
                hash: [0xB4; 32],
            },
            4,
            4,
            Some([2; 32]),
        );
        tree.insert_simple(
            [0xB5; 32],
            Point::Specific {
                slot: 5,
                hash: [0xB5; 32],
            },
            5,
            5,
            Some([0xB4; 32]),
        );
        assert_eq!(tree.best_tip().map(|(_, bn)| bn), Some(5));

        // Prune away the best tip's fork entirely.
        tree.prune_below(4);
        // best_tip should be recomputed to the surviving B fork block.
        let (_, bn) = tree.best_tip().unwrap();
        assert!(bn >= 4, "best_tip should be a surviving block");
        assert!(tree.nodes.contains_key(&tree.best_tip_hash().unwrap()));
    }

    #[test]
    fn prune_recomputes_best_tip_when_blacklisted_node_was_pruned() {
        fn build_tree() -> ChainTree {
            let mut tree = ChainTree::new();
            // Main chain: 1 -> 2 -> 3 -> 4
            tree.insert_simple(
                [1; 32],
                Point::Specific {
                    slot: 1,
                    hash: [1; 32],
                },
                1,
                1,
                None,
            );
            tree.insert_simple(
                [2; 32],
                Point::Specific {
                    slot: 2,
                    hash: [2; 32],
                },
                2,
                2,
                Some([1; 32]),
            );
            tree.insert_simple(
                [3; 32],
                Point::Specific {
                    slot: 3,
                    hash: [3; 32],
                },
                3,
                3,
                Some([2; 32]),
            );
            tree.insert_simple(
                [4; 32],
                Point::Specific {
                    slot: 4,
                    hash: [4; 32],
                },
                4,
                4,
                Some([3; 32]),
            );

            // Side branch: 1 -> B2 -> B3 -> B4 -> B5
            tree.insert_simple(
                [0xB2; 32],
                Point::Specific {
                    slot: 2,
                    hash: [0xB2; 32],
                },
                2,
                2,
                Some([1; 32]),
            );
            tree.insert_simple(
                [0xB3; 32],
                Point::Specific {
                    slot: 3,
                    hash: [0xB3; 32],
                },
                3,
                3,
                Some([0xB2; 32]),
            );
            tree.insert_simple(
                [0xB4; 32],
                Point::Specific {
                    slot: 4,
                    hash: [0xB4; 32],
                },
                4,
                4,
                Some([0xB3; 32]),
            );
            tree.insert_simple(
                [0xB5; 32],
                Point::Specific {
                    slot: 5,
                    hash: [0xB5; 32],
                },
                5,
                5,
                Some([0xB4; 32]),
            );
            tree
        }

        let b2 = [0xB2; 32];
        let b5 = [0xB5; 32];

        // 1) Baseline: no blacklist at all.
        let mut clean = build_tree();
        clean.prune_below(3);
        let clean_tip = clean.best_tip_hash();
        assert_eq!(clean_tip, Some(b5));

        // 2) Same tree, but with a blacklisted ancestor that gets pruned away.
        let mut tree = build_tree();
        tree.blacklist.insert(b2);
        tree.recompute_best_tip();

        // B5 is ignored while B2 exists and is blacklisted, so main chain tip wins.
        assert_eq!(tree.best_tip_hash(), Some([4; 32]));

        // Force a stale best_tip that would survive prune_below(3) if no
        // recompute happened.
        tree.best_tip = Some((
            Point::Specific {
                slot: 3,
                hash: [3; 32],
            },
            3,
        ));

        // Prune < 3 removes B2 (blacklisted), but keeps B3..B5.
        tree.prune_below(3);

        // Blacklist itself is not altered.
        assert!(tree.blacklist.contains(&b2));
        // Node was pruned from the tree.
        assert!(!tree.nodes.contains_key(&b2));

        // Tip computation must match the "no blacklist from the beginning"
        // baseline once blacklisted ancestors are gone.
        assert_eq!(tree.best_tip_hash(), clean_tip);
    }

    #[test]
    fn prune_all_clears_best_tip() {
        let mut tree = ChainTree::new();
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        assert!(tree.best_tip().is_some());

        tree.prune_below(100);
        assert!(tree.best_tip().is_none());
        assert_eq!(tree.len(), 0);
    }

    #[test]
    fn recompute_best_tip_ignores_blacklisted_branches() {
        let mut tree = ChainTree::new();

        // Shared prefix: 1 -> 2
        tree.insert_simple(
            [1; 32],
            Point::Specific {
                slot: 1,
                hash: [1; 32],
            },
            1,
            1,
            None,
        );
        tree.insert_simple(
            [2; 32],
            Point::Specific {
                slot: 2,
                hash: [2; 32],
            },
            2,
            2,
            Some([1; 32]),
        );

        // Left fork (3 nodes total): 1 -> 2 -> 0xA3
        let left_tip = [0xA3; 32];
        tree.insert_simple(
            left_tip,
            Point::Specific {
                slot: 3,
                hash: left_tip,
            },
            3,
            3,
            Some([2; 32]),
        );

        // Right fork (5 nodes total): 1 -> 2 -> 0xB3 -> 0xB4 -> 0xB5
        let right_3 = [0xB3; 32];
        let right_4 = [0xB4; 32];
        let right_5 = [0xB5; 32];
        tree.insert_simple(
            right_3,
            Point::Specific {
                slot: 3,
                hash: right_3,
            },
            3,
            3,
            Some([2; 32]),
        );
        tree.insert_simple(
            right_4,
            Point::Specific {
                slot: 4,
                hash: right_4,
            },
            4,
            4,
            Some(right_3),
        );
        tree.insert_simple(
            right_5,
            Point::Specific {
                slot: 5,
                hash: right_5,
            },
            5,
            5,
            Some(right_4),
        );

        // 2) Initially, right fork tip (5th node total) is best.
        tree.recompute_best_tip();
        assert_eq!(tree.best_tip_hash(), Some(right_5));

        // 3-4) Blacklist the 3rd node on the right fork: whole right branch
        // must be ignored, so left tip wins.
        tree.blacklist.insert(right_3);
        tree.recompute_best_tip();
        assert_eq!(tree.best_tip_hash(), Some(left_tip));

        // 5-6) Move blacklist deeper on right fork: unblacklist right_3,
        // blacklist right_5. Then right_4 should become the best valid tip.
        tree.blacklist.remove(&right_3);
        tree.blacklist.insert(right_5);
        tree.recompute_best_tip();
        assert_eq!(tree.best_tip_hash(), Some(right_4));
    }

    #[test]
    fn big_recursive_traverse() {
        fn hash_of(i: u64) -> [u8; 32] {
            let mut h = [0u8; 32];
            h[..8].copy_from_slice(&i.to_le_bytes());
            h
        }

        fn recursive_walk(tree: &ChainTree, hash: [u8; 32], visited: &mut u64) {
            *visited += 1;
            if let Some(parent) = tree.prev_hash(&hash) {
                recursive_walk(tree, parent, visited);
            }
        }

        let mut tree = ChainTree::new();

        // Mainnet K=2160, so no more than 2160 nested calls in real network.
        let n = 10_000u64;
        for i in 1..=n {
            let hash = hash_of(i);
            let prev = (i > 1).then(|| hash_of(i - 1));
            tree.insert_simple(hash, Point::Specific { slot: i, hash }, i, i, prev);
        }

        let mut visited = 0u64;
        recursive_walk(&tree, hash_of(n), &mut visited);

        assert_eq!(visited, n, "must recursively process all {n} records");
    }
}

//! The action catalogue — the shipped adversary mechanics re-homed as
//! behaviour-tree [`LeafAction`](super::tree::actions::LeafAction)s.
//!
//! Each leaf, when active this tick, writes its slice of the slot's
//! [`ControlSignal`](super::tree::control::ControlSignal) and returns a status
//! (always `Running` while active — flow gating lives in `Condition`
//! behaviours, per the gating house rule). One file per action so a contributor
//! can add one without touching the others.
//!
//! These coexist with the legacy hook-trait behaviours in
//! [`super::behaviours`] during the migration; the hook versions are removed in
//! a later phase.

pub mod announce_dangling;
pub mod announce_equivocate;
pub mod announce_flood;
pub mod announce_size_lie;
pub mod announce_slot_skew;
pub mod blacklist_blocks;
pub mod cert_suppressor;
pub mod non_member_cert;
pub mod single_bls_cert;
pub mod wrong_context_cert;
pub mod wrong_len_cert;
pub mod deep_reorg;
pub mod drop_inbound;
pub mod echo_to_source;
pub mod double_vote;
pub mod fake_announce;
pub mod fake_eb;
pub mod lazy_voter;
pub mod lie_about_eb_size;
pub mod net_flood;
pub mod rb_equivocator;
pub mod t22;
pub mod insert_eb_transaction_before;
pub mod withhold_txs;
pub mod tx_flood;
pub mod fetch_flood;
pub mod vote_flood;
pub mod vote_replay;
pub mod withhold_eb_announce;
pub mod eb_burst;

pub use announce_dangling::AnnounceDangling;
pub use announce_equivocate::AnnounceEquivocate;
pub use announce_flood::AnnounceFlood;
pub use announce_size_lie::AnnounceSizeLie;
pub use announce_slot_skew::AnnounceSlotSkew;
pub use blacklist_blocks::BlacklistBlocks;
pub use cert_suppressor::CertSuppressor;
pub use fetch_flood::FetchFlood;
pub use deep_reorg::DeepReorg;
pub use drop_inbound::DropInboundPeers;
pub use echo_to_source::EchoToSource;
pub use double_vote::DoubleVote;
pub use fake_announce::FakeAnnounce;
pub use fake_eb::{DummyTxEb, HollowEb, LoadedTxEb, MalformedEb, PhantomTxEb};
pub use lazy_voter::LazyVoter;
pub use lie_about_eb_size::LieAboutEbSize;
pub use net_flood::NetFlood;
pub use rb_equivocator::{equivocation_bucket, RbHeaderEquivocator};
pub use t22::T22;
pub use insert_eb_transaction_before::InsertEbTransactionBefore;
pub use withhold_txs::WithholdTxs;
pub use tx_flood::TxFlood;
pub use vote_flood::VoteFlood;
pub use vote_replay::VoteReplay;
pub use withhold_eb_announce::WithholdEbAnnounce;
pub use eb_burst::EbBurst;

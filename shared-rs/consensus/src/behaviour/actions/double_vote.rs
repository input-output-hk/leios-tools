//! `double-vote` — equivocate each won slot into valid block variants that
//! announce the same EB, route one variant to each peer bucket, and vote for
//! them with this node's committee seat (T7 double voting).
//!
//! Sets `praos.production = Equivocate { ways: 2 }`,
//! `praos.outbound = EquivocateRouting { slot, ways: 2, seed }` and
//! `leios.double_vote`. The consumer builds the second variant as a *valid*
//! block (the slot's real VRF proof, a fresh KES signature), unlike
//! `rb-header-equivocator`'s placeholder variant, so honest nodes can adopt
//! either variant and vote for it. With `targets = all` the node then signs one
//! vote per variant: individually valid votes for competing targets. With
//! `targets = tip` it votes only as an honest voter would, which is the control.
//!
//! The routing seed is mixed with the slot, so the split of peers between the
//! two variants differs from one won slot to the next instead of repeating one
//! fixed split for the whole run. Returns `Running` while installed.

use crate::behaviour::tree::actions::LeafAction;
use crate::behaviour::tree::control::{
    ControlSignal, DoubleVoteControl, DoubleVoteTargets, OutboundControl,
};
use crate::behaviour::tree::env::{ConsensusCtx, TickCtx};
use crate::behaviour::tree::Status;
use crate::behaviour::RbProductionStrategy;

/// Two variants per won slot: one per side of the vote.
const WAYS: u8 = 2;

/// Equivocate and double-vote, per [`DoubleVoteControl`].
#[derive(Debug, Clone, Copy)]
pub struct DoubleVote {
    /// Which variants get a vote.
    pub targets: DoubleVoteTargets,
    /// Slots after the announcing slot before the extra votes go out.
    pub delay_slots: u32,
    /// Base seed for the per-slot peer split.
    pub seed: u64,
}

impl DoubleVote {
    /// The routing seed for `slot`: the base seed mixed with the slot, so each
    /// won slot splits the peers afresh.
    pub fn routing_seed(seed: u64, slot: u64) -> u64 {
        seed ^ slot.wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
}

impl LeafAction<ConsensusCtx, ControlSignal> for DoubleVote {
    fn contribute(&mut self, ctx: &TickCtx, out: &mut ControlSignal) -> Status {
        let slot = ctx.state.current_slot;
        out.praos.production = RbProductionStrategy::Equivocate { ways: WAYS };
        out.praos.outbound = OutboundControl::EquivocateRouting {
            slot,
            ways: WAYS,
            seed: Self::routing_seed(self.seed, slot),
        };
        out.leios.double_vote = Some(DoubleVoteControl {
            targets: self.targets,
            delay_slots: self.delay_slots,
        });
        Status::Running
    }

    /// Live-retune the targets or delay without rebuilding the tree.
    fn set_param(&mut self, field: &str, value: &toml::Value) {
        match field {
            "targets" => {
                if let Some(targets) = value.as_str().and_then(DoubleVoteTargets::parse) {
                    self.targets = targets;
                }
            }
            "delay_slots" => {
                if let Some(v) = value.as_integer() {
                    self.delay_slots = v.clamp(0, u32::MAX as i64) as u32;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behaviour::tree::env::NativeChainState;

    fn run(action: &mut DoubleVote, slot: u64) -> (Status, ControlSignal) {
        let state = NativeChainState {
            current_slot: slot,
            ..Default::default()
        };
        let ctx = TickCtx {
            state: &state,
            ..Default::default()
        };
        let mut out = ControlSignal::default();
        let status = action.contribute(&ctx, &mut out);
        (status, out)
    }

    fn double_vote(targets: DoubleVoteTargets) -> DoubleVote {
        DoubleVote {
            targets,
            delay_slots: 3,
            seed: 7,
        }
    }

    #[test]
    fn equivocates_two_ways_and_sets_the_double_vote_control() {
        let mut action = double_vote(DoubleVoteTargets::All);
        let (status, out) = run(&mut action, 100);
        assert_eq!(status, Status::Running);
        assert_eq!(
            out.praos.production,
            RbProductionStrategy::Equivocate { ways: 2 }
        );
        assert_eq!(
            out.praos.outbound,
            OutboundControl::EquivocateRouting {
                slot: 100,
                ways: 2,
                seed: DoubleVote::routing_seed(7, 100),
            }
        );
        assert_eq!(
            out.leios.double_vote,
            Some(DoubleVoteControl {
                targets: DoubleVoteTargets::All,
                delay_slots: 3,
            })
        );
    }

    #[test]
    fn tip_targets_still_equivocate() {
        let mut action = double_vote(DoubleVoteTargets::Tip);
        let (_, out) = run(&mut action, 5);
        assert_eq!(
            out.praos.production,
            RbProductionStrategy::Equivocate { ways: 2 }
        );
        assert_eq!(
            out.leios.double_vote.map(|c| c.targets),
            Some(DoubleVoteTargets::Tip)
        );
    }

    #[test]
    fn routing_seed_changes_with_the_slot() {
        assert_ne!(
            DoubleVote::routing_seed(7, 1),
            DoubleVote::routing_seed(7, 2)
        );
        assert_eq!(
            DoubleVote::routing_seed(7, 1),
            DoubleVote::routing_seed(7, 1)
        );
    }

    #[test]
    fn default_control_signal_has_double_vote_off() {
        assert_eq!(ControlSignal::default().leios.double_vote, None);
    }

    #[test]
    fn set_param_retunes_targets_and_delay() {
        let mut action = double_vote(DoubleVoteTargets::All);
        action.set_param("targets", &toml::Value::String("tip".into()));
        action.set_param("delay_slots", &toml::Value::Integer(5));
        assert_eq!(action.targets, DoubleVoteTargets::Tip);
        assert_eq!(action.delay_slots, 5);
        // Unknown spellings leave the value unchanged.
        action.set_param("targets", &toml::Value::String("both".into()));
        assert_eq!(action.targets, DoubleVoteTargets::Tip);
        action.set_param("delay_slots", &toml::Value::Integer(-1));
        assert_eq!(action.delay_slots, 0);
    }
}

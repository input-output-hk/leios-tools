//! `vote-replay` — send captured honest votes back to the network unchanged.
//!
//! Sets `leios.vote_replay`, so a node that captured honest votes (net-node
//! `leios_vote_replay_capture`) sends `per_tick` of them per tick, byte for
//! byte, or with the signature corrupted. No committee key is needed for any
//! mode: the votes were signed by their honest voters.
//!
//! Probes threats T6 (duplicate accounting / replay) and T12 (votes outside
//! their temporal context), after the 2026-11-20 MusashiNet vote storm. A
//! receiver that forgets a point's votes once newer points push it out (the
//! 128-point bound before rc-2026w47) counts and relays such a vote again.
//! Returns `Running` while installed.

use crate::behaviour::tree::actions::LeafAction;
use crate::behaviour::tree::control::{ControlSignal, VoteReplayControl, VoteReplayMode};
use crate::behaviour::tree::env::{ConsensusCtx, TickCtx};
use crate::behaviour::tree::Status;

/// Replay `per_tick` captured votes per tick, selected by `mode`.
#[derive(Debug, Clone, Copy)]
pub struct VoteReplay {
    /// Which captured votes to send, and whether to corrupt them.
    pub mode: VoteReplayMode,
    /// Votes per tick (`>= 1`).
    pub per_tick: u32,
    /// For the `old` modes: how many blocks before the tip a vote must have
    /// been captured.
    pub min_age_blocks: u32,
}

impl LeafAction<ConsensusCtx, ControlSignal> for VoteReplay {
    fn contribute(&mut self, _ctx: &TickCtx, out: &mut ControlSignal) -> Status {
        out.leios.vote_replay = Some(VoteReplayControl {
            mode: self.mode,
            // At least one; the actuator also bounds it.
            per_tick: self.per_tick.max(1),
            min_age_blocks: self.min_age_blocks,
        });
        Status::Running
    }

    /// Live-retune the replay without rebuilding the tree.
    fn set_param(&mut self, field: &str, value: &toml::Value) {
        match field {
            "per_tick" => {
                if let Some(v) = value.as_integer() {
                    // Stored raw; `contribute` lifts 0 to 1 at actuation.
                    self.per_tick = v.clamp(0, u32::MAX as i64) as u32;
                }
            }
            "min_age_blocks" => {
                if let Some(v) = value.as_integer() {
                    self.min_age_blocks = v.clamp(0, u32::MAX as i64) as u32;
                }
            }
            "mode" => {
                if let Some(mode) = value.as_str().and_then(VoteReplayMode::parse) {
                    self.mode = mode;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay(mode: VoteReplayMode, per_tick: u32) -> VoteReplay {
        VoteReplay {
            mode,
            per_tick,
            min_age_blocks: 16,
        }
    }

    #[test]
    fn sets_the_replay_control() {
        let ctx = TickCtx::default();
        let mut out = ControlSignal::default();
        let s = replay(VoteReplayMode::Old, 100).contribute(&ctx, &mut out);
        assert_eq!(s, Status::Running);
        assert_eq!(
            out.leios.vote_replay,
            Some(VoteReplayControl {
                mode: VoteReplayMode::Old,
                per_tick: 100,
                min_age_blocks: 16,
            })
        );
    }

    #[test]
    fn zero_per_tick_clamps_to_one_vote() {
        let mut out = ControlSignal::default();
        replay(VoteReplayMode::InWindow, 0).contribute(&TickCtx::default(), &mut out);
        assert_eq!(out.leios.vote_replay.map(|c| c.per_tick), Some(1));
    }

    #[test]
    fn honest_default_replays_nothing() {
        assert_eq!(ControlSignal::default().leios.vote_replay, None);
    }

    #[test]
    fn set_param_retunes_rate_age_and_mode() {
        let mut a = replay(VoteReplayMode::Old, 100);
        a.set_param("per_tick", &toml::Value::Integer(250));
        a.set_param("min_age_blocks", &toml::Value::Integer(32));
        a.set_param("mode", &toml::Value::String("wrong-sig".into()));
        assert_eq!(a.per_tick, 250);
        assert_eq!(a.min_age_blocks, 32);
        assert_eq!(a.mode, VoteReplayMode::WrongSig);
        // Negative values clamp to 0; an unknown mode or field changes nothing.
        a.set_param("per_tick", &toml::Value::Integer(-5));
        a.set_param("mode", &toml::Value::String("nope".into()));
        a.set_param("count", &toml::Value::Integer(9));
        assert_eq!(a.per_tick, 0);
        assert_eq!(a.mode, VoteReplayMode::WrongSig);
    }
}

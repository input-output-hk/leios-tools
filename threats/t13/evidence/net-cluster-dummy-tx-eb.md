# T13 — Dummy Tx EB on net-cluster (2026-07-21, 50 nodes)

The Rust-only result cited in the [T13 report](../t13-report.md#attacks). It
precedes the Haskell runs in the [case
report](../../shared-evidence/eb-attacks/dummy-tx-eb/report.md) and does not
establish Haskell behaviour.

## Setup

- **Cluster:** `net-rs/net-cluster/configs/sample-cluster-leios-baseline-50.toml`:
  50 `net-node` processes over real mini-protocols, `degree = 5`, mainnet-shaped
  stake, release build. About 70 % of nodes are zero-stake relays and the rest
  are 14 equal pools of about 7.2 % each, so the tested points are 7.2 %, 14.4 %
  and 21.6 % (1, 2 and 3 adversarial pools), all below 25 %.
- **Attack:** behaviour `behaviours/attacks/dummy-tx-eb.bt`. The adversary
  announces an EB of `n_txs` fabricated transactions whose bodies it serves, so
  honest voters pass the `MissingTX` availability check.
- **Runs:** each stake point ran from a fresh cluster restart. The reading is
  the tail average of per-slot sensor snapshots once the window of about 20 EBs
  had filled. The fixed cluster seed makes runs largely deterministic.
- **Baseline:** the honest 50-node cluster runs at `missing_tx_rate` of about
  0.09 and `eb_quorum_deficit` of about 0.10, so attack effects are read as
  deltas above baseline.

## Result

| Adversary stake (pools) | `fabricated_eb_certified_rate` | `missing_tx_rate` | `eb_quorum_deficit` |
|---|---|---|---|
| 7.2 % (1) | 1.00 | 0.11 | 0.09 |
| 14.4 % (2) | 1.00 | 0.00 | 0.00 |
| 21.6 % (3) | 1.00 | 0.00 | 0.00 |

Legend: *EB* = endorser block; *pools* = adversarial stake pools;
`fabricated_eb_certified_rate` = fraction of the adversary's fabricated EBs
that reached quorum (1.00 = all); `missing_tx_rate` = fraction of committee vote
decisions declined with `MissingTX`; `eb_quorum_deficit` = shortfall of EBs
reaching quorum.

Every fabricated EB was certified at every tested stake. This is a per-EB
soundness property, not a stake-threshold effect: net-node's voting path checks
that transactions are available (`MissingTX`), not that they are valid, so
servable fabricated transactions pass. Haskell nodes validate transaction
content, so this result set up the Haskell test; it does not by itself show a
live vulnerability.

# T7 — Double voting: detailed run record

The record behind the [T7 report](../t7-report.md): per-run tables, verdict rules, how to run the harness by hand, and open items.

**Status:** prelim. Six counted fresh-devnet runs, three per build, 2026-12-02 to 2026-12-03; two further w47 runs were INCONCLUSIVE and not counted.
**Target:** 3 Haskell block-producing nodes holding 80 % of stake on the local proto-devnet, on rc-2026w46 (`cardano-node` 11.2.0.164, rev `76dc8086`, consensus `e65115275`) and rc-2026w47 (rev `b9c1dbea`, consensus `d91b35575`).
**Attacker:** net-rs (node-0), a 20 % pool with a committee seat (voter 3). On each slot it wins it produces two valid ranking blocks (RBs) announcing the same endorser block (EB), sends one to each half of its peers and signs a vote for each.
**Threat (threat model T7):** "Double voting". Effect: multiple certificates, resource waste. Resources: stake for voting eligibility. Mitigation: chain selection prioritizes RB inclusion.
**Harness:** `make -C proto-devnet t6t12 T6T12_LAYOUT=d4` (`proto-devnet/scripts/t6t12.sh`, `t6t12_test.py`, `t6t12_report.py`, `test_t6t12_test.py`, `test_t6t12_report.py`).

---

## 1. Finding

w46 counts a double-voting seat twice; w47 does not. On w46, in every A8 election of every run, every node counted net-rs's votes for both blocks, including the one its chain did not hold (78 of 78 election–node pairs). On w47 no node ever counted a net-rs vote for a block off its own chain; a node counted both only when its chain switched from one block to the other between the two votes (3 election–node pairs over three runs). No election was certified twice on either build.

| Arm | Build | Runs | Verdicts | Off-chain double counts | Switch double counts | Split elections | Certified elections | Two certificates |
|---|---|---|---|---|---|---|---|---|
| A8 | w46 | 3 | DOUBLE-COUNTED ×3 | 24, 24, 30 | 0 | 5/8, 3/8, 7/10 | 1/8, 1/8, 3/10 | 0 |
| A8 | w47 | 3 | SWITCH-COUNTED ×2, SINGLE-COUNTED ×1 | 0 | 2, 0, 1 | 8/11, 5/11, 8/11 | 1/11, 1/11, 1/11 | 0 |
| A9 | w46 | 3 | SINGLE-COUNTED ×3 | 0 | 0 | 2/9, 5/12, 3/4 | 5/9, 3/12, 1/4 | 0 |
| A9 | w47 | 3 | SINGLE-COUNTED ×3 | 0 | 0 | 5/7, 5/8, 6/11 | 2/7, 2/8, 1/11 | 0 |

Legend: *A8* = net-rs votes for both blocks of each election; *A9* = the control, the same equivocation with net-rs's usual single vote; *election* = one slot net-rs won and equivocated, whose two blocks *v0* and *v1* announce the same EB; *off-chain double count* = an election–node pair in which the node counted net-rs's votes for both blocks, one of them for a block not on its chain at the time; *switch double count* = one in which each counted vote was for the block on the node's chain at that moment, the chain having switched in between; *split* = the honest votes went to both blocks; *certified* = a block of the election was certified on some node. Values are per run, in run order (§6.1). All 12 verdicts match the expectations registered before the runs.

**What this establishes.**
- **w46 counts a vote for any block.** A seat that signs one vote per competing block has both counted by every node that receives them. This is the precondition for two certificates per election.
- **w47's vote window removes the off-chain count.** A vote counts only if its block is one of the newest 8 of the receiver's chain (#2534). A node therefore counts net-rs's vote only for the block it holds, and counts the other one only after its own chain moves to it.
- **No second certificate at 20 % stake.** Two certificates for one election need at least 50 % of the stake voting for both blocks (§3). The cost of the attack at this stake is certification: an election whose honest votes split between the two blocks is certified for neither, in A8 and A9 alike.
- **The Haskell nodes vote on equivocated slots, contrary to CIP-0164.** CIP-0164 lets a committee member vote only if it "has **not** detected any equivocating RB header for the same slot". Neither build applies that rule. Over the eight runs, 264 of 315 Haskell votes for a block of an equivocated slot came after the voting node had itself traced that slot as an equivocation (§6.6). The vote split that costs certification here exists because of that gap. net-rs applies the rule and abstains.

**What is not established.** Two certificates for one election, which need a double-voting stake of 50 % or more, are not tested; a stake change needs approval (§8). Competing EBs with different contents (EB equivocation, T5) are not tested: both blocks here announce the same EB. The CIP-0164 finding is from the w46 and w47 code and runs and has not been checked against the current Leios branch. rc-2026w48 is untested.

## 2. Risk assessment

Recorded in the [T7 report](../t7-report.md#risk-assessment).

## 3. Threat and scope

The threat model: "Double voting (voting on multiple conflicting EBs for the same voting period) can enable multiple certificates for conflicting transaction sets, wasting bandwidth and processing resources. However, the protocol's design limits the impact through equivocation detection and the principle that only RB inclusion affects chain selection, not certificate existence alone" ([threat model v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)). The Red Team summary: "An eligible voter signs individually valid votes for competing targets, supplied by producer equivocation or an existing fork. These are distinct votes, not byte-identical replays."

In w46 and w47 a vote names the RB that announces an EB, not the EB, and signs only that RB's hash. Two RBs announcing one EB are therefore two vote targets for one election, and a seat that signs both has double voted. This report makes the two targets by producer equivocation: net-rs, which is both the slot leader and a voter, produces two valid RBs for one slot. Replays of the same vote are T6 ([`t6-run-record.md`](t6-run-record.md)); votes with invalid signatures or targets are T12 ([`t12-run-record.md`](t12-run-record.md)).

**Quorum arithmetic.** The devnet committee is the four pools: three Haskell pools of 24 T each (weight 0.2667) and net-rs with 18 T (0.2), against a threshold of 0.75. A certificate is per announcing block. Certificates for both blocks need `a + h1 ≥ 0.75` and `a + h2 ≥ 0.75` with `h1 + h2 ≤ 1 − a`, so the double-voting stake `a` must be at least 0.5. With net-rs at 0.2, a 2:1 honest split gives the larger side 0.533 + 0.2 = 0.733 < 0.75, and neither block is certified. A 3:0 split certifies the block all three honest nodes hold, with or without net-rs's vote. A8 and A9 therefore certify the same elections: those without a split. What the test measures is whether nodes count one seat twice, the precondition for a larger adversary.

Out of scope:
- A double-voting stake of 50 % or more, the only case in which two certificates are possible (needs a genesis stake change).
- The same key signing under different voter ids (a T12 signature case).
- Competing EBs with different contents (T5), and forks that arise without an equivocating leader.
- rc-2026w48, shared testnets.

## 4. Method

### 4.1 One run (layout D4)

1. **Reset and bring up.** Each run resets the proto-devnet: three Haskell block producers on the build under test, plus net-rs as the fourth pool (20 % stake, `NETRS_FORGE=1`). Genesis and stake are unchanged.
2. **Warm-up.** Until node1 logs its first certificate.
3. **Restart net-rs.** A net-rs started at genesis with the Haskell nodes never serves its blocks to them: each Haskell ChainSync client intersects with it at Origin, and net-rs's server then answers "at tip" for ever (bead `oq1`). The driver restarts net-rs once the chain is deep, as `make smoke` does, and waits up to 15 min for a block whose issuer is not a Haskell pool on node1's chain.
4. **Baseline**, 10 min, nothing armed.
5. **A9** for 15 min, then 5 min of recovery.
6. **Reconnect check:** every node has received from net-rs since A9 ended.
7. **A8** for 15 min, then 5 min of recovery.

A run takes about 60 min. The driver then collects the filtered node logs, net-rs's log and events, and `ps` samples, and runs the classifier.

### 4.2 Two valid blocks for one slot

- **The second block.** A slot's VRF proof depends only on the slot, the epoch nonce and the pool's VRF key, so it is valid for any block in that slot. net-node's `produce_valid_equivocation` copies the primary block's header (VRF proof, body hash, announced EB, operational certificate), changes only the protocol minor version, so the header hash differs, and signs it again with the KES key. Both blocks carry the same body. Two blocks of one slot from one issuer tie in Praos chain selection, so a node keeps the one it received first.
- **Routing.** On the equivocated slot only, net-rs's ChainSync server sends each peer one block, chosen by a seed mixed with the slot, so the split of the three Haskell nodes changes from slot to slot. Relay between the Haskell nodes can still bring one block to a node first.
- **Votes.** Under A8, net-rs signs one vote per block with its seat, 3 slots after the election, and sends them again 3 slots later, through the same replay path T6 uses (`NetworkCommand::ReplayLeiosVotes`), because the vote for the primary block has the same bytes as net-rs's ordinary vote and would otherwise be dropped as already sent.

The `double-vote` behaviour leaf is in leios-tools PR #126; the producer and the vote sender are in net-node (`production.rs`, `consensus/leios/double_vote.rs`).

### 4.3 Arms

| Arm | net-rs | w46 expected | w47 expected |
|---|---|---|---|
| A9 | Two valid blocks per won slot, one per peer bucket; its usual single vote (`targets = "tip"`) | SINGLE-COUNTED | SINGLE-COUNTED |
| A8 | As A9, plus a vote for each block at slot + 3, sent again at slot + 6 (`targets = "all"`) | DOUBLE-COUNTED | SINGLE-COUNTED or SWITCH-COUNTED |

Legend: *peer bucket* = the half of net-rs's peers a block is routed to. The w47 expectation for A8 lists two classes because whether a node's chain switches between the two sends depends on when the next block arrives; both mean "counted only for the block on the receiver's chain".

### 4.4 Measures

Computed per arm over the elections whose `VoteEquivocation` event falls in the attack window. Votes for those elections count whenever they arrive.

| Id | Metric | Source |
|---|---|---|
| M8 | Elections; those with honest votes; those whose honest votes split | `VoteEquivocation`, `LeiosVoted` |
| M9 | Per election and node: the blocks its chain held, in order; switches | `AddedToCurrentChain`, `SwitchedToAFork` |
| M10 | Per election and node: the blocks for which it counted net-rs's vote; double counts, each off-chain or after a switch; off-chain acquires | `LeiosVoteAcquired` with M9 |
| M11 | Per node: elections in which it received net-rs's votes for both blocks | `LeiosNotify.Remote.Receive.Votes`, `DoubleVoteSent` |
| M12 | Certified blocks per election; elections with two certified blocks | `LeiosCertified` |
| M13 | Honest double votes; announcements flagged as equivocations; `LeiosNotVoted` reasons | `LeiosVoted`, announcement traces, `LeiosNotVoted` |

Legend: *off-chain acquire* = a counted net-rs vote, single or double, for a block not on the node's chain. `LeiosVoteAcquired {rbHash, voterId}` is traced only when a node counts a vote. The chain-selection traces list, at `DDetailed`, the headers added to the node's chain, so the classifier knows which block each node held when it counted each vote.

### 4.5 Verdict rules (`t6t12_report.py`)

In order:

1. **INCONCLUSIVE** if the run was not fresh.
2. **TWO-CERTIFICATES** if any election has both blocks certified on any node.
3. **INCONCLUSIVE** if the baseline certified nothing; net-rs's voter id is unknown; fewer than 3 elections have honest votes; no node counted any net-rs vote for a block of an election; or (A8) some node received net-rs's votes for both blocks in no election.
4. **SINGLE-COUNTED** if there is no double count.
5. **DOUBLE-COUNTED** if any double count is off-chain.
6. **INCONCLUSIVE** if a double count is on a node without chain-selection traces.
7. **SWITCH-COUNTED** otherwise: every double count followed a switch of the node's chain.

Certification and M13 are reported and never change a verdict. Exit 0 when every verdict matches its expectation, 2 otherwise.

## 5. How to run it manually (no AI control)

### 5.1 One run

```bash
make -C proto-devnet t6t12 T6T12_BUILD=w46 T6T12_LAYOUT=d4 T6T12_ALLOW_FORGE=1   # about 60 min
make -C proto-devnet t6t12 T6T12_BUILD=w47 T6T12_LAYOUT=d4 T6T12_ALLOW_FORGE=1
```

Each run resets the devnet and needs `T6T12_ALLOW_FORGE=1`, because net-rs forges as the fourth pool. It writes `report.md` and `report.json` to `proto-devnet/t6t12-runs/<run_id>/`, prints one verdict line per arm and exits 0 if both match. The other knobs are those of [`t6-run-record.md`](t6-run-record.md) §5.3.

### 5.2 Summary over several runs

```bash
python3 proto-devnet/scripts/t6t12_report.py --summary proto-devnet/t6t12-runs/<run_id>/ ...
```

### 5.3 Reading the report

Each arm's section of `report.md` has a "Double voting (T7)" part: a totals table (M8–M13), then one row per election. A cell reads, for example, `chain v0→v1; vote v0; net-rs v0+v1 (after-switch)`: the node's chain held v0 and then v1, it voted for v0, and it counted net-rs's votes for both blocks, each while that block was on its chain. `Got both` lists the nodes that received both of net-rs's votes. Then come the counts of flagged equivocation announcements, `LeiosNotVoted` reasons and teardowns of net-rs.

### 5.4 Inspect the traces by hand

```bash
B=proto-devnet/t6t12-runs/<run_id>/raw
# net-rs: each equivocated slot, its two blocks, and each double-vote send
gzcat $B/cluster-events.jsonl.gz | grep -E '"(VoteEquivocation|DoubleVoteSent)"'
# one election on one node: chain, own vote, and counted votes (v0/v1 hash prefixes from the line above)
gzcat $B/node1.log.gz | grep -E '<v0-prefix>|<v1-prefix>' | \
  grep -E 'AddedToCurrentChain|SwitchedToAFork|LeiosVoted|LeiosVoteAcquired|LeiosCertified'
# the node's own equivocation flag for that slot, to compare with its LeiosVoted time
gzcat $B/node1.log.gz | grep '"equivocation":true' | grep '"electionSlot":"<slot>"' | head -1
```

## 6. Results

### 6.1 Every run

| Run | Build | Arm | Verdict | Elections | Honest votes | Split | Got both | Off-chain | Switch | Certified | Attack M4 | Baseline M4 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| t024 | w47 | A9 | SINGLE-COUNTED | 7 | 7 | 5 | — | 0 | 0 | 2 | 39/43 | 28/28 |
| t024 | w47 | A8 | SWITCH-COUNTED | 11 | 9 | 8 | 11/9/9 | 0 | 2 | 1 | 33/41 | 28/28 |
| t025 | w46 | A9 | SINGLE-COUNTED | 9 | 7 | 2 | — | 0 | 0 | 5 | 48/50 | 23/23 |
| t025 | w46 | A8 | DOUBLE-COUNTED | 8 | 6 | 5 | 8/8/8 | 24 | 0 | 1 | 26/36 | 23/23 |
| t026 (1) | w46 | A9 | SINGLE-COUNTED | 12 | 8 | 5 | — | 0 | 0 | 3 | 33/38 | 32/32 |
| t026 (1) | w46 | A8 | DOUBLE-COUNTED | 8 | 4 | 3 | 8/6/8 | 24 | 0 | 1 | 39/45 | 32/32 |
| t026 (2) | w47 | A9 | SINGLE-COUNTED | 8 | 7 | 5 | — | 0 | 0 | 2 | 38/42 | 24/24 |
| t026 (2) | w47 | A8 | SINGLE-COUNTED | 11 | 6 | 5 | 11/10/8 | 0 | 0 | 1 | 28/33 | 24/24 |
| t026 (3) | w47 | A9 | SINGLE-COUNTED | 11 | 7 | 6 | — | 0 | 0 | 1 | 38/41 | 33/33 |
| t026 (3) | w47 | A8 | SWITCH-COUNTED | 11 | 9 | 8 | 10/11/10 | 0 | 1 | 1 | 34/42 | 33/33 |
| t026 (4) | w46 | A9 | SINGLE-COUNTED | 4 | 4 | 3 | — | 0 | 0 | 1 | 34/37 | 26/26 |
| t026 (4) | w46 | A8 | DOUBLE-COUNTED | 10 | 10 | 7 | 10/9/9 | 30 | 0 | 3 | 39/53 | 26/26 |
| not counted | w47 | A9 | INCONCLUSIVE | 4 | 3 | 1 | — | 0 | 0 | 2 | 37/38 | 28/28 |
| not counted | w47 | A8 | SINGLE-COUNTED | 6 | 5 | 3 | 5/5/5 | 0 | 0 | 2 | 29/32 | 28/28 |
| not counted | w47 | A9 | INCONCLUSIVE | 9 | 7 | 5 | — | 0 | 0 | 2 | 27/32 | 21/21 |
| not counted | w47 | A8 | SINGLE-COUNTED | 7 | 6 | 4 | 7/7/7 | 0 | 0 | 2 | 31/36 | 21/21 |

Legend: *Run* = the run id, the prefix of the run's archive, with the run's order where several runs share an id; the archive of each run is in §7, in the same order; *Honest votes* = elections with at least one Haskell `LeiosVoted` for one of the two blocks; *Got both* = for node1/node2/node3, elections in which the node received both of net-rs's votes (A9 sends one, so —); *Off-chain*, *Switch* = off-chain and switch double counts (§1); *Certified* = elections with a certified block; *Attack M4*, *Baseline M4* = certified / announcing points over the whole attack or baseline window, all points included. No election had two certificates, no Haskell node voted for both blocks of an election, and net-rs produced a valid second block for every election (10–22 per run) with no fallback to an invalid placeholder.

### 6.2 w46: both votes counted, one of them off-chain

In all three w46 A8 arms every node received both of net-rs's votes in nearly every election and counted both: 78 of 78 election–node pairs, each with one vote for a block the node's chain did not hold. One election, traced on node1 (run t025, slot 3027; v0 `851f71cb…`, v1 `c7570a7f…`):

```
01:52:31.025  AddedToCurrentChain   v0, slot 3027            (v1 is never on node1's chain)
01:52:34.006  LeiosVoted            v0, voter 2              (node1's own vote)
01:52:34.006  LeiosCertified        v0
01:52:34.010  LeiosVoteAcquired     v1, voter 3, tally 0.2   (net-rs's vote for the other block, counted)
```

The certificate for v0 came from the three honest votes. net-rs's vote for v1 was still added to v1's tally, which on w46 has no window to refuse it.

### 6.3 w47: counted only for the block on the chain

In the six w47 A8 arms, counted or not, no node counted a net-rs vote for a block off its chain (0 off-chain acquires), although every node received both votes in nearly every election. Each node counted net-rs's vote for the block it held. Three election–node pairs counted both, each after a fork switch. One of them, on node3 (run t026 (3), slot 2541):

```
08:50:52.053  AddedToCurrentChain   v1, slot 2541
08:50:55.006  LeiosVoted            v1, voter 1              (node3's own vote)
08:50:55.031  LeiosVoteAcquired     v1, voter 3              (net-rs's vote for the block node3 holds)
08:50:57.030  SwitchedToAFork       v0 (2541) + child (2546)
08:50:58.031  LeiosVoteAcquired     v0, voter 3              (net-rs's resend, now for the block node3 holds)
```

The other two are node2 and node3 at slot 2351 of run t024, with the same order: v0 held and counted, a switch to v1 and its child at 2357, then net-rs's v1 resend counted. This follows from #2534 as designed: the window refuses a vote for a block outside the newest 8 of the chain, `NotVotable` is not remembered as seen, so a later copy is checked again against the new chain.

### 6.4 Certification

No election had two certified blocks on any node, on either build. The certified elections were those without a split: when the honest votes split 2:1, the larger side reached 0.733 and neither block was certified, as computed in §3. Over the whole attack window (M4) of the six counted runs, 72–87 % of points were certified under A8 and 87–96 % under A9, against 100 % in every baseline. In those runs every point left uncertified in an attack window was a block of one of net-rs's elections; every other point was certified. (In the second run not counted, one uncertified A8 point was not.) No Haskell node voted for both blocks of an election.

### 6.5 Why some elections have no honest votes

In each run some elections had no honest vote (`LeiosNotVoted` reason `chainTipDoesNotAnnounce`, 0–9 per arm): the next block arrived before the vote timer fired, so the node's chain tip no longer announced the EB.

### 6.6 The Haskell nodes vote on equivocated slots (CIP-0164)

CIP-0164, Step 3 (Committee Validation), lists the conditions for a vote; rule 2 is that the committee member "has **not** detected any equivocating RB header for the same slot", after an equivocation detection period of 3·L_hdr. Neither Haskell build applies it. In `LeiosVoting.hs` (`goVote`), identical on w46 (`e65115275`) and w47 (`d91b35575`), a node leaves without voting only through `TooLate`, `ChainTipDoesNotAnnounce`, `NotOnCommittee`, `ClosureUnavailable`, `EbTxsInvalid` or `VoteRejected`; there is no equivocation check. The nodes do detect the equivocation: they trace the announcement of the second block with `"equivocation":true`.

| Run | Build | Haskell votes on equivocated slots | After the node's own equivocation trace |
|---|---|---|---|
| t024 | w47 | 48 | 42 |
| t025 | w46 | 39 | 24 |
| not counted (1) | w47 | 24 | 21 |
| not counted (2) | w47 | 39 | 36 |
| t026 (1) | w46 | 36 | 30 |
| t026 (2) | w47 | 39 | 33 |
| t026 (3) | w47 | 48 | 45 |
| t026 (4) | w46 | 42 | 33 |
| **All** | | **315** | **264** |

Legend: *Haskell votes on equivocated slots* = `LeiosVoted` for either block of an election, summed over the three nodes and both arms; *after the node's own equivocation trace* = the same node had traced that slot's announcement with `"equivocation":true` before it voted.

At slot 1443 of the first not-counted run, for example, all three nodes traced the equivocation at 04:38:04.027 and voted 3 s later. net-rs, built on leios-tools' consensus, applies the rule (`NoVoteReason::EquivocatingRB`) and abstains once a Haskell peer relays the other block back to it.

This matters for T7 as tested here. Under the CIP, honest nodes that detect the equivocation abstain, the election gets no honest votes, and the double voter's two votes have nothing to join: the attack would cost that EB its certificate and nothing more. The w46 off-chain double count (§6.2) is a separate defect and stands either way.

### 6.7 The A9 control and the two runs not counted

net-rs's own vote in A9 reaches the Haskell nodes as a vote for a block of the election only in an election no node saw both blocks of: in a contested one net-rs abstains (§6.6), and on w47 its vote for v0 is not countable where the chain holds v1. Over all eight A9 arms, a net-rs vote for a block was counted in exactly the elections in which every node held v0 throughout and someone voted.

| Run | Build | Verdict | Elections every node held v0 throughout | Of those, with honest votes | net-rs block vote counted |
|---|---|---|---|---|---|
| t024 | w47 | SINGLE-COUNTED | 1356, 1569 | 1356, 1569 | 1356, 1569 |
| t025 | w46 | SINGLE-COUNTED | 1129, 1320, 1420, 1833 | all four | all four |
| not counted (1) | w47 | INCONCLUSIVE | 1331 | — | — |
| not counted (2) | w47 | INCONCLUSIVE | 1792 | — | — |
| t026 (1) | w46 | SINGLE-COUNTED | 1755 | 1755 | 1755 |
| t026 (2) | w47 | SINGLE-COUNTED | 1694, 1796 | 1694, 1796 | 1694, 1796 |
| t026 (3) | w47 | SINGLE-COUNTED | 1760, 1977 | 1977 | 1977 |
| t026 (4) | w46 | SINGLE-COUNTED | 1831 | 1831 | 1831 |

Legend: numbers are election slots.

The A9 rule "a node counted some net-rs vote for a block of an election" therefore passes by chance. In each of the two runs not counted, the one uncontested election had no honest vote, because the next block arrived first, so A9 was INCONCLUSIVE; the run was repeated on a fresh devnet, as the rules require. Their A8 arms (SINGLE-COUNTED, matching) are reported in §6.1 and do not count. The rule was not changed after the runs.

### 6.8 Disconnects

No connection was torn down by a vote in any run. Every other teardown of net-rs in the eight runs (51) was a ChainSync `HeaderError (… UnexpectedPrevHash …)`, except one `ExnLeiosClosureTooBig` during the warm-up of t026 (4), outside every measured window (an honest net-rs EB above the 1 MB closure limit, bead `45i`).

The `UnexpectedPrevHash` teardowns come from the attacker's routing, not from the Haskell nodes. net-rs's ChainSync server sends a peer the second block but keeps that peer's cursor on the primary block. When net-rs's next block extends v0, a peer that took v1 receives a header whose parent net-rs never sent it, and rejects the stream (bead `hh9`). In t024 and t025, where they were traced by hand, each followed a split election that resolved to v0. They occur in both arms and can delay a later election's votes to that peer; the `Got both` counts show every node still received both votes in most elections.

## 7. Evidence

[`evidence/`](./) holds one archive per run. Each holds `attempt.json` (build, layout, windows, arm parameters, state times), `report.json` and `report.md` (the classifier's output), and `raw/`: the filtered node logs `node<i>.log.gz` (votes, chain-selection traces, flagged announcements, teardowns), `netrs.log.gz`, `cluster-events.jsonl.gz` (`VoteEquivocation`, `DoubleVoteSent`) and `ps.jsonl`.

| Run | Archive | Build | Counted |
|---|---|---|---|
| t024 | [`t024-w47-d4-20261202T230642Z`](t024-w47-d4-20261202T230642Z.tar.gz) | w47 | yes |
| t025 | [`t025-w46-d4-20261203T010201Z`](t025-w46-d4-20261203T010201Z.tar.gz) | w46 | yes |
| not counted (1) | [`t026-w47-d4-20261203T041358Z-not-counted`](t026-w47-d4-20261203T041358Z-not-counted.tar.gz) | w47 | no: A9 INCONCLUSIVE |
| not counted (2) | [`t026-w47-d4-20261203T051417Z-not-counted`](t026-w47-d4-20261203T051417Z-not-counted.tar.gz) | w47 | no: A9 INCONCLUSIVE |
| t026 (1) | [`t026-w46-d4-20261203T061215Z`](t026-w46-d4-20261203T061215Z.tar.gz) | w46 | yes |
| t026 (2) | [`t026-w47-d4-20261203T070838Z`](t026-w47-d4-20261203T070838Z.tar.gz) | w47 | yes |
| t026 (3) | [`t026-w47-d4-20261203T080829Z`](t026-w47-d4-20261203T080829Z.tar.gz) | w47 | yes |
| t026 (4) | [`t026-w46-d4-20261203T090909Z`](t026-w46-d4-20261203T090909Z.tar.gz) | w46 | yes |

Legend: *Archive* = `evidence/<name>.tar.gz`, named after the run id, build, layout and start time (UTC).

Before the first D4 run, the smoke gate passed on the new net-node build and a c0 checkpoint on w47 was BASELINE-OK. The extended classifier reproduces all 14 T6/T12 reports byte for byte.

## 8. Open items

1. **Two certificates.** Only a double-voting stake of 50 % or more can certify both blocks of an election (§3). Testing it needs a genesis stake change, which the devnet guardrails forbid without approval.
2. **CIP-0164 equivocation rule** (bead `b4i`). The Haskell builds vote after detecting an equivocating RB header for the same slot. Check the current Leios branch before reporting it upstream.
3. **ChainSync cursor after a routed block** (bead `hh9`). net-rs's routing produces `UnexpectedPrevHash` teardowns that are an artifact of the attacker, not a Haskell defect.
4. **The A9 delivery rule passes by chance** (§6.7); two w47 runs were repeated because of it.
5. **Same key under different voter ids**, competing EBs with different contents (T5), and rc-2026w48 are untested.
6. **Scale.** Three Haskell nodes and net-rs on one host; one double voter at 20 % stake.

## 9. Next steps

1. Confirm the CIP-0164 finding against the current Leios branch and raise it with the consensus team.
2. With approval for a stake change, run A8 with a double-voting stake of 50 % or more, to test whether two certificates form and what chain selection and ledger application do with them.
3. Fix the routing cursor in leios-tools (`hh9`) so the attacker's stream stays consistent.
4. Run D4 on rc-2026w48.

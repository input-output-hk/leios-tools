# Threat T7: Double voting, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: December 2026; final report: 8 December
2026

## Abstract

T7 tests whether a committee member that signs valid votes for two competing
blocks has both counted, and whether that gives one election two certificates.
In these builds a vote names the ranking block (RB) that announces an endorser
block (EB), so a slot leader that produces two valid RBs announcing the same EB
creates two vote targets for one election. In six counted proto-devnet runs,
three per release candidate, a net-rs pool with 20 % of the stake did this on
every slot it won, and voted for both blocks. On rc-2026w46 every node counted
both of its votes in every election, one of them for a block the node's chain
did not hold. On rc-2026w47 a node counted net-rs's vote only for the block on
its chain; it counted both only in three cases, each after its chain had
switched from one block to the other. No election was certified twice, which
would need at least half the stake voting for both blocks.

This is a positive finding for rc-2026w46, whose nodes count one seat twice, and
a negative one for rc-2026w47. At 20 % stake the attack's cost is certification:
an election whose honest votes split between the two blocks is certified for
neither, so 72–87 % of points were certified while net-rs double voted and 87–96
% while it voted once, against 100 % in every baseline. The honest votes split
because the Haskell nodes vote on a slot after detecting its equivocation, which
CIP-0164 forbids: 264 of 315 honest votes on equivocated slots came after the
voting node had itself traced the equivocation. Two certificates, competing EBs
with different contents and rc-2026w48 were not tested.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Medium**

Mitigation: **rc-2026w47**; status: **verified**. A node counts a double voter
only for the block on its chain; verified in the rc-2026w47 runs. Nodes still
vote after detecting an equivocation, contrary to CIP-0164.

Impact was assessed as low because, even unmitigated on rc-2026w46, where every
node counted a double voter's votes for both blocks of an election, no election
was certified twice at 20 % stake; the vote split cost each split election its
certificate. On rc-2026w47 a node counts the double voter only for the block on
its chain. Effort was
assessed as medium because the attack needs a stake pool that wins slots and
holds a committee seat.

## Attacks

The threat model describes double voting as "voting on multiple conflicting EBs
for the same voting period", which "can enable multiple certificates for
conflicting transaction sets, wasting bandwidth and processing resources", and
limits its impact by "equivocation detection and the principle that only RB
inclusion affects chain selection" ([threat model
v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)).
The Red Team summary describes an eligible voter signing "individually valid
votes for competing targets, supplied by producer equivocation or an existing
fork". Replays of one vote are [T6](t6-report.md), and invalid votes are
[T12](t12-report.md).

In rc-2026w46 and rc-2026w47 a vote signs only the hash of the RB that announces
an EB. Two RBs that announce one EB are therefore two targets for one election,
and a seat that signs both has double voted. The test made the two targets by
producer equivocation. A slot's VRF proof depends only on the slot, the epoch
nonce and the pool's VRF key, so it is valid for any block in that slot. On each
slot it won, net-rs copied its block's header, changed only the protocol minor
version so that the hash differed, and signed the copy again with its KES key.
Both blocks carried the same body and announced the same EB. Two blocks of one
slot from one issuer tie in Praos chain selection, so a node keeps the one it
receives first. net-rs's ChainSync server sent each peer one of the two, chosen
per slot by a seed, so the split of the three Haskell nodes changed from slot to
slot, and relay between the Haskell nodes could still bring a node the other
block first. Each such slot is an election, with blocks v0 and v1.

The devnet committee is the four pools: three Haskell pools of weight 0.2667
each and net-rs with 0.2, against a quorum of 0.75. A certificate is per block,
so certificates for both blocks of one election need a double-voting stake of at
least 0.5. With net-rs at 0.2, a 2:1 split of the honest votes gives the larger
side 0.733, short of quorum, and a 3:0 split certifies the block all three
honest nodes hold, with or without net-rs. The test therefore measures whether
nodes count one seat twice, the precondition for a larger adversary.

Two arms used the same equivocation. In A9, the control, net-rs cast its usual
single vote. In A8 it signed a vote for each block 3 slots after the election
and sent both again 3 slots later. They go through the replay path T6 uses,
because the vote for the primary block has the same bytes as net-rs's ordinary
vote and would otherwise be dropped as already sent. The `double-vote` behaviour
is in leios-tools PR #126.

Each run reset the proto-devnet: three Haskell block producers holding 80 % of
the stake, on rc-2026w46 (`cardano-node` 11.2.0.164, rev `76dc8086`, consensus
`e65115275`) or rc-2026w47 (rev `b9c1dbea`, consensus `d91b35575`), with net-rs
as the fourth pool, forging. Genesis and stake were unchanged. After a warm-up
to the first certificate, the driver restarted net-rs, because a net-rs started
at genesis with the Haskell nodes never serves them its blocks, and waited for
one of its blocks on node1's chain. It then ran a 10-minute baseline, A9 for 15
minutes, 5 minutes of recovery, A8 for 15 minutes and 5 minutes of recovery:
about an hour per run, between 2 and 3 December 2026.

The harness (`make -C proto-devnet t6t12 T6T12_LAYOUT=d4`) kept the filtered
node logs: the votes each node cast (`LeiosVoted`) and counted
(`LeiosVoteAcquired`, traced only when a node adds a vote), its certificates,
and its chain-selection traces, which show which block the node held when it
counted each vote. An offline classifier
(`proto-devnet/scripts/t6t12_report.py`) followed every election on every node.
A double count is an election and node in which the node counted net-rs's votes
for both blocks. It is off-chain if one of the two was for a block not on the
node's chain at the time, and a switch double count if the node's chain had
moved from one block to the other in between. The verdict was TWO-CERTIFICATES
if any election had both blocks certified on any node, SINGLE-COUNTED if there
was no double count, DOUBLE-COUNTED if any double count was off-chain, and
SWITCH-COUNTED otherwise. A run that was not fresh or whose evidence was too
thin, for example fewer than 3 elections with honest votes or no counted net-rs
vote for any election's block, gave INCONCLUSIVE. A8 was expected to be
DOUBLE-COUNTED on rc-2026w46 and SINGLE-COUNTED or SWITCH-COUNTED on rc-2026w47,
and A9 SINGLE-COUNTED on both.

## Normal behaviour

Every baseline certified every point, 21–33 per run. net-rs produced a valid
second block for every election, 10–22 per run, and never fell back to an
invalid placeholder. Under A9, net-rs's single vote was counted once, for the
block the node held, and no node counted it twice: SINGLE-COUNTED in all six
counted runs.

The A9 control has a weakness. net-rs abstains on a slot once a Haskell peer
relays it the other block, and on rc-2026w47 its vote for v0 is not countable
where the chain holds v1. Its vote therefore reached the nodes as a vote for an
election's block only in elections where every node held v0 throughout, and it
counted only where some node also voted. Two rc-2026w47 runs had one such
election each, with no honest vote, so their A9 arms were INCONCLUSIVE. Each was
repeated on a fresh devnet, as the rules require, and the rule was not changed.
Their A8 arms, SINGLE-COUNTED, agree with the counted runs.

## Behaviour under the attack

Each run has an evidence archive, named after its run id, build, layout and start
time:

- rc-2026w46:
  [`t025-w46-d4-20261203T010201Z`](evidence/t025-w46-d4-20261203T010201Z.tar.gz),
  [`t026-w46-d4-20261203T061215Z`](evidence/t026-w46-d4-20261203T061215Z.tar.gz),
  [`t026-w46-d4-20261203T090909Z`](evidence/t026-w46-d4-20261203T090909Z.tar.gz);
- rc-2026w47:
  [`t024-w47-d4-20261202T230642Z`](evidence/t024-w47-d4-20261202T230642Z.tar.gz),
  [`t026-w47-d4-20261203T070838Z`](evidence/t026-w47-d4-20261203T070838Z.tar.gz),
  [`t026-w47-d4-20261203T080829Z`](evidence/t026-w47-d4-20261203T080829Z.tar.gz);
- rc-2026w47, not counted:
  [`t026-w47-d4-20261203T041358Z-not-counted`](evidence/t026-w47-d4-20261203T041358Z-not-counted.tar.gz),
  [`t026-w47-d4-20261203T051417Z-not-counted`](evidence/t026-w47-d4-20261203T051417Z-not-counted.tar.gz).

The `report.md` inside each archive holds a totals table per arm and one row per
election, giving for each node the blocks its chain held, its own vote and the
net-rs votes it counted. The `raw/` directory holds the filtered node logs
(`node<i>.log.gz`), net-rs's log (`netrs.log.gz`), its events
(`cluster-events.jsonl.gz`, with each equivocated slot and each double-vote
send) and the CPU and memory samples (`ps.jsonl`).

### Double voting on rc-2026w46

In all three rc-2026w46 A8 arms every node counted both of net-rs's votes in
every election: 78 of 78 election–node pairs, each with one vote for a block the
node's chain did not hold. Every arm was DOUBLE-COUNTED. In run `t025`, for
example, v0 of slot 3027 joined node1's chain at 01:52:31.025, and v1 never did.
Node1 voted for v0 and certified it at 01:52:34.006, from the three honest
votes. Four milliseconds later it counted net-rs's vote for v1, bringing v1's
tally to 0.2: rc-2026w46 has no window to refuse it.

### Double voting on rc-2026w47

In the six rc-2026w47 A8 arms, counted or not, no node counted a net-rs vote for
a block off its chain, although every node received both votes in nearly every
election. Each node counted net-rs's vote for the block it held. Three
election–node pairs counted both, each after a fork switch: node2 and node3 at
slot 2351 of run `t024`, and node3 at slot 2541 of run
`t026-w47-d4-20261203T080829Z`. In the last, v1 joined node3's chain at
08:50:52.053; node3 voted for it and counted net-rs's vote for it at 08:50:55.
At 08:50:57.030 node3 switched to v0 and its child, and one second later it
counted net-rs's resent vote for v0, now the block it held. Of the three counted
runs, two A8 arms were SWITCH-COUNTED and one SINGLE-COUNTED. The window refuses
a vote for a block outside the newest 8 of the chain, and a refused vote is not
remembered as seen, so a later copy is checked again against the new chain.

### Certification

No election had two certified blocks on any node, on either build. The certified
elections were those without a split; when the honest votes split 2:1, neither
block was certified. Over the attack windows of the six counted runs, 72–87 % of
points were certified under A8 and 87–96 % under A9, and every point left
uncertified was a block of one of net-rs's elections. No Haskell node voted for
both blocks of an election. Some elections had no honest vote at all
(`LeiosNotVoted`, reason `chainTipDoesNotAnnounce`, 0–9 per arm): the next block
arrived before the vote timer fired, so the node's chain tip no longer announced
the EB.

### Honest votes on equivocated slots

CIP-0164, Step 3, lets a committee member vote only if it "has **not** detected
any equivocating RB header for the same slot", after a detection period of
3·L_hdr. Neither Haskell build applies that rule. In `LeiosVoting.hs`
(`goVote`), identical on rc-2026w46 (`e65115275`) and rc-2026w47 (`d91b35575`),
a node leaves without voting only through `TooLate`, `ChainTipDoesNotAnnounce`,
`NotOnCommittee`, `ClosureUnavailable`, `EbTxsInvalid` or `VoteRejected`. The
nodes do detect the equivocation: they trace the second block's announcement
with `"equivocation":true`. Over the eight runs, 264 of 315 Haskell votes for a
block of an equivocated slot came after the voting node had traced that slot as
an equivocation. At slot 1443 of the first run not counted, for example, all
three nodes traced the equivocation at 04:38:04.027 and voted 3 s later. net-rs,
built on leios-tools' consensus, applies the rule and abstains.

### Disconnects

No connection was torn down by a vote. The other 52 teardowns of net-rs over the
eight runs were 51 ChainSync `UnexpectedPrevHash` errors and one
`ExnLeiosClosureTooBig`, an honest net-rs EB above the 1 MB closure limit during
a warm-up, outside every measured window. The `UnexpectedPrevHash` teardowns
come from the attacker's routing: net-rs sends a peer the second block but keeps
that peer's ChainSync cursor on the primary one, so when its next block extends
v0, a peer that took v1 receives a header whose parent net-rs never sent it.
They occur in both arms and can delay a later election's votes to that peer.

## Discussion

rc-2026w46 counts a vote for any block, so a seat that signs one vote per
competing block has both counted by every node. That is the precondition for two
certificates per election. rc-2026w47's vote window removes the off-chain count:
a node counts the double voter's vote only for the block it holds, and the other
only after its own chain moves to it. Whether that suffices against a
double-voting stake of 50 % or more is not tested.

At 20 % stake the cost is certification, and it is the same with or without the
second vote: A8 and A9 certify the same elections, those without a split. The
split exists because the Haskell nodes vote on an equivocated slot. Under
CIP-0164, nodes that detect the equivocation abstain, the election gets no
honest votes, and the double voter's two votes have nothing to join: the attack
would cost that EB its certificate and nothing more. The off-chain double count
on rc-2026w46 is a separate defect and stands either way. The CIP-0164 finding
comes from the rc-2026w46 and rc-2026w47 code and runs and has not been checked
against the current Leios branch.

The runs used three Haskell nodes and net-rs on one host, with one double voter
at 20 % stake. A double-voting stake of 50 % or more needs a genesis stake
change, which the devnet guardrails forbid without approval. The A9 control
passes by chance, as described above. The same key signing under different voter
ids, competing EBs with different contents (T5) and rc-2026w48 were not tested.

## Results

The recorded T7 result is **positive on rc-2026w46**: every node counts a double
voter's votes for both blocks of an election, one of them for a block off its
chain. It is **negative on rc-2026w47**: a node counts the double voter only for
the block on its chain, and both only after a fork switch. No election was
certified twice at 20 % stake. The Haskell nodes vote after detecting an
equivocation, contrary to CIP-0164, and the resulting vote split cost each split
election its certificate under both arms. All 12 verdicts of the six counted
runs match the expectations registered before the runs. Each archive
re-classifies to the same verdicts from its raw logs: from the repository root,
extract it with `tar -xzf threats/t6_t7_t12/evidence/<run>.tar.gz`, then run
`python3 proto-devnet/scripts/t6t12_report.py <run>`.

The [detailed run record](evidence/t7-run-record.md) contains the per-run
verdicts and counts, the verdict rules, the per-run CIP-0164 counts, the A9
delivery check, how to run the harness by hand, and the open items.

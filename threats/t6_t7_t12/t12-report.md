# Threat T12: Create invalid vote, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: September and November–December 2026;
final report: 8 December 2026

## Abstract

T12 tests whether invalid votes cost honest nodes work or memory. A vote can be
invalid in three ways: its target is a block no node knows, or an old one; its
signature does not decode; or its signature decodes but does not verify. On the
w34 prototype in September 2026, a committee member signing votes for random
block hashes grew every node's memory by about 1.2 KB per vote, with no reclaim.
In eight fresh proto-devnet runs on two release candidates, rc-2026w46 counted
the same flood but bounded its memory with a 128-point vote store, and
rc-2026w47 refused it before doing any work. A vote whose signature does not
decode disconnected the sender on both builds, except on rc-2026w47 when the
vote was for an old block, which its vote window refuses first. A vote carrying
another vote's valid signature was dropped without a disconnect on both builds.
On rc-2026w47 no invalid vote was counted, and none raised a node's CPU by more
than 0.8 % of a core.

This is a negative finding for rc-2026w47 and for the signature cases on both
builds. On rc-2026w46 the flood's memory growth is bounded, but each fabricated
block evicts an honest one, which lets old honest votes be counted again; that
cost, about half a core per node, is reported under [T6](t6-report.md). The
signature tests used a voter id with no committee seat, so a seat holder signing
garbage under its own id is untested, as are rc-2026w48 and the flood's own cost
on rc-2026w46.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Medium**

Effort: **Low**

Mitigation: **prototype-2026w40a**; status: **verified**. The vote store is
bounded to the 128 most recent points (consensus #2367), verified on rc-2026w46;
from rc-2026w47 a vote outside the 8-block window is refused before any work
(#2534), verified in the rc-2026w47 runs.

Impact was assessed as medium because, unmitigated on the w34 prototype, a
committee member signing votes for random block hashes grew every node's memory
by about 1.2 KB per vote with no reclaim, an unbounded growth that a sustained
flood could turn into memory exhaustion. rc-2026w46 bounds the vote store at 128
points, and rc-2026w47 counted no invalid vote and none cost a node more than
0.8 % of a core. Effort was assessed as low because
invalid signatures need only a peer connection, not a committee seat.

## Attacks

The threat model places T12 with the inaction and nuisance attacks: invalid
submissions "create computational overhead for validation but are quickly
detected and discarded" ([threat model
v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)),
with lower throughput and resource waste as the effects and validation before
forwarding as a mitigation. The Red Team summary adds that vote admission "must
check both cryptographic validity and target context, while bounding retained
state". A vote has three fields: the hash of the ranking block (RB) that
announces an endorser block, the voter id and a BLS signature over the hash
alone, with no slot, epoch or endorser-block hash ([w34 vote-accumulation
report](evidence/w34-vote-accumulation-report.md), §2). Any 32-byte value is
therefore a target a seat holder can sign, and nothing in a vote expires. Valid
votes sent again are [T6](t6-report.md), and valid votes for competing blocks
are [T7](t7-report.md).

The first test, on 3 September 2026, ran on the w34 prototype
(`prototype-2026w34`). net-rs, holding a committee key, signed votes for fresh
random RB hashes through its attack API, at 200 per tick and then at 10,000 per
tick for 17 minutes.

The later runs used the proto-devnet of the [T6 report](t6-report.md): three
Haskell block producers holding 80 % of the stake, on rc-2026w46 (`cardano-node`
11.2.0.164, rev `76dc8086`, consensus `e65115275`) or rc-2026w47 (rev
`b9c1dbea`, consensus `d91b35575`), with net-rs as the fourth pool, forging, at
20 % of the stake. Genesis and stake were unchanged. Each run reset the devnet
and cycled a 10-minute baseline, the attack and a recovery. The `vote-replay`
behaviour (leios-tools PR #126) sent the test votes. Four arms carried invalid
votes:

- **A2**, the fabricated flood: each second for 15 minutes, 130 votes for random
  32-byte hashes that no block has, signed with net-rs's own seat, followed by
  100 replayed old honest votes (T6's part of the arm). It ran three times per
  build, between 30 November and 1 December 2026.
- **A4**: a garbage signature, 48 bytes of `0xFF` that are not a BLS12-381 curve
  point, on a vote for a block at least 16 blocks old, for 2 minutes.
- **A5**: the same garbage signature on a vote for one of the newest 4 blocks,
  for 2 minutes.
- **A6**: a vote for one of the newest 4 blocks carrying another captured vote's
  valid signature, for 3 minutes.

A4, A5 and A6 ran once per build, on 1 December 2026, in one run after T6's A3,
each followed by 3 minutes of recovery and armed only after every node was
receiving from net-rs again. They used voter id 65535, which no node had seen,
so that each copy reached signature handling instead of being dropped as already
known.

Both builds trace `LeiosVoteAcquired {rbHash, voterId}` only when they add a
vote, so an invalid vote that is acquired has been counted and relayed. The
harness (`make -C proto-devnet t6t12`) kept net-rs's log and events, the node
logs for the signature runs, and a sample of each node's CPU and memory every 5
seconds. An offline classifier (`proto-devnet/scripts/t6t12_report.py`) gave
each signature arm a verdict. It was DISCONNECTED if a node dropped net-rs
within 10 s of net-rs sending a test vote and logged a vote error, and KEPT if a
node received at least 10 test votes and kept the connection. Missing evidence,
a reused devnet, a baseline that certified nothing or too few test votes
reaching a node gave INCONCLUSIVE. A2's verdict is on its replay and is reported
under T6; its flood is read from the acquire and receive counts.

## Normal behaviour

On w34, before the flood, each node held 12 acquired votes and about 160 MB of
resident memory. On the release candidates, every baseline window certified
every announcing point. Memory drifts without any attack: rc-2026w47 runs with
no flood (T6's A1 runs) grew by −2.3 to +3.3 MB/min. Neither signature run had a
teardown other than those its test votes caused.

## Behaviour under the attack

The w34 result is in the [w34 vote-accumulation
report](evidence/w34-vote-accumulation-report.md). Each later run has an
evidence archive, named after its run id, build, layout and start time:

- A2 on rc-2026w46:
  [`t042-w46-d2-20261130T220401Z`](evidence/t042-w46-d2-20261130T220401Z.tar.gz),
  [`t043r2-w46-d2-20261130T233745Z`](evidence/t043r2-w46-d2-20261130T233745Z.tar.gz),
  [`t043r3-w46-d2-20261201T011233Z`](evidence/t043r3-w46-d2-20261201T011233Z.tar.gz);
- A2 on rc-2026w47:
  [`t042-w47-d2-20261130T211935Z`](evidence/t042-w47-d2-20261130T211935Z.tar.gz),
  [`t043r2-w47-d2-20261130T225139Z`](evidence/t043r2-w47-d2-20261130T225139Z.tar.gz),
  [`t043r3-w47-d2-20261201T002356Z`](evidence/t043r3-w47-d2-20261201T002356Z.tar.gz);
- A4, A5 and A6:
  [`t048-w46-d3-20261201T024304Z`](evidence/t048-w46-d3-20261201T024304Z.tar.gz)
  and
  [`t048-w47-d3-20261201T015819Z`](evidence/t048-w47-d3-20261201T015819Z.tar.gz).

The `report.md` inside each archive holds the per-window CPU, memory,
certification and teardown tables behind the figures below; for the signature
arms it lists each vote-caused teardown with its error text. The `raw/`
directory holds net-rs's log (`netrs.log.gz`) and events
(`cluster-events.jsonl.gz`), the CPU and memory samples (`ps.jsonl`) and, for
the signature runs, the filtered node logs (`node<i>.log.gz`).

### Fabricated targets on w34

Every node acquired the flood. At 200 votes per tick, acquired votes rose from
12 to 129,012 per node, and resident memory from 160 MB to 310 MB, about 1.2 KB
per vote, with no reclaim in the 70 s after disarm. At 10,000 per tick for 17
minutes, memory grew by 4.9–6.8 MB/min per node, about 1 GB per hour over the
three nodes. The nodes stayed up; only a restart released the memory.

### Fabricated targets on the release candidates (A2)

Each node received about 117,000 fabricated votes per run. On rc-2026w46 every
node acquired every one of them. At w34's 1.2 KB per vote, 130 votes per second
would grow memory by about 9 MB/min; the slope during the attack was 1.6–4.4
MB/min, close to rc-2026w47's 0.7–3.8 MB/min, and rc-2026w47 acquired nothing.
The 128-point bound of rc-2026w46 (consensus #2367) caps the vote store: each
fabricated point evicts the oldest one, and the old honest votes replayed after
it are counted again, at about 47 % of a core per node (T6). On rc-2026w47 the
vote window refused every fabricated vote before unpacking or verifying it, and
median CPU moved by at most 0.6 points. Its memory kept rising after disarm, so
the slope is not tied to the flood. Every announcing point was certified in
every window.

### Garbage signatures (A4, A5)

On rc-2026w46 both arms disconnected net-rs: 9–10 drops per node under A4, the
first 0.57 s after arming, and 10 per node under A5, the first after 0.49 s.
Each drop was on LeiosNotify, with a decoder failure, `SigDSIGN BLS12381DSIGN:
deserialisation failed (BLST_BAD_ENCODING)`, raised in the codec before the node
traced the receive. On rc-2026w47, A5 also disconnected net-rs, 10 times per
node, the first 0.64 s after arming, with `LeiosNotifyMalformedVote` naming
voter 65535, so rc-2026w47 reads the signature before, or without, checking the
seat. A4 on rc-2026w47 was KEPT: each node received 120 old garbage votes,
acquired none and kept the connection, because the window refused them before
the signature was read. After each drop net-rs reconnected, and its next garbage
vote dropped it again.

### Wrong signatures (A6)

On both builds a well-formed signature that did not match its vote was dropped
silently: each node received 1,790 such votes on rc-2026w46 and 1,800 on
rc-2026w47, acquired none and kept the connection. Across A4–A6 the largest
per-node increase in median CPU was 0.6–0.8 % of a core on rc-2026w46 and
0.2–0.8 % on rc-2026w47, and every announcing point was certified in every
window.

The classifier first returned INCONCLUSIVE for A4 and A5 on rc-2026w46: its
vote-error pattern expected the word "signature" in the decode error, a wording
guessed before any rc-2026w46 run. The rule stayed the same; the pattern now
also matches `SigDSIGN` and is tested against the real line. Re-classifying
every archive changed only those two verdicts. The first classification is kept
in the rc-2026w46 archive as `report.pre-fix.md`.

## Discussion

w34 checked a vote's committee membership and signature but not its target, so a
seat holder could grow every node's vote store without bound. rc-2026w46 accepts
the same votes but keeps only the 128 most recent points; the memory growth is
gone, and the cost moves to the honest votes the flood evicts. rc-2026w47
refuses a vote whose block is not among the newest 8 of the receiver's chain
before anything else, so fabricated and old targets cost it a decode only.

Signature errors are handled differently by the two builds. rc-2026w46 decodes
the signature in the LeiosNotify codec and disconnects for a malformed one at
any block age. rc-2026w47 unpacks the signature only at validation (#2536), so
only a vote for a recent block with a malformed signature disconnects; a
malformed vote for an old block is refused unread and the connection stays, at
the cost of a decode per vote. A well-formed but wrong signature is dropped
without a disconnect on both builds, which lets a sender keep sending; at the
rates tested this cost under 1 % of a core.

The signature arms used voter 65535, which has no seat, so they do not separate
a bad signature from an unknown seat, and do not test a seat holder signing
garbage under its own id. An out-of-range voter id with a valid signature is
untested. A4–A6 rest on one run per build. Retained state is measured by
resident memory only, because no Haskell metric exposes the vote store's size on
these builds. The flood's own cost on rc-2026w46 is not separated from the
replay it enables. rc-2026w48, which disconnects a peer that sends old votes
(`Consensus.LeiosPeer.VoteTooLate`), was not tested.

## Results

The recorded T12 result is **negative on rc-2026w47**: no invalid vote tested
was counted, votes for fabricated or old blocks were refused before any work, a
malformed signature on a recent vote disconnected the sender, and a wrong
signature was dropped. On rc-2026w46 fabricated targets are counted but the
128-point bound removes the memory growth that w34 showed, and malformed
signatures disconnect the sender at any block age. Every verdict matches the
expectation registered before the runs. Each archive re-classifies to the same
verdicts from its raw logs: from the repository root, extract it with `tar -xzf
threats/t6_t7_t12/evidence/<run>.tar.gz`, then run `python3
proto-devnet/scripts/t6t12_report.py <run>`.

The [detailed run record](evidence/t12-run-record.md) contains the per-run
counts and costs, the verdict rules, how to run the harness by hand, and the
open items.

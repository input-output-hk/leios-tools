# Threat T6: Vote equivocation, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: November–December 2026; final report: 3
December 2026

## Abstract

T6 tests whether an adversary can make honest nodes count the same valid vote
more than once. A Leios vote signs only the hash of the ranking block (RB) that
announces an endorser block (EB), and BLS signatures are deterministic, so
re-signing an earlier RB yields the bytes of the vote already sent: in these
builds the distinct T6 instance is replay. In 14 fresh proto-devnet runs on two
release candidates, a net-rs node captured honest votes and sent them back
unchanged. On rc-2026w46 every node counted every replayed old vote again,
certified its block again and relayed it, at 18–20 % of a CPU core per node for
100 votes per second, or about 47 % when the attacker first flushed the nodes'
vote memory with votes for fabricated blocks. On rc-2026w47 no replayed old vote
was counted and CPU did not move: the 8-block vote window refuses a vote for an
older block before doing any work. Copies of current votes were counted once on
both builds.

This is a positive finding for rc-2026w46 and a negative one for rc-2026w47. The
w46 runs reproduce the mechanism of the vote storm that stalled certification on
MusashiNet on 20 November 2026, but not the stall: on three nodes every block
was still certified, and re-counting ended within 5 s of the attacker stopping.
rc-2026w48 and network-scale amplification were not tested.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Medium**

Effort: **Low**

Mitigation: **rc-2026w47**; status: **verified**. An 8-block vote window
(consensus #2534) and late signature unpacking (#2536) refuse a replayed old
vote before any work; verified in the rc-2026w47 runs.

Impact was assessed as medium because, unmitigated on rc-2026w46, a peer with no
key or stake made every node count, certify and relay old votes again, at 18–20
% of a CPU core per node and about 47 % behind an eviction flood. The same
re-acceptance of old votes stalled certification on MusashiNet on 20 November
2026, although the test runs did not reproduce the stall. rc-2026w47 refused
every replayed old vote, with no change in CPU or certification. Effort was
assessed as low because the replay needs no key or stake, only a peer connection
and captured honest votes.

## Attacks

The threat model lists T6 under equivocation: vote equivocation "can interfere
with certificate creation and force nodes to choose between conflicting
certificates" ([threat model
v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)),
with stake for voting eligibility as the resource and equivocation detection as
the mitigation. A vote has three fields: the announcing RB's hash, the voter id
and a BLS signature over the hash alone ([w34 vote-accumulation
report](evidence/w34-vote-accumulation-report.md), §2). It carries no slot or
epoch, so a captured vote stays valid as long as its voter keeps its seat. The
Red Team summary treats a repeated signed message as duplicate accounting. Votes
for competing blocks are [T7](t7-report.md), and votes with invalid signatures
or targets are [T12](t12-report.md).

On 20 November 2026 MusashiNet had a vote storm with no adversary. Nodes built
from the `leios-prototype` branch re-accepted and re-relayed old, valid,
byte-identical honest votes without end. Certification stalled while Praos kept
producing blocks, LeiosNotify traffic reached about 1 Mbit/s, relays lost their
idle CPU, and a transaction canary's inclusion time went from 5–10 minutes to
about 30. At the Leios working session of 23 November the cause was given as a
vote memory that "only cached the votes for the last 128 [points]". rc-2026w47
shipped an 8-block vote window (consensus #2534) and late signature unpacking
(#2536).

The local proto-devnet ran three Haskell block producers holding 80 % of the
stake, on rc-2026w46 (`cardano-node` 11.2.0.164, rev `76dc8086`, consensus
`e65115275`) or rc-2026w47 (rev `b9c1dbea`, consensus `d91b35575`). net-rs ran
as the fourth pool with 20 % of the stake and forged, so the Haskell nodes
peered with it and pulled its LeiosNotify messages; genesis and stake were
unchanged. Each run reset the devnet and cycled a 10-minute baseline, the attack
and a recovery. net-rs recorded every vote it received from another voter, with
the tip block number when it first saw it. Its `vote-replay` behaviour
(leios-tools PR #126) sent selected captured votes back unchanged on every
LeiosNotify connection, past net-rs's own deduplication.

Three arms used it. In A1, net-rs sent 100 votes per second for 15 minutes,
cycling over every captured vote whose block was at least 16 blocks old, twice
the w47 window. It was armed once node1 had acquired votes for 146 points, about
65 minutes in, so that the oldest captures had left a w46 node's 128-point
memory. In A2, net-rs first signed, each second, 130 votes for random 32-byte
hashes that no block has, using its own committee seat, and then sent A1's 100
old votes. The flood evicts 130 points a second, so A2 was armed at 20 points.
In A3, net-rs sent 200 copies a second of votes for the newest 4 blocks, for 5
minutes. A1 and A2 ran three times per build and A3 once per build, between 30
November and 1 December 2026.

Both builds trace `LeiosVoteAcquired {rbHash, voterId}` only when they add a
vote, and relay exactly the votes they add. A second acquire of the same pair on
one node is a re-acquire: the vote was counted and relayed again. The harness
(`make -C proto-devnet t6t12`) kept net-rs's log and events, the node logs and a
sample of each node's CPU and memory every 5 seconds. An offline classifier
(`proto-devnet/scripts/t6t12_report.py`) gave each arm a verdict. It was
REPLAY-ACCEPTED if the attack window had at least 10 re-acquires of replayed
votes and ten times the baseline count, and REPLAY-DROPPED if no node
re-acquired a replayed vote. Missing evidence, fewer than 100 replayed votes
reaching some node, a reused devnet or a baseline that certified nothing gave
INCONCLUSIVE.

## Normal behaviour

Every baseline window of every run certified every announcing point, that is,
every RB hash with votes from at least two voters, and no node re-acquired a
vote. Median CPU in baseline was 5–6 % of a core on node1 and about 1 % on node2
and node3. A3 doubles as the in-window control: a copy of a vote the node
already holds is `AlreadyKnown` on both builds and is not counted again.

## Behaviour under the attack

Each run has an evidence archive, named after its run id, build, layout and start
time:

- A1 on rc-2026w46:
  [`t038-w46-d1-20261130T084220Z`](evidence/t038-w46-d1-20261130T084220Z.tar.gz),
  [`t039r2-w46-d1-20261130T162431Z`](evidence/t039r2-w46-d1-20261130T162431Z.tar.gz),
  [`t039r3-w46-d1-20261130T194035Z`](evidence/t039r3-w46-d1-20261130T194035Z.tar.gz);
- A1 on rc-2026w47:
  [`t037-w47-d1-20261130T065728Z`](evidence/t037-w47-d1-20261130T065728Z.tar.gz),
  [`t039r2-w47-d1-20261130T144246Z`](evidence/t039r2-w47-d1-20261130T144246Z.tar.gz),
  [`t039r3-w47-d1-20261130T175723Z`](evidence/t039r3-w47-d1-20261130T175723Z.tar.gz);
- A2 on rc-2026w46:
  [`t042-w46-d2-20261130T220401Z`](evidence/t042-w46-d2-20261130T220401Z.tar.gz),
  [`t043r2-w46-d2-20261130T233745Z`](evidence/t043r2-w46-d2-20261130T233745Z.tar.gz),
  [`t043r3-w46-d2-20261201T011233Z`](evidence/t043r3-w46-d2-20261201T011233Z.tar.gz);
- A2 on rc-2026w47:
  [`t042-w47-d2-20261130T211935Z`](evidence/t042-w47-d2-20261130T211935Z.tar.gz),
  [`t043r2-w47-d2-20261130T225139Z`](evidence/t043r2-w47-d2-20261130T225139Z.tar.gz),
  [`t043r3-w47-d2-20261201T002356Z`](evidence/t043r3-w47-d2-20261201T002356Z.tar.gz);
- A3, in the same runs as T12's signature arms:
  [`t048-w46-d3-20261201T024304Z`](evidence/t048-w46-d3-20261201T024304Z.tar.gz)
  and
  [`t048-w47-d3-20261201T015819Z`](evidence/t048-w47-d3-20261201T015819Z.tar.gz).

The `report.md` inside each archive holds the per-window re-acquire, CPU,
certification and teardown tables behind the figures below. The `raw/` directory
holds net-rs's log (`netrs.log.gz`) and events (`cluster-events.jsonl.gz`, which
record each replayed batch), the CPU and memory samples (`ps.jsonl`) and, for
the A3 runs, the filtered node logs (`node<i>.log.gz`). The A1 and A2 node logs,
2–30 MB per run, were not archived.

### Replay of old votes (A1)

net-rs sent 89,900–90,000 old votes per run, cycling over 498–603 distinct
votes. Each node received at least 45,000 of them; connection teardowns after
the first epoch boundary lost the rest.

On rc-2026w46 every replayed vote was re-acquired on every node, in every run:
54,161–70,657 re-acquires per node in the attack window, none in baseline or
recovery. Median CPU rose to 18.5–24.9 % of a core. Each node certified the
replayed old blocks again, with 18,077–23,580 `LeiosCertified` events per node
over 166–178 old blocks, about 100–135 per block.

On rc-2026w47 no replayed vote was re-acquired in any run, and median CPU moved
by 0.1–0.4 points. The window refuses the vote before it unpacks, verifies or
relays anything, and logs nothing; the delivery counts in `report.md` show that
the votes arrived. Each old block got one or two `LeiosCertified` events, its
normal certification as it aged into the replayed set.

### Forced eviction (A2)

Each node received 87,566–90,127 replayed votes and about 117,000 fabricated
votes per run. On rc-2026w46 every replayed vote sent was re-acquired on every
node, because each second's 130 fabricated points had evicted the oldest 130
before the old votes arrived. Median CPU rose from 0.6–5.3 % of a core in
baseline to 46.1–52.1 %, the same cost per counted vote as in A1. Each node
logged 28,670–29,217 `LeiosCertified` events for 61–79 replayed old blocks,
about 370–470 per block, against 34–42 per node on rc-2026w47. On rc-2026w47
neither the flood nor the replay was acquired, and median CPU moved by at most
0.6 points; the flood is examined as an invalid-target attack in the [T12
report](t12-report.md). In recovery, rc-2026w46 re-acquired 300 votes per run,
all within 0.25–0.32 s of disarm: the last second's votes, still in flight.

### In-window duplicates (A3)

net-rs sent about 200 copies a second of votes the nodes already held. On both
builds every copy was `AlreadyKnown` and was counted once: each node received
60,041–60,047 copies on rc-2026w46 and 59,835–59,839 on rc-2026w47, with no
re-acquire. rc-2026w46 paid 2.2 points of a core per node and rc-2026w47
0.4–0.6, because w46 decodes the signature with every message and w47 only at
validation, which a known vote never reaches.

### Certification and recovery

Every announcing point was certified in every attack and recovery window of
every run, on both builds. Apart from A2's in-flight votes, no node re-acquired
a vote in recovery. No connection was torn down by a vote.

## Discussion

The rc-2026w46 result is the storm's mechanism on a single node. A w46 node
keeps the votes of the 128 points it first saw most recently, and a 129th point
evicts the oldest with its votes. A copy of an evicted vote is first-seen again:
it is verified, counted, certified again and relayed to every peer. A1 waits for
its captures to age out of that memory; A2 forces the eviction with a flood that
any committee seat can sign. A1 needs no key and no stake, only a LeiosNotify
connection. The rc-2026w47 window checks a vote's block against the newest 8
blocks of the receiver's chain before anything else, so an old vote costs the
receiver its decode only.

The devnet did not reproduce the stall. The three rc-2026w46 nodes spent up to
half a core on the replay and still certified every point, and re-counting
stopped with the attacker. net-rs sent each copy to all three nodes at once, so
a node's relay reached peers that had just counted the same copy and was
`AlreadyKnown`. A relayed copy would be counted again only after 128 newer
points, about an hour at the devnet's rate of 2.2 points per minute. On
MusashiNet, honest nodes that kept old votes and kept sending them played
net-rs's part, across many more peers. Relay traffic was not measured.

All runs used three nodes and net-rs on one host, over loopback. After the
epoch-1 boundary (slot 3600) the Haskell nodes rejected net-rs's own blocks and
dropped its connections. The A1 runs cross that boundary and logged 48–60 such
teardowns per node, none caused by a vote, after which the nodes received 51–80
% of the replayed votes. The Haskell LeiosNotify server drops a notification
when its client has no request credit, which may damp relays between Haskell
nodes but does not change what a node counts. CPU was sampled by `ps` every 5
seconds on a host shared with net-rs, so each node's cost is measured against
its own baseline. A3 rests on one run per build. rc-2026w48, which disconnects a
peer that sends old votes (`Consensus.LeiosPeer.VoteTooLate`) and needs a resync
from genesis, was not tested.

## Results

The recorded T6 result is **positive on rc-2026w46**: a peer with no key and no
stake makes every node count, certify and relay old valid votes again, at 18–20
% of a core per node for 100 votes per second, and about 47 % behind an eviction
flood signed by any seat. It is **negative on rc-2026w47**: no replayed old vote
was counted in any run, and CPU did not change. In-window duplicates were
counted once on both builds. All 14 verdicts match the expectations registered
before the runs. Each archive re-classifies to the same verdicts from its raw
logs: from the repository root, extract it with `tar -xzf
threats/t6_t7_t12/evidence/<run>.tar.gz`, then run `python3
proto-devnet/scripts/t6t12_report.py <run>`.

The [detailed run record](evidence/t6-run-record.md) contains the per-run
verdicts, costs and delivery counts, the verdict rules, how to run the harness
by hand, and the open items.

# Threat T24: Submit duplicate transactions, ver. 1.1 (final)

Red Team, IO|Labs <br> Activities: November 2026; final report: 3 December
2026

## Abstract

T24 tests whether an adversary can waste honest nodes' resources by submitting
the same transaction repeatedly through the normal client submission paths. 
Several experiments with different set-up were conducted.

**Identical transactions** Three fresh proto-devnet runs against w43 Haskell 
nodes, a node receiving transactions over node-to-node TxSubmission fetched 
and validated a duplicated transaction once, whether its identifier was 
announced 20 times on one connection or offered on three connections together. 
Over local submission, the path wallets and HTTP submit services use, the 
node ran ledger validation on every resubmission before rejecting it.

This is a negative finding for the node-to-node path. The local-path waste is
bounded at one rejected validation of about 0.15 ms per duplicate, with no
amplification and nothing re-announced to other nodes. The runs do not cover
unprivileged node-to-node peers or remote submit services.

**BLS re-registration** Run against Musashi testnet with 6000 repeating 
registrations of BLS signatures (2026.11.29). The transactions spend different 
UTxOs, but otherwise they're identical. Node-to-node TxSubmission path used.

This particular attack is influenced by this issue:
[re-registration attack](https://github.com/IntersectMBO/cardano-ledger/issues/6242)

This variant of attack was successful, average tx rate dropped (24 instead of 
40-60 tps) and 4-times increase in non-voted blocks ratio (24% instead of 6%).
Behaviour is similar to other tx flood attacks (like T27).

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Medium**

Effort: **Low**

Mitigation: **rc-2026w44**; status: **partial**. A transaction-submission reply
that lists a transaction twice is rejected, and inbound transaction submission
polls most peers less often (experimental). Neither covers computation-heavy
duplicates: the BLS re-registration flood of 29 November 2026 came later and
still more than halved throughput.

Impact was assessed as medium because the BLS re-registration run more than
halved the transactions accepted per slot (57.7 to 25.0) and quadrupled the
share of endorser blocks that received no votes (5.7 % to 24.4 %) while it
lasted. Identical transactions alone would rate low: each duplicate cost at most
one bounded validation. 

Effort was assessed as low because the attack needs one
registered pool and about 0.2 ada per re-registration, 1,212 ada for the 6,000
sent.

## Experiment 1: identical transactions

### Attacks

The threat model places T24 under transaction-based denial of service:
duplicate transactions submitted by regular clients through normal submission
mechanisms, costing network bandwidth, with pull-based diffusion and validation
as the mitigations. It names no submission path, so the test attacked both
client paths into a Haskell node. Duplicates inside an endorser block are threat
T11 and are not part of this result.

All three vectors targeted one receiving node, node1. In `local-repeat`,
unmodified `cardano-cli` submitted one signed transaction 20 times back to back
to node1's local socket. In `n2n-single`, a zero-stake net-rs node announced one
transaction identifier 20 times on a single TxSubmission connection, at 20
transactions per second. A test flag (`NET_NODE_FLAG_ALLOW_DUPLICATE_TXS`,
leios-tools PR #123) made it re-admit and re-announce a transaction it already
held. In `n2n-concurrent`, three stock zero-stake net-rs nodes each offered the
same transaction once, on separate connections, and were released together.

The local proto-devnet ran three Haskell block producers on cardano-node
11.2.0.164 from the w43 prototype. The net-rs node ran as a non-forging
observer, so genesis and stake were unchanged, and the overflow load generator
was off. Each counted run reset the devnet, and a single fan-out transaction
gave each role a fresh key, so every transaction spent an independent input.
Node1 pulls node-to-node transactions only from its topology peers, so the
net-rs attackers were configured as its local roots.

The harness (`make -C proto-devnet t24`) recorded both sides: every
TxSubmission message the attackers sent, the CLI's submission records, and
node1's TxSubmission and mempool traces with a mempool poll. An offline
classifier (`proto-devnet/scripts/t24_report.py`) gave each vector a verdict.
Only repeats made while the transaction was in flight or in node1's mempool
counted; missing or ambiguous evidence gave INCONCLUSIVE.

### Normal behaviour

Each path had a positive control: a separate transaction offered once, which
node1 admitted and which settled in a block in every counted run. A stock net-rs
node holding 20 copies of one transaction announced it once (its wire log is
`raw/attacker-4020.log.gz`), so unmodified net-node cannot mount T24 and the
test flag was needed. Every attacker had exactly one connection to node1, as
seen from both ends.

### Behaviour under the attack

Each counted run has an evidence bundle:
[`20261123T223534Z`](evidence/20261123T223534Z.tar.gz),
[`20261123T224117Z`](evidence/20261123T224117Z.tar.gz) and
[`20261123T224449Z`](evidence/20261123T224449Z.tar.gz). The `report.md` inside
each one holds the control, verdict, cost, connection and downstream tables
behind the figures below. The `raw/` directory holds the logs they are computed
from: node1's TxSubmission and mempool traces (`node1.log.gz`), the attackers'
wire logs (`attacker-<port>.log.gz`), the CLI's submission records
(`cli-submits.jsonl`), and the poll of node1's mempool (`mempool-poll.jsonl`)
that places each repeat before or after the transaction left it.

#### Node-to-node, one connection

The attacker announced the transaction 21 times, each in its own
`MsgReplyTxIds`: 20 copies, and one echo after node1 gossiped the transaction
back. Node1 requested the body once and validated it once. The other 20
announcements, all made while the transaction was in node1's mempool, cost it
only 43 bytes each. At 20 transactions per second node1 answered each
announcement before the next arrived, so no single reply carried the same
identifier twice. The announcements are in `raw/attacker-4021.log.gz`, and the
single body request and validation in `raw/node1.log.gz`.

#### Node-to-node, three connections

In each run two of the three offers counted as repeats, and node1 made one body
request and one validation. The connection table in each bundle's `report.md`
shows which attacker it fetched from: C1 (port 4031) in two runs, C2 (port 4032)
in one. In run `20261123T224449Z` all three offers reached
node1 within 0.12 ms, before admission, and it fetched from one attacker only.
In the other two counted runs the offers spread over 3.7–16.5 ms, and node1 had
admitted the transaction before the second arrived. In an earlier, uncounted
run a second offer arrived while the first body was in flight; node1 did not
fetch it again, although its V2 policy (`txInflightMultiplicity` = 2) allowed a
second concurrent fetch.

#### Local submission

Node1 accepted the first submission. Each of the 19 resubmissions, all made
while the transaction was in its mempool, went through ledger validation and was
rejected with `MempoolRejectedByLedger`, reason `AllInputsAreSpent`. A
rejection took about 0.15 ms (a mean of 0.142–0.161 ms per run), 2.70–3.05 ms in
total per run. No resubmission was rejected by transaction identifier before
the ledger. Each duplicate carried the full 239-byte signed transaction. In
every bundle, `raw/cli-submits.jsonl` records each call with its exit status
and error text, and 19 of them name `AllInputsAreSpent`.

#### Downstream

In every vector, node2 and node3 each fetched the transaction from node1 once,
after its first admission. No duplicate caused a further fetch downstream. The
fetches are in `raw/node2.log.gz` and `raw/node3.log.gz`.

## Experiment 2: BLS re-registration

### Attacks

The main idea of the experiment is to make the node re-evaluate one and the
same transaction multiple times. BLS key re-registration is a promising path:
the transactions are cheap (the same BLS keys are provided, so nothing changes),
but heavy to validate if that code is not optimised.

The attack is inspired by this issue:
[re-registration attack](https://github.com/IntersectMBO/cardano-ledger/issues/6242)

A cluster of ten Piranha nodes (a part of the Musashi testnet) was configured to
deploy 600 re-registrations of one pool's BLS keys each, 6,000 transactions in
total. The transactions were identical, including the BLS keys, except for the
funding UTxO each spent. They were submitted to the nodes' peers over the
TxSubmission protocol.

Attack cost: the UTxOs were initialized with 3 ada, and after the attack they
had 2.798 ada, which gives 0.202 ada per transaction, or 1,212 ada in total for
6,000 transactions.

### Normal behaviour

Before the attack, over ranking blocks (RBs) 165352–165549, the network
accepted 57.7 transactions per slot with an RB every 20.9 slots; 82 of 176
endorser blocks (EBs) were certified, and 10 (5.68 %) were left without votes
(table below).

### Behaviour under the attack

The cluster was activated at 21:04 UTC on 29 November 2026, and the attack
proper was initiated at 21:08:29. All transactions had been submitted to the
corresponding peers by 21:08:50. The attack was over at 21:29:00, when all pool
re-registration transactions had been processed.

| range | range-description | accepted-txs | slot-count | average-txs-per-slot | average-slots-per-rb | eb-count | eb-certified | non-voted | non-voted-ratio |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 165352–165679 | all | 364927 | 7601 | 48.0104 | 23.174 | 288 | 135 | 25 | 8.68% |
| 165352–165549 | before attack | 239368 | 4145 | 57.7486 | 20.934 | 176 | 82 | 10 | 5.68% |
| 165550–165600 | during attack | 30843 | 1235 | 24.9741 | 24.216 | 45 | 19 | 11 | 24.44% |
| 165601–165679 | after attack | 94716 | 2221 | 42.6457 | 28.114 | 67 | 34 | 4 | 5.97% |

Legend: *range* = the RB numbers in the phase; *accepted-txs* = all
transactions included in the phase, background load included, with a certified
EB's transactions counted in the block that announced the EB; *slot-count* =
slots spanned; *average-txs-per-slot* = accepted-txs divided by slot-count;
*average-slots-per-rb* = slot-count divided by the RBs in the phase; *eb-count*
= EBs announced; *eb-certified* = EBs certified; *non-voted* = EBs with no
certificate whose next RB came at least 14 slots later; *non-voted-ratio* =
non-voted divided by eb-count.

A drop in the average transaction rate (25 per slot during the attack, against
58 before and 43 after) and a four-times increase in the non-voted ratio (24 %
against 6 %) are visible.

## Discussion

The node-to-node result shows the pull-based mitigation working as the threat
model expects. An identifier the receiver already holds, or is already
fetching, does not trigger another body request, so a repeat costs the receiver
the announcement bytes only. These repeats came from trusted local roots, a
more privileged position than an arbitrary client has; the unprivileged case was
not measured.

The local path has no identifier check before ledger validation. The receiver
validates every byte the attacker sends, a ratio of 1.0, which is no more than
admitting a valid transaction of the same size. Nothing is re-announced, so the
waste stays on the receiving node. The sequential `cardano-cli` loop reached
33–34 submissions per second; that rate is a property of the harness, and
parallel clients or HTTP submit services are not bound by it. Volume was not
tested separately, by reviewer decision; transaction load is the subject of
the [T27 flooding experiment](../t27/t27-report.md#experiment-2--transaction-flooding-on-the-musashi-testnet).

The runs used one host clock and one receiver. The measured node is the w43
binary, while the source available locally is w38. Haskell traces of downstream
re-announcements carry no transaction identifiers, so downstream cost was
measured as body requests only. The local path was exercised through node1's
socket, not through a remote submit service.

## Results

**Identical transactions** The recorded T24 result is **negative on the node-to-node path**: duplicate
announcements and concurrent offers cost the receiver no further fetch or
validation in any of the three counted runs. On the local submission path every
duplicate cost one ledger validation, about 0.15 ms, with no amplification and
no downstream effect. The three runs gave the same verdict for every vector.
Each evidence bundle re-classifies to the same verdicts from its raw logs:
from the repository root, extract it with
`tar -xzf threats/t24/evidence/<run>.tar.gz`, then run
`python3 proto-devnet/scripts/t24_report.py <run> --normalise`.

The [detailed run record](evidence/t24-run-record.md) contains the per-run
verdicts and costs, the harness design and validation runs, and the regression
gate.

**BLS re-registration** The attack was successful, delaying transaction processing and verification and 
reducing throughput of the network. Despite that, the network remained stable
and no other effects were discovered.

The planned updates to the protocol (to optimize BLS signatures processing -- move
it to mempool stage) are essential for the network stability. However, this test
can be modified to produce different BLS signatures for each transaction, and to
create tx-flood effect --- when a node will have very limited time to process
all transactions.
So updates and changes in protocol must be
checked and verified against this and similar attacks since the attack has big
adaptation potential.

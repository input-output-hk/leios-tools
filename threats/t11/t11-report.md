# Threat T11: Create invalid EB, ver. 1.1 (final)

Red Team, IO|Labs <br> Activities: August–November 2026; final report: 3
December 2026; updated: 8 December 2026

## Abstract

T11 tests whether a block producer can make honest nodes endorse an invalid
endorser block (EB), and how much work honest nodes do before they refuse one.
In 13 fresh proto-devnet runs against rc-2026w43 Haskell nodes, a net-rs pool
with 20 % of the stake announced 105 invalid EBs of five kinds on the ranking
blocks (RBs) it forged: a manifest naming one transaction twice, manifests
above the EB size limit, an empty manifest announced with a false size, and
corrupted CBOR. No attack EB was validated, voted or certified. Each was
rejected at one of three stages: at the announcement, where the header check
refuses an over-limit EB before any body is fetched; at decode; or, for the
duplicate manifest, by a check right after decode. The exception is a body cut
mid-message, which stalls the fetch until it times out. No node crashed, no
link between two honest nodes was torn down, and the three nodes finished every
run on the same tip.

An earlier variant, the Trojan Horse, had no structural fault: a well-formed,
correctly signed EB whose transaction spent funds with a witness that did not
authorize the spend. On 27 August 2026, on the Musashi testnet, the w34-era
committee certified such an EB without validating its transaction, and the
spend of 1,000 test ADA from an IOG pool's address settled in block #80,676. On
17 September 2026, on w36, the committee fetched and ledger-validated the same
kind of EB and refused to vote: 0 of 129 unauthorized spends settled and no
attack EB was certified.

This is a negative finding for rc-2026w43, and the Trojan Horse is closed as of
w35 (verified on w36); it was not re-run on rc-2026w43. The oversized-manifest
crash that stalled the chain on w34 does not reproduce. The cryptographic stage
(an EB that decodes but carries a bad VRF proof or body signature) was never
reached, and the cost of a sustained flood was not measured.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **High**

Effort: **Medium**

Mitigation: **prototype-2026w35**; status: **verified**. The committee validates
an EB's transactions before voting (consensus #2235); verified on w36 on 17
September 2026, when 0 of 129 unauthorized spends settled. The size, item and
decode checks that stop the other variants were verified by the rc-2026w43
campaign.

Impact was assessed as high because, unmitigated, the Trojan Horse put an
unauthorized spend on the Musashi ledger: the w34-era committee certified EBs
without validating their transactions, so any UTxO could have been spent the
same way. The fix shipped in w35 and was verified on w36, and on rc-2026w43 no
invalid EB was endorsed, no node crashed and the honest chain kept growing.
Effort was assessed as medium because the attack needs a stake pool that wins
RB slots and a node modified to announce and serve invalid EBs.

## Attacks

The threat model lists T11 as "Create invalid EB" ([threat model
v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)),
with lower throughput and resource waste as the effect, stake for block
production as the resource, and reduced rewards and validation before
forwarding as the mitigations. The question is at which stage an honest node
rejects an invalid EB and how much work it does first: an EB rejected at CBOR
decode costs far less than one that reaches cryptographic validation. Duplicate,
invalid or conflicting transactions submitted by clients are threats T24–T26.
Duplicates inside an EB need producer stake and make the EB itself invalid, so
the duplicate-manifest experiment first filed under [T24](../t24/t24-report.md)
is recorded here.

net-rs produced five variants. In `duplicate`, the manifest named one valid
transaction twice. In `huge`, it listed 100,000 phantom entries, about 3.8 MB,
above the 2.5 MB LeiosFetch message limit. In `oversized`, it listed 13,889
entries, about 514 KB: above the devnet's `maxEndorserBlockReferencesSize` of
100,000 bytes but under the message limit, and the size that crashed w34. In
`hollow`, an empty manifest (a 1-byte body) was announced with a false, larger
size of 50,000, 2,000,000 or 2,000,000,000 bytes. In `malformed`, the CBOR was
corrupted four ways (garbage, zero body, bad type and truncation), each
announced under the hash of the corrupted bytes and under the hash of the clean
bytes.

The local proto-devnet ran three Haskell block producers holding 80 % of the
stake, on `cardano-node` 11.2.0.164 (rc-2026w43 bundle, rev `65dd69d1`). net-rs
ran as the fourth pool with 20 % of the stake and forged, announcing each
invalid EB on an RB of its own, so its reach was bounded by its share of RB
slots; genesis and stake were unchanged. The Haskell nodes never produced an
invalid EB. In the duplicate runs, transaction gossip and RB transaction
inclusion were off, so the repeated transactions reached the Haskell nodes only
inside net-rs's EBs.

Each run reset the devnet and cycled a 10-minute baseline with net-rs honest,
the attack and a 5-minute recovery. Each sub-phase, one declared size or one
corruption, was armed alone and ran until 2–5 attack EBs appeared in net-rs's
log or 20 minutes passed. Every 30 seconds a sampler recorded each node's tip,
memory and CPU and the host load. The harness (`make -C proto-devnet
t11-eb-test`, `t11-campaign`) kept every node log and net-rs's log and
configuration. An offline classifier (`proto-devnet/scripts/t11_report.py`)
recorded each node's outcome for each attack EB and tied each connection
teardown to an EB. A run FAILED if a node crashed or logged a fatal error, an
attack EB was validated, voted or certified or tore down a link between two
honest nodes, an invalid body was accepted, memory grew past its limit, the
chain grew at under half its baseline rate, the tips
disagreed after recovery, or a repeated transaction reached the ledger. Fewer
than 3 attack EBs reaching a node, a fetched body with no recorded outcome, a
rejection with the wrong reason or missing evidence gave INCONCLUSIVE. The
duplicate runs predate the current harness build, which no longer runs that
variant, and the first, on 22 November, predates the harness altogether; the
classifier still reads their saved evidence.

The Trojan Horse, run in August and September 2026, tested the stage after
those five: an EB that is well-formed, within limits and correctly signed, but
whose transactions fail ledger validation. net-rs forged RBs with empty bodies
(`rb_body_max = 0`) and never offered the transactions over TxSubmission
(`provide_txs = false`), so their only route to an honest ledger was a
certified EB, whose transactions the victim had to fetch over LeiosFetch.
Settlement was judged on an honest node's own UTxO set, by querying it for each
transaction's output at the sink address
([settlement check](evidence/t11-run-record.md#august-2026-settlement-checks)).
The delivery path was first proven with valid transactions on the local proto-devnet on 25–26 August: a
self-transfer settled 190 of 200 transactions and a single-source drain 200 of
200 ([local devnet results](evidence/t11-run-record.md#august-2026-settlement-checks)).
The attack transaction on Musashi spent a UTxO of about 28.7M test ADA at an address of
IOG1, an IOG committee pool, sending 1,000 ADA to net-rs pool PIR0 and the
change back to the source. It was signed with PIR0's own payment key, so its
witness did not authorize the spend. The 17 September retest ran on a local w36
proto-devnet with net-rs behind a single relay, the Musashi topology with
readable Haskell logs, and injected invalid-witness spends the same way.

## Normal behaviour

Each run's baseline was its control: chain-growth rate, memory and CPU per
node, and connection teardowns were measured with net-rs honest, on the same
binaries and host load, before the attack. Attack-phase growth is judged
against it. After recovery, in every run, the three nodes agreed on the tip and
every node process was alive. Every run ran under a host load of 28–76 from
unrelated processes, which makes chain growth the noisiest measure in the set.

## Behaviour under the attack

The per-run reports, timelines and logs were kept in the campaign directory
outside the repository. The [detailed run record](evidence/t11-run-record.md)
holds the per-run table of verdicts, outcomes, rejection reasons, teardowns and
growth behind the figures below, and
[`evidence/duplicate-run1-excerpts.txt`](evidence/duplicate-run1-excerpts.txt)
holds excerpts of the first duplicate run's logs.

### Duplicate manifest (rejected after decode)

Across three runs net-rs produced 36 EBs that repeated a transaction. Every node
that was offered the body rejected it with `MsgLeiosBlock duplicate tx hashes:
[...]` and dropped its connection to net-rs once, 107 of the 108 node × EB
pairs. Each exception named exactly the repeated identifiers net-rs had logged
for that EB. The 108th pair was node3 in one run: its link to net-rs was
reconnecting when the EB was announced, and node1 and node2, which had rejected
the EB, did not offer it the body. No repeated transaction reached the ledger:
0 of 600 pairs in each run, of which 595–599 had both copies in one EB. The
check runs in `processLeiosBlock` right after decode (`LeiosDemoLogic.hs:870`,
ouroboros-consensus commit `fe727a3e3`).

### Over-limit manifests (rejected at the announcement)

Every huge and oversized EB, and every hollow EB declared at 2,000,000 bytes or
more, exceeds the devnet's 100,000-byte limit. The Praos header validator
refused the announcing RB with `LeiosEbTooBig` when its header arrived over
ChainSync, before any Leios body was fetched. net-rs reconnected, re-announced
and was refused again, so each node dropped its connection to net-rs about
3–5 times per EB. The Haskell majority's chain kept advancing.

### Empty and corrupted bodies (rejected at decode)

A hollow EB declared at 50,000 bytes passed the header check. Its body was
fetched and the decoder refused it with `LeiosEb: item count 0 not in [1, N]`,
because an EB with an empty manifest is invalid on rc-2026w43: the empty body,
not a size comparison, caught the lie. The six structural malformed
sub-phases, garbage, zero body and bad type under both hashes, were rejected at
decode by all three nodes, 36 of 36 node × EB pairs, with `DeserialiseFailure
"expected map len"`, 1–8 ms after the body request. Rejection was the same
under both hashes, so no content-address check precedes the decoder: a body
that matches the announced hash and one that does not both reach the decoder.

### Truncated body (fetch stalls)

net-rs served half of each truncated body, which breaks the outer
`MsgLeiosBlock` framing, so no decodable message arrived. The nodes re-requested
until the fetch timed out (`ExceededTimeLimit`, one EB) or the window ended
(four EBs, 12 node × EB pairs with no outcome), which made the malformed run
INCONCLUSIVE. The chain grew at 1.62 times its baseline rate in that run, the
tips agreed and no node crashed.

### Chain growth and recovery

Nine runs passed, three were INCONCLUSIVE and one failed. The INCONCLUSIVE
verdicts are the pre-harness duplicate run, which logged no growth samples; a
huge run in which only 2 attack EBs reached the nodes; and the malformed run's
truncation stall. Attack-phase growth was 0.72–1.98 times the baseline rate in
the other eleven runs with growth samples. The failure is an oversized run that
grew at 0.49 times its baseline rate, just under the 0.5 floor, while all 5 of
its EBs were still rejected at the announcement. Its dip, node1's tip moving
from 48 to 50 in about 5 minutes, fell on the run's host-load peak of 60–76;
its baseline and its fast recovery ran at a load of about 45, and the other two
oversized runs grew at 1.30 and 0.96 times baseline. In every run the tips
agreed after recovery, every node was alive, no link between two honest nodes
was torn down, and no `ExceptionInLinkedThread`, `DiffusionErrored` or fatal
`Leios.hs` line appeared in any node log.

### Trojan Horse (settled on w34; refused on w36)

On 27 August 2026 the Musashi committee certified net-rs's EB without
validating its transaction, and the unauthorized spend settled in block
#80,676. The amount was kept to 1,000 test ADA so that nothing had to be
returned; the targeted UTxO could have been taken in full. Musashi was respun
around 19 October, so the block is no longer queryable. The
[27 August run record](evidence/t11-run-record.md#27-august-2026-musashi-result)
documents the outcome. The Red Team retains the original report and signed
transaction internally.

A first attempt to re-verify on Musashi was inconclusive: the relay reset
net-rs's connection every 30–45 seconds, because net-rs re-offered EB bodies it
held only as incomplete stubs, so the transactions never reached the committee.
The fix, consensus #2235, validates an EB's transactions before a vote is cast
and first shipped in prototype-2026w35 on 30 August 2026. With the relay
problem fixed, the 17 September retest on w36 delivered the EBs through the
relay. The committee fetched them, ran ledger validation and declined to vote,
logging `LeiosNotVoted, reason="ebTxsInvalid: … DijkstraUtxowFailure
(MissingVKeyWitnessesUTXOW …)"`; benign non-votes carry a different reason,
`chainTipDoesNotAnnounce`. None of the 129 unauthorized spends reached the
attacker's sink address, and no attack EB was certified
([17 September run record](evidence/t11-run-record.md#61-invalid-witness-retest-on-17-september-2026)).

## Discussion

On rc-2026w43 an invalid EB is rejected at the cheapest stage measured. A size
violation is refused in the header, before a body byte moves; a corrupted or
empty body is refused by the decoder within milliseconds; a duplicate manifest
is refused right after decode, with the repeated identifiers named. Apart from
the truncated bodies, an attack EB cost an honest node one body fetch or none,
plus the dropped connection. The
threat model's validation-before-forwarding mitigation is visible in the one
unoffered pair: nodes that had rejected an EB did not offer its body to their
peers. Reduced rewards, the other mitigation, was not measured.

The earlier EB-attack runs on w34 ([oversized-EB
report](../shared-evidence/eb-attacks/oversized-eb/report.md), September 2026;
devnets that had run for some time, one run each, read by hand) found the
oversized EB stored and then crashing the serving path with `index out of bounds
(13888,13888)`, which stalled the chain; the huge EB rejected at the LeiosFetch
byte gate after serving had begun; and a hollow EB's false size disconnected
only after fetching. None of those paths is reached on rc-2026w43. Two
ouroboros-consensus changes explain the move: the EB size and item limits are
checked in the Praos header validator (`LeiosEbTooBig`, `LeiosEbTxsTooBig`), and
the fetch buffers are sized from the 2.5 MB message limit instead of a fixed
13,888-entry vector (commit `20388a17c`, 9 September 2026).

An announcement-stage rejection drops and re-forms the attacker's connection
about 3–5 times per EB, because net-rs re-announces. At 20 % stake this churn
cost no honest liveness, but it scales with the attacker's stake and EB rate,
which were not varied. The cryptographic stage, where an EB that decodes is checked
for its VRF proof and body signature, was never reached, because every net-rs
EB was stopped earlier; that is the case that would maximise wasted validation
work. A size lie with a non-empty body under the header limit was not tested,
because the hollow body is empty and fails decode first. The cost of the
truncation stall under a sustained flood is unmeasured, and the malformed
variant has one run, below the three-run bar. All runs used three nodes and
net-rs on one host, over loopback, under unrelated host load; chain growth
needs a quiet-host re-run before any liveness claim about the reconnect churn.

The Trojan Horse is the one T11 attack that reached the ledger, and it needed
no malformed bytes: on the w34-era prototype the committee's vote checked that
an EB's transactions were available, not that they were valid. Since w35 the
committee ledger-validates an EB's transactions before voting, the stage after
decode that none of the November variants reached. That closure rests on one
recorded local run with a relay; it has not been confirmed on Musashi or re-run
on rc-2026w43.

## Results

The recorded T11 result is **negative on rc-2026w43**: across 13 runs and five
variants, no invalid EB was validated, voted or certified. Each was rejected at
the announcement, at decode or right after decode, except a truncated body,
which stalls the fetch until it times out. No node crashed, no honest link was
torn down, and the tips agreed after every run. The one FAIL is a chain-growth
dip that coincided with a host-load peak and did not reproduce, and the
INCONCLUSIVE verdicts come from sampling and the truncation stall, not from
harm. The w34 oversized-manifest crash does not reproduce. The Trojan Horse
settled an unauthorized 1,000-ADA spend on Musashi on 27 August 2026; on w36,
on 17 September 2026, the committee refused to vote for such EBs and 0 of 129
spends settled. It was not re-run on rc-2026w43. Given a run's saved
logs, `python3 proto-devnet/scripts/t11_report.py report` re-derives its
verdict; `--help` lists the inputs.

The [detailed run record](evidence/t11-run-record.md) contains the per-run
verdicts and outcomes, the verdict rules, how to run the harness by hand, the
w34 comparison table and the open items.

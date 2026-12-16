# Threat T23: Withhold then release large number of EBs, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: September 2026; final report: 10 December
2026

## Abstract

T23 tests whether a block producer can withhold its endorser blocks (EBs) and
release them together, so that the burst competes with fresh traffic for
bandwidth and processing. On 4 September 2026 a net-rs pool holding 20 % of the
stake withheld its own genuinely produced EBs on a local proto-devnet with three
w34 Haskell nodes, then released them in one tick. With 20 EBs up to about 29
minutes old, and again with 100 EBs up to 3.6 hours old behind a 150 ms link
delay, the honest nodes fetched the stale EBs at their own pace. Fresh
certification, chain growth, memory and CPU did not change, and none of the 100
released EBs was certified.

This is a negative finding at the tested scale, and the scale was small. The
links had no bandwidth cap, so nothing was congested and the freshest-first
delivery that the threat model names as the mitigation was never exercised. The
release was one burst of 100 EBs, well short of the threat model's example of
about 720 EBs at one third of the stake. The build was w34, older than those
tested for the other reports. Protection under sustained congestion is
unverified.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Medium**

Mitigation: **none**; status: **open**. The runs neither found nor exercised
freshest-first delivery: the links were uncongested, so the order in which
stale and fresh EBs were delivered could not matter.

Impact was assessed as low because no harm was measured: fresh certification,
chain growth, memory and CPU were unchanged through both releases, and no
released EB was certified. The rating applies to uncongested links. A burst that
saturates a link could delay fresh EBs or ranking blocks, which the threat model
warns could reach Praos timing; that case was not tested.

Effort was assessed as medium because the burst grows with the attacker's stake
and the time it withholds. Accumulating 100 EBs took a 20 % pool about 3.7
hours. The threat model's example of over 9 GB assumes a third of the stake
withholding for 12 hours.

## Attacks

The threat model describes T23 as withholding "large numbers of EBs and their
transaction closures over extended periods, then release them simultaneously to
create concentrated bursts of network traffic", with bandwidth saturation,
processing delays and potential Praos timing disruption as the effect, stake as
the resource, and freshest-first delivery and traffic prioritization as the
mitigation ([threat model
v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)).
Its example is an adversary with a third of the stake accumulating about 720
EBs over 12 hours, over 9 GB at maximum EB size. Leios requires nodes to acquire
any correctly announced EB even when it arrives too late to vote on, so a stale
EB must still be fetched. The defence is ordering: Praos before Leios, and fresh
Leios traffic before stale.

The local proto-devnet ran three Haskell committee nodes on the w34 prototype
(`prototype-2026w34`, `ouroboros-consensus` 3.0.1.0) and net-rs as a 20 % pool.
The `eb-burst` behaviour made net-rs keep every EB it produced on a genuine
election win, with valid transactions and the transaction closure saved at
production. It sent nothing for these EBs until `count` had accumulated, then
released all their announcements, offers and closures in one tick, and logged
each EB's announcing point so certification could be checked afterwards.

Two runs on 4 September 2026 used this behaviour:

- **20 EBs**, accumulated over about 29 minutes and released at once.
- **100 EBs**, accumulated over about 3.7 hours (slots 174,318 to 187,456) and
  released at once, with a 150 ms delay on every inter-node link.

A sweep on 3 September used fabricated EBs instead: up to 500 per release, from
an unauthorized issuer, carrying invalid filler transactions. Honest nodes can
discard such EBs early, so the sweep does not test the threat. It is recorded in
the run record only. It did show that net-rs's own egress limit dropped
announcements beyond roughly 200–500 per tick, and that the attacker paid for
the fabricated closures in its own memory.

Measurements came from the honest nodes' logs and resource samples at about
one-minute resolution. The checks were certification events
(`LeiosCertified`), fetch and storage events for the released EBs, transactions
that voters could not fetch (`MissingTX`), resident memory, CPU and chain
height.

## Normal behaviour

Before the 20-EB release the committee certified fresh EBs at about four per
node per minute, with `MissingTX` at zero and the chain advancing.

## Behaviour under the attack

**20 EBs.** All 20 announcements left net-rs in one tick with no egress drops.
At release the honest nodes saw about 24 announcements, 28 offers and 24
transaction offers, and logged 15 EB acquisitions with their transactions in the
release window: the stale EBs were fetched and stored, not refused. Fresh
certification continued at its normal rate through the release, `MissingTX`
stayed at zero, CPU showed no spike, and the chain advanced from block 5,055 to
5,080. One node's memory rose by 48 MB over six minutes, in line with its
honest-load trend; the other two were flat.

**100 EBs.** All 100 announcements left net-rs in one tick with no egress drops.
Their age at release:

| Age at release | EBs |
|---|---:|
| under 5 minutes | 2 |
| 5–30 minutes | 9 |
| 30–60 minutes | 16 |
| 1–2 hours | 29 |
| over 2 hours | 44 |

Legend: *age at release* = wall-clock time between the slot an EB was produced
in and the release slot. The oldest EB was 219 minutes old.

The announcements and offers reached the committee at about 16–20 per minute,
spread over several minutes: the honest nodes pull EBs over LeiosFetch at their
own rate, and the 150 ms delay slowed it further. All 100 EB identifiers appear
in the inspected honest node's log. None appears in its certification log; the
20 certificates in the release window were all for fresh EBs. Certification
continued at its normal rate (`LeiosCertified` went from 1,046 to 1,068 to
1,079 across the window), `MissingTX` stayed at zero, CPU
showed no spike, the inspected node's memory went from 637 MB to 621 MB, and the
chain advanced from block 6,055 to 6,066.

## Discussion

The stale EBs were not certified. The honest nodes logged no reason. The run
record attributes it to the voting window, which had closed long before release
for these EBs. A certificate can also only ride in the ranking block that
directly follows an EB's announcing block. Either way, releasing an EB late did
not get it certified, so the attacker gave up certification of every EB it
withheld.

The runs do not show that freshest-first delivery is absent. Fetching stale EBs
is what Leios requires, and with uncongested links there was no contention for
an ordering to resolve. The test measured paced acquisition, not saturation: a
150 ms delay adds latency but does not limit bandwidth.

The scale also limits the result. The release was one burst of 100 EBs, not a
repeated or sustained one. Resource and certification counts were sampled about
once a minute, so a contention spike shorter than that could be missed. Ranking
block propagation latency, the quantity that matters for Praos timing, was not
measured. The run record gives neither the size of the released EBs nor the
bytes fetched. The tested build was the w34 prototype.

A useful retest would cap link bandwidth so that the burst can congest it,
release repeatedly, and measure fresh EB delivery and ranking block propagation
latency at fine resolution, checking explicitly whether fresh traffic is served
first.

## Results

The recorded T23 result is **negative at the tested scale on w34**: a 20 % pool
withheld 20, then 100 of its own EBs, up to 3.6 hours stale, and released each
batch in one tick. The honest nodes fetched them at their own pace, and fresh
certification, chain growth, memory and CPU were unchanged. None of the 100
released EBs was certified. The links were never congested, so freshest-first
delivery, the mitigation the threat model names, was not exercised. The node
logs from these runs were not archived, so the figures rest on the run record
written at the time.

The [detailed run record](evidence/t23-run-record.md) contains the fabricated-EB
sweep and its analysis, the two real-EB runs, and the open questions recorded
at the time.

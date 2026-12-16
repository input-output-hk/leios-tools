# Threat T26: Submit conflicting transactions, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: November 2026; final report: 3 December
2026

## Abstract

T26 tests whether an adversary can waste the network's resources, or break
conflict resolution, by submitting many transactions that spend the same
inputs. On the Musashi testnet on 29 November 2026, ten Piranha nodes each
submitted a magazine of 1,000 transactions within 20 seconds, while the
testnet's background load generator was running. The ten magazines spent the
same 1,000 inputs, so 10,000 transactions competed for 1,000 places. Every input
was spent exactly once, and all 1,000 winners settled within four minutes of
the first submission. Over the eight ranking blocks (RBs) of the attack, no
degradation was measurable: 4 of 8 endorser blocks (EBs) were certified,
against 11 of 34 before, and accepted transactions per slot rose from 25.0 to
76.6.

This is a negative finding. The attack is cheap, because only the winning
transaction of each set pays a fee, but at this volume it was too short to load
the network. The cost to nodes of rejecting the 9,000 losers was not measured,
and a larger or sustained conflicting flood was not tested.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Low**

Mitigation: **none**; status: **not needed**. Linear Leios settles exactly one
transaction per input; no degradation was measured.

Impact was assessed as low because exactly one transaction per input settled
and certification and transaction inclusion showed no measurable degradation.
Effort was assessed as low because the attack needs only ordinary signed
transactions and no stake, and pays the fees of one transaction per conflicting
set.

## Attacks

The threat model lists T26, "Submit conflicting transactions", under
transaction-based denial of service ([threat model
v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)):
conflicting transactions "force nodes to process multiple alternatives when only
one can succeed". It gives processing waste as the effect, transaction fees per
conflict as the resource, and the Linear Leios design as the mitigation, which
"prevents conflicting transactions from reaching permanent storage". Repeated
copies of one transaction are [T24](../t24/t24-report.md), and a flood of
independent valid transactions is the [T27 flooding
experiment](../t27/t27-report.md#experiment-2--transaction-flooding-on-the-musashi-testnet).
A conflicting flood should be cheaper than an independent one, because only one
transaction per input pays a fee, and weaker, because the alternatives cancel
in the mempool.

A builder script created ten magazines from one funding wallet. Each held 1,000
valid, signed transactions that spent 1,000 distinct inputs and paid back to
the attacker's own address, so no magazine conflicted with itself.
Corresponding transactions in different magazines spent the same input under
different transaction identifiers. Each magazine was loaded onto one of ten
Piranha (net-rs) nodes on Musashi, pir1–pir10, which offered all of them to
their peers over node-to-node TxSubmission at once. Submission ran from
04:15:04 to 04:15:24 UTC on 29 November 2026, during a centrifuge phase, when
the testnet's background transaction generator was running. The scripts were
first debugged on the local proto-devnet against w43 nodes; those runs are not
counted.

Two outcomes were measured. The winner of each conflicting set was found by
matching each magazine's transaction identifiers against the outputs at the
attacker's address once the chain had settled
(`threats/tx-injection/tools/verify-conflict-winners.sh`): an input with no
settled spender would count as undecided, and one with more than one settled
spender as a multi-win anomaly. Network health was computed from the testnet
explorer's export of RBs 162576–162642 (04:00–04:25 UTC), split into phases
before, during and after the attack, with the script and field conventions of
the T27 flooding experiment.

## Normal behaviour

The 41 RBs before the attack, 162576–162616 over 14.9 minutes, are the
reference. The centrifuge was running: most RBs carried full 88.5 kB bodies of
68 transactions. The network accepted 25.0 transactions per slot with an RB
every 21.8 slots; 11 of 34 EBs were certified, with a mean recorded vote of
81.3 %, and 4 of 34 (11.8 %) were left uncertified with at least 14 slots to the
next RB. These are reference figures within one live testnet session, not a
matched control run.

## Behaviour under the attack

The block export is [`evidence/attack.csv`](evidence/attack.csv), the phase
statistics come from
[`evidence/compute_attack_stats_nov.py`](evidence/compute_attack_stats_nov.py),
and the winner count is in [`evidence/results.md`](evidence/results.md).

### Conflict resolution

Every one of the 1,000 inputs was spent by exactly one transaction: 990 from
pir1's magazine, 9 from pir4's and 1 from pir7's. No input was left unspent and
none had two settled spenders. All winners had settled before 04:19 UTC, under
four minutes after the first submission. Why pir1's copies won almost every
race was not examined.

### Network health

| Phase | RBs | Minutes | Accepted txs | Txs per slot | Slots per RB | EBs certified | Mean certified vote | Uncertified, gap ≥ 14 slots |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Before | 162576–162616 | 14.9 | 22,335 | 25.0 | 21.8 | 11 of 34 | 81.3 % | 4 of 34 (11.8 %) |
| During | 162617–162624 | 2.7 | 12,480 | 76.6 | 20.4 | 4 of 8 | 64.3 % | 0 of 8 (0 %) |
| After | 162625–162641 | 6.9 | 15,994 | 38.4 | 24.5 | 6 of 14 | 84.3 % | 3 of 14 (21.4 %) |

Legend: *RB* = ranking block; *EB* = endorser block; *RBs* = the block numbers
in the phase; *Minutes* = wall-clock span of the phase; *Accepted txs* = all
transactions included in the phase, background load included, with a certified
EB's transactions counted in the block that announced the EB; *Txs per slot* =
accepted transactions divided by slots spanned; *Slots per RB* = slots spanned
divided by RBs; *EBs certified* = certified EBs of the EBs announced; *Mean
certified vote* = mean of the recorded voting percentages of certified EBs only;
*Uncertified, gap ≥ 14 slots* = EBs with no certificate whose next RB came at
least 14 slots later, of all EBs announced. Block 162642 is excluded because the
slot after it is unknown.

The rise in throughput during the attack came from four certificates, in blocks
162619–162623, that carried 1,530–4,595 transactions each, background load
included. The lower mean certified vote, 64.3 %, is the mean of three recorded
values (86 %, 90 % and 17 %); the fourth certified EB has none. The share of
uncertified EBs after the attack, 3 of 14, against 4 of 34 before, differs by
about one block at these sample sizes. Neither movement is distinguishable from
the testnet's normal variation in a window of 8 and 14 EBs.

## Discussion

The ledger outcome matches the threat model's mitigation: conflicting
transactions did not reach permanent storage, and every input ended with one
spender. The threat model names transaction fees per conflict as the attacker's
resource. Here the losers paid nothing, so 10,000 submissions cost the fees of
1,000, about a tenth of an equal-volume flood of independent transactions such
as T27's.

The attack was too small to load the network. Of the 10,000 transactions only
1,000 could settle, and at the 68 transactions per full RB body seen in this
window those fit in about 15 bodies, so they clear even without certification.
The 9,000 losers each cost a receiving node a rejection, which was not measured:
neither node CPU nor mempool contents were recorded. The Red Team estimates that
a flood about ten times larger would be needed to load the network; that, and
the volume at which a conflicting flood matches an independent flood's impact
per ada, were not tested.

The winners show which copy reached the block producers first, not how far each
copy spread before it lost. A geographically spread flood could leave different
producers holding different variants, the mempool fragmentation of T27; this
run did not measure mempools, and 99 % of the winners came from one source. The
Linear Leios simulator's conflicting-transaction run, reported under
[T27](../t27/t27-report.md#conflicting-transactions), resumed endorsements
after a partition with 10 % conflicting transactions, but its counters do not
establish which conflicting transactions finalized.

The result rests on one run in one live testnet session. The node build that
Musashi ran is not recorded in the evidence, background load varies across the
centrifuge cycle, and the phase boundaries are set by block number around the
submission window.

## Results

The recorded T26 result is **negative**: 10,000 transactions in ten conflicting
magazines on the Musashi testnet settled exactly one transaction per input, 990
from pir1, 9 from pir4 and 1 from pir7, with none undecided and no multi-win
anomaly, within four minutes. Certification and transaction inclusion showed no
measurable degradation. The attacker paid the fees of the 1,000 winners only.
From the repository root,
`python3 threats/t26/evidence/compute_attack_stats_nov.py
threats/t26/evidence/attack.csv 162617 162624 0` reproduces the phase table.

A larger, sustained and geographically spread conflicting flood, the per-node
cost of rejecting the losers, and a side-by-side comparison with the T27 flood
on the release build were not tested.

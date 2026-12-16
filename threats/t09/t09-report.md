# Threat T9: Decline to create EB, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: analysis only, November–December 2026; final
report: 30 November 2026

## Abstract

Leios node must create EB if prepared transactions do not fit into
Praos block. However, there are no formal penalties if a node
fails to do that. T9 attack is an attack of a node, which deliberately 
avoids EB creation.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Medium**

Effort: **Medium**

Mitigation: **none**; status: **open**. Analysis only; the report proposes
incentives or penalties for skipped EBs.

Impact was assessed as medium because the network can potentially lose a 
large portion of its throughput with combined T9+T19 attack.

Effort was assessed as medium because 
one needs some substantial stake for the attack, though the technical side 
of the attack does not require a lot of work or computing power.

## Threat analysis: direct impact

If a node skips its forging slot altogether, it decreases overall network
throughput by the share of its stake. If the node adds at least RB transactions
(without proudcing EB), this decrease can be smaller.

So, from the first glance this protocol disruption is "safe" (that is, 
proportional to the stake of the node, not bigger than disruption of a switched
off node). However, if the threat is associated with T19 (ignore certified EB), 
then the attack impact can be much bigger than stake share.

## T9 + T19 attack: thought experiment

Imagine a node, which does not include EB certificates into RB, and does
not produce EBs by itself. Otherwise it fully participates in Praos and 
Leios protocol.

Assume successive ranking-block (RB) producers are selected independently,
with adversarial stake share `a`. The adversarial producer omits its own
endorser block (EB) with probability `a` per production opportunity. It also
discards its predecessor's EB by omitting the certificate, but that adds a
loss only when the predecessor is honest, with probability `a(1-a)`.
The combined loss is `a + a(1-a)` of EB opportunities in this model,
or 36% at 20% stake. That is 1.8 times the stake share.

Note, that the attack is profitable (any RB production is awarded equally, 
independent on the number of transactions in RB and EB). The adversarial 
node may just generate empty blocks; and this node is cheaper to operate 
than the normal one, at least from hardware requirements point of view.

## Proto-devnet experiment

Proposed environment: proto-devnet with 3 Cardano nodes (80% of stake) 
and 1 Piranha node (20% of stake). Use the same offered load in each
setup, with a magazine of 10,000 independent transactions and the same
submission and measurement procedure.

1. Honest control. Piranha produces transaction-carrying blocks and includes
   eligible certificates.
2. Piranha includes eligible certificates but adds no transactions to its
   own EBs or RBs.
3. Piranha skips previous certificates and produces empty blocks.

Measure settled transaction throughput and EB certification in each setup.
The honest control accounts for missed certifications under the parent-only
rule. If throughput is dominated by EBs and baseline certification and
payload sizes are comparable across producers, the model predicts roughly
80% and 64% of the honest control's EB throughput in setups 2 and 3,
respectively. Report total measured throughput relative to the honest control,
since RB transactions also contribute.

The experiment is not conducted yet. The experiment is necessary to 
estimate real throughput rate.

## Results

The combined T9 + T19 model predicts a 36% loss of EB opportunities at
20% adversarial stake. The throughput impact remains to be measured
against the honest control.

Mitigation: include incentives/penalties for certified EB skiping and/or
EB production skipping.

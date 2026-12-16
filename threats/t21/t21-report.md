# Threat T21: Selectively withhold data from voting committee, ver. 1.2 (final)

Red Team, IO|Labs <br> Activities: July–November 2026; final report: 2 December 2026

## Abstract

The threat implies that adversaries deliberately prevent or delay diffusion 
of EB transaction data to disrupt the certification process and degrade network 
throughput.

The threat does not directly imply a particular attack, instead multiple attacks 
("attack vectors") can be used to implement this threat. Red team researched 
T20 withholding, T27 network partitioning and transaction flooding.
T20 withholding alone had limited impact. T27 network partitioning showed a 
temporary certification stall in simulation, and T27 transaction flooding observed 
certification degradation on Musashi.

There are other attack vectors leading to certification diruption and throughput 
degradation (for example, T9, T24), but they are not using data withholding 
ideas and do not formally correspond to the threat description.

This research uses traditional Red team instruments and methodics:
empirical check whether the attacks lead to network disruptions that can be 
observed by an end user.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Medium**

Effort: **High**

Mitigation: **prototype-2026w35**; status: **retest needed**. The mitigations of
its attack vectors T20 and T27, plus egress scheduling from rc-2026w44; none was
re-tested against T21.

Impact was assessed as medium because impact for the most advanced attack vector (T27)
was assessed as medium.

Effort was assessed as high because effort for the most advanced attack vector (T27)
was assessed as high.

## Research limitations

This research uses Red Team instruments and methods: network performance
high-level characteristics measurement (votes percent, throughput) under
various attacks. Low-level characteristics (like vote and EB delays) were
not specifically researched.

## Attack vector research

The following attacks can potentially disrupt data availability and 
certification vote.

Vector | Mechanism (with respect to T21) | Result
--- | --- | ---
T20 | Adversarial Eb/Tx relaying | Negative 
T27 | Network partitioning | Temporary certification stall in simulation
T27 | Transaction flood | Certification degradation on Musashi

### T20 withholding

T20 attack vector: a node selectively stops information relaying
to other nodes (e.g. EBs and transactions).

Maximal eclipsing effect is achieved when a node refuses to receive 
EBs and transactions (therefore it will not vote and will not distribute 
the EBs/txs to others). The [T20 report](../t20/t20-report.md) found that withholding alone
degraded performance by less than the attacking nodes' stake share.

Implementation of this threat in testnet or mainnet environment would
be even harder as compared with the controlled environment, since 
full-scale Cardano network has many additional protection mechanisms 
(peer rotation, peer discovery protocol, etc).

Nevertheless, combined attack of T20 with tx flood may be successful,
as shown in the [T20 report](../t20/t20-report.md) report.

### T27 network partitioning

The [T27 simulations](../t27/t27-report.md) showed that isolating a region temporarily
stalled endorser-block certification.

### T27 transaction flooding

Mempool fragmentation via flood. This leads to creating conflicting 
mempools, thus a node, performing validation, may not possess all
necessary information to vote for a block.

The effect of vote and ceritification performance degradation is demonstrated 
on Musashi testnet (non-voted EB increase from 4-7% to 22-26%, 1-5% average vote 
fall). This effect does not make network unstable by itself, but can be important 
in case of combined attack. The most neutral example of a combined attack: 
when 10-20% of Leios committee members are switched off or misconfigured nodes.

## Results

1. Exact formulation of T21 requires extensive control over topology and nodes' 
   connections. There are no instruments, known to Red Team, which allow this 
   control in real network, although their possibility cannot be excluded.

2. However, some vulnerabilities (T27, and T9 and T24 to some extent)
   can be used as "attack vectors" for data withholding and Leios disruptions
   and effectively imitate that instrument.

### Mitigations

1. Fix existing and new attack vectors as soon as they appear.

2. Apply mitigations, proposed by other teams (better control over EB
   distribution, egress scheduling, L_diff parameter sizing).

3. Anti-ddos instruments and protocols (connection limitations) --- general
   mitigation against flood attacks.

4. Stake distribution (more nodes with less stake per node) --- general 
   mitigation against DDoS and eclipse attacks.

5. Effective node rotation and bigger network connectivity parameters --- 
   general mitigation against eclipse and adversarial network control.

6. Passive nodes are malicious nodes. If nodes do not fully follow the 
   protocol, they make it less safe. Motivate all nodes with stake to 
   participate in block production and Leios voting --- mitigations against 
   smaller-scale attacks, using passive nodes as leverage.

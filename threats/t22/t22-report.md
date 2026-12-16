# Threat T22: Selectively withhold data from most honest nodes, ver. 1.3 (final)

Red Team, IO|Labs <br> Activities: July–November 2026; final report: 5 December 2026

## Abstract

The threat implies that adversaries deliberately prevent or delay diffusion 
of EB transaction data to disrupt Praos protocol.

The research uses higher-level instruments and metrics, available to Red Team
(voting statistics, block production, tx thoughput), and does not duplicate
research on lower-level parameters, conducted with simulator work. So, only
observable disruption to Praos protocol is discussed.

The threat does not directly imply a particular attack, instead multiple attacks 
("attack vectors") can be used to implement this threat. Red team researched 
T9+T19 combined attack (refusal to certify and generate EBs), T24 (heavy 
duplicate transactions flood), T20 (txs/EB withholding), T27 (network partitioning 
and transaction flooding), other flood attacks. No attacks with demonstrated 
Praos disruption effect for w44/rc44 release are known to Red team.

The risk cannot be totally excluded, since the disruption can really be observed 
in controlled environment, and there is no guarantee that no other attack vectors 
exist (as well as there is no guarantee from use of current attack vectors in 
different, more dangerous way).

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **High**

Effort: **High**

Mitigation: **rc-2026w44**; status: **retest needed**. Egress scheduling across
peers, experimental in rc-2026w44 and planned for production (ouroboros-network #5441).
No attack demonstrated Praos disruption on rc44, which included the scheduler.

Impact was assessed as high because unmitigated risk may achieve Praos security
violation.

Effort was assessed as high because it requires substantial stake and extensive
computing power.

## Research limitations

This research uses Red Team instruments and methods: network performance
high-level characteristics measurement (votes percent, throughput) under
various attacks. Low-level characteristics (like vote and EB diffusion
delays) were not specifically researched.

## Praos attack description

The main point of Praos attacks is to reduce stake, needed to produce a
competing fork. If by some of the attacks discussed below nodes with
fraction S of stake are blocked, then the attacker's A fraction of stake 
become $A / (1 - S)$. For example, let us suppose $S = 0.3$ (that is, 30%) 
and $A = 0.4$ (40% of stake). If the attack succeds, attacking 40% become
$0.57$, which allows to take over the network.

However, the particular mechanism of Praos nodes knock-out can be different.
Let us discuss them in more detail.

### DDoS attack vectors

The easiest way to knock out the honest nodes is to use Leios vulnerabilities
as a way to attack Praos, using node overloading and bugs.

### EB or tx diffusion disruption attack description

More advanced and protocol-specific way to achieve Praos disruption is by
use of Praos dependency, introduced by Leios protocol.

**Vulnerability:** A Praos block cannot be valid in Leios network unless the 
node knows all its prerequisites (including all certified EBs from previous
blocks). 

Imagine a blockchain fragment:

```P0 + EB0 -> P1 + EB0 certificate```

If EB0, referenced from Praos block P0, is not known to the node (or at least
one transaction from EB0 is not known to the node), P1 will not be considered 
valid. This allows to attack validity of P1 (Praos block) by attacking 
propagation of EB0 (Leios attachment).

**Attack:** create a situation, where nodes with 75% of stake ("knowing" nodes) 
will receive and certify EB0, and the remaining 25% nodes ("uninformed" nodes)
will not receive EB0 in 13 slots (3 * Lhdr + Lvote + Ldiff) + time for new
Praos block forging; if an "uninformed" node makes a block
before receiving EB0 or remaining Txs, it will not be able to continue 
from P1, but continue from P0 instead, creating a fork.

The blockchain from the perspective of that node:

```
P0 + (missing EB0) -> P1 + EB0 certificate (full chain unavailable)
        |
        \-----------> P1' (must avoid P1 and use last fully known block)
```

## Fully controlled emulated environment

Before coming to specific attack vector details, let us implement the attack
in fully controlled enviroment, where we can disrupt EB or transaction
delivery to specifically selected nodes, making them to perform a hard fork.

To show this, Piranha node was updated, and a filter module, which blocked 
EB receiving for 22% of nodes, was added. 

![image](evidence/forks-net-cluster.png)

Here, all nodes programmed to allow only 78% of all incoming
EBs. The decision to skip EB depends on the EB hash, and a skipped
EB is never downloaded. The forks appear in 10-20 blocks after 
the behaviour was activated --- when the parties have to continue
the chain, but they have no correct EB in their posession.

Note, that the attack emulation is concentrated on **receiving** 
end of connection. If there would be a realistic way to install 
such filter, and malicious party would be able to knock out these 
22% honest parties, then the attacker could reduce Praos security 
threshold: adversarial party needs $(100-22)/2 = 39$ percent of 
stake in this case to take over Praos blockchain.

But despite no way to install such a filter directly being known
maybe there are other ways to achieve similar knocking-out
effect. Let us discuss that.

## Attack vector research on real networks

The following attacks can potentially disrupt data availability and 
certification vote.
The table is not full since other flood attacks can potentially
be proposed here.

Vector | Mechanism (with respect to T22) | Result
--- | --- | ---
T09+T19 | Withholding from EB generation and certification | Negative (theoretical)
T20 | Adversarial Eb/Tx relaying | Negative
T24 | Duplicate heavy transactions flooding | Negative
T27 | Network and mempool partitioning | Negative

The attack vectors are now will be discussed in more detail.

### T9 + T19 withholding from EB generation and certification

Theoretical assessment: the attack does not touch Praos block production, 
despite Leios block production damage. No real-life experiment was conducted.

### T20 withholding

T20 attack vector: a node selectively stops information relaying
to other nodes (e.g. EBs and transactions).

Maximal eclipsing effect is achieved when a node refuses to receive 
EBs and transactions (therefore it will not vote and will not distribute 
the EBs/txs to others). The [T20 report](../t20/t20-report.md) found that 
withholding (as well as combined with tx flood) does not show Praos
block production disruption.

Implementation of this threat in testnet or mainnet environment would
be even harder as compared with the controlled environment, since 
full-scale Cardano network has many additional protection mechanisms 
(peer rotation, peer discovery protocol, etc).

### T24 duplicate heavy transactions flooding

The [T24 experiments](../t24/t24-report.md) showed that duplicate transactions
flooding does not show Praos block production disruption.

### T27 network and mempool partitioning

The [T27 simulations](../t27/t27-report.md) showed that neither isolating a region 
nor tx flood with aim to isolate mempools does not show Praos block production 
disruption.

## Further research

1. Include some lower-level metrics into research of attack vectors (CDF and block,
   transaction arrival delays to bridge a gap between simulation low-level research 
   and this higher-level research).

2. More extensive research of T9+T19 and T20 is necessary. 

## Results

1. Exact formulation of T22 requires extensive control over topology and nodes' 
   connections. There are no instruments, known to Red Team, which allow this 
   control in real network, although their possibility cannot be excluded.

2. However, other vulnerabilities can also be used as "attack vectors" 
   for data withholding and Praos disruptions and effectively imitate that instrument.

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

# Threat T20: Withhold announced EB or endorsed transactions, ver. 1.2 (final)

Red Team, IO|Labs <br> Activities: July–August 2026; final report: 2 December 2026

## Abstract

Adversaries node may deliberately prevent or delay the diffusion of EB transaction data to 
disrupt the certification process and degrade network throughput.

A fully controlled network was established, which provides the most comfortable 
conditions for blocking propagation of EB transaction data. The measured performance 
disruption was smaller than the stake share of the adversarial nodes. Only combination 
of the attack with tx-flood disrupt the network. That effective combined attack was 
mitigated by proper implementation and tuning of Leios Fetch protocol.

The threat research is based on Piranha net-rs nodes cluster (which emulates Cardano
network). The nodes are fully compatible with Leios protocols and can work together 
with Haskell node in the same blockchain. Nevertheless, real-life experiments on
Haskell nodes were not conducted, and this is yet to be done.

Due to Red team instruments and methods, this report studies high-level manifestations of
the threat (EB voting rate, certification rate, throughput), and does not study 
lower-level metrics.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Medium**

Mitigation: **prototype-2026w35**; status: **retest needed**. EBs are fetched
more aggressively, prioritized by their certification window (consensus #2237);
from rc-2026w41 a node fetches an EB only for an election it saw or a
certificate it verified, and an announcement with the wrong EB size is neither
relayed nor voted for. T20 ran in Rust emulation only, not against these builds.

Impact was assessed as low because the experimentations did not show
reliable network disruption.

Effort was assessed as medium because one 
needs malicious nodes, which can make sophisticated attacks on protocols. 
Also, this attack requires stake and equipment to have enough block
producing nodes, working in the network.

## Experiment set-up

In order to test possibilities in T20 attack, a local Piranha cluster was 
established, and tested under various (adversarial) test scenarios.

Some nodes are "honest" and do not participate in adversarial activity,
others are "adversarial". Typical scenario is a combination of normal work 
(all nodes behave honestly) and an attack (adversarial part performs an attack).
Typical layout is 10+10+10 mins run (10 min. normal, 10 min. 
adversarial, 10 min. normal). 

Ultimate target of the attack: stop EB certification. 

### Network 1: Piranha (net-rs) fully emulated network

This set-up allows us to check protocol parameters and select plausible attack vectors.

* Piranha (net-rs) network, only emulated (ledger-less) net-rs nodes. They implement
  protocols and emulate node behaviour, but do not have ledger.

* Basic topology: random, network diameter 4. Network delays are emulated 
  (ranges 10-300 ms).

* Basic txs tempo: transactions generated uniformly by all nodes, 1-4 tps
  (depending on test).

* The stake is distributed uniformly over the network.

## Results

The attacks are ordered by the attack power growth.

### 1 tps per node

We start with 1 tps per node load: 30 tps for network, 600 transactions
per hypothetical block (each 20 seconds), should be a normal load.

### Tx-submission cancellation

**Adversarial action:** cancel all tx-submission outbound messages for 
adversarial nodes, no other changes.

This chart shows average number of EB transactions per slot:
green shows certified TXs, blue shows TXs of proposed EB's.

**Note:** certified TXs are uniqe, but propsed TXs can be counted
multiple times: ``blue'' values greatly outnumbering ``grean'' ones
do not necessary mean that those transactions are lost 
(this is the question for a separate research).

![20% adversarial, tx-submission](evidence/data-1.0/aggregated-t20-equal-adv-20-smooth.png)

You can see a performance drop: 35-50 txs/slot certified by
the network under the attack, instead of 40-60 in normal 
work (12-16% loss --- less than stake share).

The dots show raw sizes of the blocks, and one can see
that this drop occurred mostly due to the blocks' shrinked size.

#### 20% adversarial, no tx-submission and Leios fetch protocols outbound messages

**Adversarial action:** adversarial nodes cancel all Leios Fetch txs and 
tx-submission outbound messages.

The performance drop is bigger, episodes of network stall. However, these
network stalls are in a part due to block generation, related to adversarial
nodes: an adversarial node generates EB with a new tx, which is known to 
noone except it (so EB is certified solely by its producer).

![20% adversarial, tx-submission and fetch](evidence/data-1.0/aggregated-t20-equal-adv-leios-20-smooth.png)

### 100% adversarial, tx-submission cancellation

**Adversarial action:** cancel all tx-submission outbound messages for 
adversarial nodes, no other changes (unrealistic scenario).

![100% adversarial](evidence/data-1.0/aggregated-t20-baseline-advfull-20-diameter4.png)

### Combined attack, T20 + high load

The previous experiments do not show substantial degradation of performance, so
the attack was combined with tx-flood mempool fragmentation attack (T27).

In Leios network transactions are distributed using two protocols: Tx-submission 
protocol and Leios Fetch protocol. By adding high-load we can try to 
block tx-submission protocol effectiveness: nodes, flooded by new txs,
will not take them via tx-submission (or will drop older txs), thus having
more weight on Leios Fetch protocol.

This emulation is performed in 20-node environment (due to performance constraints).

Let's compute maximal network throughput: 
$$\frac{2000 \textrm{ tx-per-block}}{20 \textrm{ slots-for-block}} = 100 \textrm{ tps}$$
This tps cannot be achieved (due to stochastic nature of 
praos block generation), and maximal observed performance is 1.5 times smaller.

So, if each node generates load of 4 tps gives us $20 \textrm{ nodes} \cdot 4 \textrm{ tps} = 80 \textrm{ tps}$,
about maximal throughput. 

Piranha (net-rs) Leios Fetch protocol is implemented in two ways:

1. After receiving LeiosOfferTxs from a peer, the node immediately initiates LeiosFetchTxs
command and fetches all txs from the peer, known at this moment.

2. After receiving LeiosOfferTxs from a peer, the node initiates multiple 
waves of LeiosFetchTxs (a wave per slot, up to $L_{hdr} \cdot 3 + L_{vote}$ waves),
to download all txs, that could be obtained by the peer between the waves.

The difference in protocol performance can be seen in two pics:

### One fetch wave, 4 nodes diameter, 4 tps per node, 300ms max network delay

Maximal achieved throughput is $60 tps$, and performance slowly degrades. This attack
has effect bigger than 20% of the stake (1.5 times production degradation, with 
episodes of EB certification stalled).

![scale=0.5](evidence/data-1.1/t20-wave1-advlei-20-blk-4.0-diam4-300ms.png)

### Several fetch waves, 4 nodes diameter, 4 tps per node, 300ms max network delay

Maximal achieved throughput is $70 tps$ (separate spikes), performance still slowly 
degrades. The attack has some influence, but not clearly distinguishable from network 
degradation.

![scale=0.5](evidence/data-1.1/t20-wave7-advlei-20-blk-4.0-diam4-300ms.png)

## Discussion

The tx-submssion and Leios fetch experiments were conducted in very favourable setting for
the attack: fixed network with properly adjusted parameters to create proper network 
disruption (network connectivity, big delays between nodes). The real network has better 
topology and multiple additional protecting mechanisms (connection management, node 
reliability ranking, discovery protocol), which can only diminish the attack effectiveness.

Nevertheless, pure tx-withholding and Leios fetch attacks do not achieve its target and
remain in "safe" perfromance impact zone (performance degradation is smaller than the
share of the attacking nodes' stake). Only combination of this attack with T27-style
tx-flood leads to EB certification disruption.

## Proposed mitigations

It is demonstrated by the research that proper tuning of Leios protocol may greatly
help to mitigate this and adjacent threats. The following measures seem to be able to 
improve performance:

* improve error recovery;

* detect and avoid poorly responding nodes;

* rotate nodes so that load is better distributed along the network;

* avoid stake concentration (thus avoid easy isolation of a node).

## Further attacks and analysis

This experiment does not claim that the attack had no effect on lower-level protocol
and security metrics, it studies only higher-level effects. This research is yet to be 
performed.

There also could be particular implementation details and bugs in Haskell node, so this 
attack should be performed on Musashi testnet or similar network to finally confirm the 
findings.

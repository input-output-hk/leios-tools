# Threat T10: Decline to vote, ver. 1.1 (final)
Red Team, IO|Labs <br> Activities: August–November 2026; final report: 4 December 2026

## Abstract

Threat T10 corresponds to behaviour where some nodes decline to 
vote for Leios blocks (while still participating in other node 
protocols and activity). This may lead to reduced EB certification 
and, as a result, to effectively disabling the Leios protocol.
The behaviour may be malicious, although the honest variant (when
nodes are misconfigured or disabled due to technical problems)
is also possible.

It is expected, however, that the whole blockchain will remain functioning
(maybe with throughput reduced), if this attack is not combined with other
attacks.

The result of experimentation supports this claim: when this situation
was reproduced, the network remained stable.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Medium**

Effort: **Medium**

Mitigation: **rc-2026w44**; status: **partial**. Adaptive endorsements shrink
the EBs that producers forge when votes miss quorum, refined in rc-2026w45
(consensus #2480, #2481). This limits wasted capacity but does not restore
certification.

Impact was assessed as medium because voting disruptions can seriously
damage Leios performance, although they cannot damage network stability.

Effort was assessed as medium because one needs some substantial stake 
for the attack. Formally one needs 25% of nodes to be adversarial for
success, but switched off and misconfigured nodes can low this bar.

## Experimentation

If protocols are properly implemented, then there is no question that the
T10 attack will not touch the Praos protocol. However, the protocol
implementation can be vulnerable to this attack (due to implementation
bugs). So, the main issue here is to check the implementation in a 
real network, in a setting when more than 25% of nodes do not vote for EBs.

This condition was observed during the deployment of test instance of Haskell 
Cardano Leios node to the Musashi testnet. In the initial state right after 
the deployment, the BLS keys configuration (needed for Leios voting) was
omitted from the initial deployment.
After a while, when more pools with stake have registered, the 75% voting 
threshold was no longer being met. This is the so-called 'stake dilution'.
During this period almost no EBs got certified, but Praos blocks proved to 
be added to the blockchain.
After adding BLS keys to test node instance, the test node started voting and 
therefore 75% threshold limitation was fulfilled. EB blocks started 
to be certified immediately.

The experiment was not deliberately planned. This condition was observed
during regular work with the Musashi testnet. Freshly registered stake pools
were not properly configured with block-producing and voting nodes, which
effectively led to a T10 attack.

## Normal behaviour

We cannot specify single normal behaviour for Musashi testnet (the behaviour
heavily depends on load, network configuration, etc), but here are several examples,
which show typical throughput for 18-30 txs per slot.
As the data shows, EBs are created and certified during these episodes.
A slight increase in praos block tempo can be observed under attack.

### Centrifuge

| range | accepted-txs | slot-count | average-txs-per-slot | average-voting%-per-range | eb-count | non-voted | non-voted-ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 66028–66151 | 62994 | 3438 | 18.3229 | 78.80% | 115 | 53 | 46.09% |

### Centrifuge + two additional tx sources

| range | accepted-txs | slot-count | average-txs-per-slot | average-voting%-per-range| eb-count | non-voted | non-voted-ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 54801–54870 | 47887 | 1580 | 30.3082 | 82.97% | 65 | 14 | 21.54% |

Slots per praos block: 1580/70 = 22.57

## Behaviour without EB certification

Between 2026-08-12 22:45:00 UTC and 2026-08-13 05:31:45 UTC the network
produced only two certified EBs due to node misconfiguration.

Centrifuge performance example (2026-08-12 23:11:02 UTC to 2026-08-12 23:37:50 UTC):

| range | accepted-txs | slot-count | average-txs-per-slot | 
| --- | --- | ---: | ---: |
| 25187–25271 | 35189 | 1608 | 21.884 |

Slots per praos block: 1608/84 = 19.14

## Experimentation revisited (12–13 November 2026)

The experiment was tried again, with w45 version and with Musashi testnet. 
The test was tried several times, for a full cycle of centrifuge, under different scenarios.

### Normal scenario

Full centrifuge 1 hour session (10pm UTC till 11pm UTC), remaining mempool txs were processed for 16 more minutes.

| range | range-description | accepted-txs | slot-count | average-txs-per-slot | average-slots-per-rb | average-voting%-per-range| eb-count | eb-certified |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100099–100276 | all | 199871 | 4623 | 43.2340 | 25.972 | 77.24% | 159 | 72 |

Second attempt:

| range | range-description | accepted-txs | slot-count | average-txs-per-slot | average-slots-per-rb | average-voting%-per-range| eb-count | eb-certified |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 102486–102665 | all | 177367 | 4669 | 37.9882 | 25.939 | 76.50% | 156 | 69 |

### Scenario with no Leios voting quorum

Full centrifuge 1 hour session (8pm UTC till 9pm UTC), remaining mempool txs processed for 43 more minutes.
PIR0 node with 9.52% stake was configured without BLS keys (parameter `--shelley-bls-key` was removed 
and the node restarted), so that only 2 EBs were certified during the whole test session (at 75%). 
Nothing else in configuration was altered.

| range | range-description | accepted-txs | slot-count | average-txs-per-slot | average-slots-per-rb | average-voting%-per-range| eb-count | eb-certified | 
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 99813–100065 | all | 80163 | 6211 | 12.9066 | 24.549 | 75.00% | 223 | 2 |

### Discussion

One can see the following difference in stats under attack as compared to normal:

* Certified EB count: 2 EBs (barely accepted) instead of 72/69 (so, Leios voting was effectively blocked).

* Tx rate per slot: dropped 3 times without Leios quorum (12.9 instead of 43.2/37.9).

* Praos block count per slot: slightly increased (6%, 24.549 slots per block vs 25.972/25.939 slots per block
  in case of normal functioning). The effect resembles that in previous experiment, but relatively
  small --- maybe statistical artifact.

The network remained stable and no other problems (in addition to reduced throughput) were found.

## Results

Without Leios quorum (when nodes are misconfigured and refuse to vote for EBs), 
the network seems to be stable and the performance corresponds to typical Praos level.

A slight increase in praos block rate per slot under T10 attack is observed (possible testing/statistical artifact).

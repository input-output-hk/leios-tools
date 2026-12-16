# Leios Red Team: Initial Summary of Risks and Mitigations

**Date:** 29 October 2026

**Updated:** 14 December 2026

**Project:** Ouroboros Leios

**Version:** 0.3

**Scope:** Threats T1-T35 of [Leios threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md) version 0.6 [commit](https://github.com/input-output-hk/ouroboros-leios/commit/70939284d2fec98cd489a41a83072e0cd148b205)

**Related GH issue:** [Publish summary of risks and mitigations, #1150](https://github.com/input-output-hk/ouroboros-leios/issues/1150)

## Abstract

Between 20.07.2026 and 07.12.2026, the Leios Red Team conducted a multi-tiered adversarial assessment of the Cardano node with the Ouroboros Leios protocols, evaluating its resilience against the defined threat model. The assessment targeted the Ouroboros Linear Leios consensus mechanism, ledger validation, and network node infrastructure across simulated models, emulated topologies, and live testnets (including the Musashi network) to replicate sophisticated external attackers and malicious node operators.

Through active exploitation, the team identified 3 High, 7 Medium, and 8 Low impact vulnerabilities. Notably, we successfully executed a Trojan Horse endorser block (EB) attack (T11), demonstrating a potential financial exposure of unlimited funds and a breakdown of transaction validity and determinism.
Additionally, EB certification and protocol throughput (liveness) were severely degraded by transaction floods (T27), duplicate BLS key re-registration floods (T24), and committee members declining to vote (T10).
Meanwhile, EBs with malformed transaction bodies (T13) crashed committee nodes, selective data withholding enabled a Praos safety attack (T22), and a low-effort connection-flooding EB request attack (T35) caused severe memory exhaustion, a node restart, and a 22-minute block-production gap on targeted infrastructure without causing sustained network-wide certification denial.
A further 4 threats, assessed by analysis alone, were rated 1 High (T1), 1 Medium (T9) and 2 Low (T17, T30).

In direct response to these findings, the Leios engineering team implemented targeted protocol hardening, stricter EB validation rules, and resource-throttling mitigations.
Subsequent Red Team retesting confirmed that 4 exploit paths (T6, T7, T11, T12) are now closed.
Of the remaining findings, 6 have mitigations awaiting retest (T13, T20, T21, T22, T27, T35), 2 are partially mitigated (T10, T24), 2 remain unmitigated (T19, T23), and 4 require no mitigation (T14, T15, T18, T26). The CIP-164 threat model has been updated to reflect these findings (pending merge of version 0.7).

## Contents

- [Abstract](#abstract)
- [Risk Assessments](#risk-assessments)
- [Scope and evidence](#scope-and-evidence)
- [Executive summary](#executive-summary)
- [Threat status](#threat-status)
- [Threat assessments](#threat-assessments)
- [Mitigation validation and remaining analysis](#mitigation-validation-and-remaining-analysis)
- [Assessment methodology and evidence limitations](#assessment-methodology-and-evidence-limitations)

## Risk Assessments

Threats are assessed on two axes: Impact and Effort, with a scale of *high*, *medium*, and *low*.
The system is defined as the nodes, network, blockchain, and supporting infrastructure that
implements the Praos and Ouroboros ledger and consensus protocols known as Cardano.
Impact is defined as the maximal observed or estimated degree of harm or disruption to the system.
Effort is defined as the degree of difficulty an attacker would expend in terms of time, cost,
and technical work to develop and apply a threat to the system.

**Impact**

- High - Financial/trust/security loss
- Medium - Liveness or throughput severely reduced
- Low - Performance reduced but stable

**Effort**

- High - State backed
- Medium - Company backed
- Low - Individually backed

**Mitigation**

Each report names the first release that carries mitigation, or *none*, and its status:

- Verified - a retest on that release or a later one shows the attack no longer causes harm
- Partial - the mitigation limits the harm, but the attack still succeeds in part
- Retest needed - mitigation shipped, but the attack has not been re-run against it
- Open - no release carries mitigation, though mitigation external to the system may be recommended
- Not needed - the attack causes no harm that requires a change to the node

## Scope and evidence

This assessment evaluates version 0.6 of the public threat model (commit [`70939284d2fec98cd489a41a83072e0cd148b205`](https://github.com)), synthesizing tested conditions, empirical outcomes, mechanism analysis, and remaining validation gaps.

### Test environments

Experiments were executed across four progressive tiers of fidelity and prototype revisions:

- **Simulation:** A Rust implementation using simulated networking with controlled topology, timing, and transaction workloads at scales unattainable in live environments. Useful for protocol design and behavioral analysis, though not proof of Haskell node correctness.
- **Emulation:** Rust test nodes running complete Leios protocols over real networking with simplified ledger behavior and emulated validation, establishing baseline attack mechanics and performance impacts.
- **Mixed proto-devnet:** Adversarial Rust nodes interacting with real Haskell nodes and relays on a single host with traffic-shaped network delays (typically one 20%-stake adversary against three honest Haskell pools holding 80% stake).
- **Musashi testnet:** Up to 10 adversarial Rust nodes on hosted servers (with and without relays) executing coordinated, at-scale attacks against live Haskell nodes (primarily IOG infrastructure).

### Evidence boundaries and caveats

- **Point-in-time snapshots:** Results from prototypes `w32`, `w34`, and `w38` represent historical observations rather than continuous coverage across all subsequent releases. Similarly, the November 2026 `w43` campaigns retested earlier `w34` invalid-EB findings against a specific revision; they serve as point-in-time verification campaigns, not an automated regression suite.
- **Observability limits:** Observing a certified EB on the network does not guarantee its inclusion in a Ranking Block or ledger application by honest nodes. Likewise, a target node remaining online during an attack does not confirm it received or processed the malicious payload.
- **Scope of negative results:** Unsuccessful exploit attempts indicate resilience only under the specific configurations, parameters, and workloads exercised.

## Executive summary

Between July and December 2026, the Red Team tested what happens when a Cardano node running Ouroboros Linear Leios must rely on peers that may withhold data, stop voting, or send a block it should reject.
We began with version 0.6 of the threat model, covering T1 through T35.
The Rust simulator let us isolate how partitions affected certification and transaction delay, and Rust nodes running over real network connections let us measure how withholding affected throughput with a simplified ledger.
On a mixed development network and the live Musashi testnet, we could then observe what honest Haskell nodes actually certified, which transactions reached the ledger, and whether block production continued.
The experiments yielded 3 High, 7 Medium, and 8 Low impact findings.
Four further threats received ratings from analysis alone.

The clearest example of why we followed transactions all the way to settlement came on Musashi.
A committee running the w34-era prototype certified a Trojan Horse endorser block (EB), and an unauthorized spend of 1,000 test ADA from a pool address settled.
The amount in the test was limited, but the same flaw put any funds secured by the affected validation rule at risk.
In prototype-2026w35, engineering changed the committee to validate an EB’s transactions before voting.
Our first Musashi retest was inconclusive because the transactions never reached the committee.
In one w36 proto-devnet run, the committee fetched the EBs, found the transactions invalid and declined to vote.
None of the 129 unauthorized spends settled.
That before-and-after result is one of four verified mitigations.
On rc-2026w46, we verified that nodes kept votes for at most 128 points, although they still counted old votes again after eviction.
On rc-2026w47, nodes rejected replayed old votes and, at the tested 20 % double-voting stake, counted a double voter only for a block on the receiver’s chain. [T11](#t11-create-invalid-eb), [T6](#t6-vote-equivocation), [T7](#t7-double-voting), [T12](#t12-create-invalid-vote)

Other tests showed what users could lose even while the underlying Praos chain continued producing blocks.
In one Musashi run, a pool holding 9.52% of stake stopped voting.
Only 2 of 223 EBs were certified, and accepted transactions per slot fell to about one third of the comparison runs.
On Musashi w32, a smaller share of EBs reached certification during transaction floods under background load.
On the w43 proto-devnet, repeated announcements of an ordinary transaction triggered only one fetch per receiver.
In a later Musashi run, repeated pool key re-registrations more than halved accepted transactions per slot. [T10](#t10-decline-to-vote), [T27](#t27-mempool-partitioning-via-network-control), [T24](#t24-submit-duplicate-transactions)

Some failures reached further.
Malformed transaction bodies crashed committee nodes on the w34 proto-devnet, and Musashi operators confirmed crashes on the same decoding path.
In controlled Rust emulation, forks appeared 10-20 blocks after nodes began filtering incoming EBs.
An honest node missing a certified EB or its transactions cannot validate the ranking block carrying the certificate, so selective withholding could exclude honest stake from the Praos chain.
We found no way to impose that filtering on a real network, and no attack demonstrated Praos disruption on rc44.
Additional timing measurements may be needed to determine whether honest nodes receive certified data within the time Praos allows under realistic network conditions.
On targeted infrastructure, a flood of EB requests exhausted memory, a node restarted, and block production had a 22-minute gap.
Network-wide certification continued without a sustained interruption.
These findings make both the individual node’s recovery and the network’s ability to keep processing transactions important outcomes for retesting. [T13](#t13-reference-invalid-transactions-in-eb), [T22](#t22-selectively-withhold-data-from-most-honest-nodes), [T35](#t35-creating-many-fake-downstream-connections-and-requesting-the-same-eb-multiple-times)

**Residual risks**

- **Node crashes and resource exhaustion.** Engineering has shipped protections for malformed transaction bodies and excessive EB requests. Retests still need to confirm that committee nodes survive malformed data and that targeted infrastructure sustains block production under load. [T13](#t13-reference-invalid-transactions-in-eb), [T35](#t35-creating-many-fake-downstream-connections-and-requesting-the-same-eb-multiple-times)
- **Data arriving too late.** Changes to fetching, caching and scheduling have shipped and await retest on Haskell nodes.
  Tests need to show that voters receive data before their deadline under withholding and flooding, that certification and transaction inclusion recover after a partition, and that certified data reaches other honest nodes within the time Praos allows. [T20](#t20-withhold-announced-eb-or-endorsed-transactions), [T21](#t21-selectively-withhold-data-from-voting-committee), [T22](#t22-selectively-withhold-data-from-most-honest-nodes), [T27](#t27-mempool-partitioning-via-network-control)
- **Throughput loss despite partial protections.** Smaller EBs limit wasted work when votes are missing, but certification can still stall. Transaction submission controls still leave nodes paying the validation cost of repeated pool key re-registrations.
  Repeated abstention runs need to establish how much throughput the fallback preserves under load, and a retest of the planned signature-processing change needs to show that it preserves certification and throughput during re-registrations. [T10](#t10-decline-to-vote), [T24](#t24-submit-duplicate-transactions)
- **Transaction ordering.** A block producer can omit an available certificate and place its own transaction ahead of a user’s. The test demonstrated the delay. Its financial impact remains unmeasured, and the proposed mitigations have yet to ship.
  A matched test with transactions whose order carries value would establish the cost to the user and whether a mitigation removes the producer’s advantage. [T19](#t19-omit-available-eb-certificate-and-fill-rb-with-own-transactions)
- **Stale EBs competing with fresh traffic.** On w34, fresh certification continued at its normal rate during both bursts on links without a bandwidth cap.
  Traffic prioritization remains open, so stale EBs could still delay ranking blocks and fresh EBs under congestion.
  Closure requires measuring both delays during repeated bursts on bandwidth-constrained links and confirming that nodes serve Praos traffic first and fresh Leios traffic before stale traffic. [T23](#t23-withhold-then-release-large-number-of-ebs)

Four other tested cases require no node change under the assessed conditions.
On w38, honest nodes rejected all 27 delivered blocks with invalid certificates, including the seven in which one key purported to represent the full committee. [T14](#t14-include-invalid-certificate-in-rb), [T15](#t15-forge-certificate-without-quorum)
Protection against transaction insertion belongs at the application layer, and the conflicting-spend test settled one transaction per input. [T18](#t18-insert-or-replace-transactions-in-eb), [T26](#t26-submit-conflicting-transactions)

From analysis alone, we rated a practical break in the cryptography Leios inherits from Praos High impact and the throughput risk from producers declining to create EBs Medium impact.
Whether the disclosed cryptographic weaknesses apply to Cardano and whether producers have enough incentive to create an EB when eligible remain open. [T1](#t1-any-threat-to-praos), [T9](#t9-decline-to-create-eb)
The two Low impact analyses found no independent way to extract value by validly reordering compatible, signed transactions and identified late governance votes and software incompatibility as hard fork risks that still need testing. [T17](#t17-reorder-transactions-in-eb), [T30](#t30-coordinate-governance-attacks-to-prevent-hard-fork)

Engineering will address the remaining findings as Leios moves toward release.
The Red Team will review those changes, repeat the relevant tests on future release candidates, and record which version and observed outcome support closing each finding.
Pending that review and testing, we expect the final release to address every threat in scope with a verified mitigation or a documented assessment showing why no change is needed.

## Threat status

The table summarizes assessment status, impact, effort, and evidence for each
threat. The individual assessments describe the findings, tested conditions, and
remaining validation gaps.

| Threat # | Threat summary | Status | Impact | Effort | Evidence assessment |
|---|---|---|---|---|---|
| [T1](#t1-any-threat-to-praos) | Any threat to Praos | final | High | High | OpenAI and Anthropic disclosed weaknesses in unnamed cryptographic schemes. Applicability to Cardano remains unknown. High impact and High effort apply to a practical cryptographic break. Broader Praos consensus was outside the assessment. |
| [T2](#t2-vrf-grinding-on-eb-eligibility) | VRF grinding on EB eligibility | out of scope | — | — | Grinding resistance not assessed |
| [T3](#t3-vrf-grinding-on-voting-eligibility) | VRF grinding on voting eligibility | out of scope | — | — | Grinding resistance not assessed |
| [T4](#t4-vrf-key-compromise) | VRF key compromise | out of scope | — | — | Key compromise not assessed |
| [T5](#t5-eb-equivocation) | EB equivocation | prelim | — | — | Direct EB-equivocation coverage and resource impact unestablished |
| [T6](#t6-vote-equivocation) | Vote equivocation | final | Medium | Low | 14 proto-devnet runs: rc-2026w46 re-counted every replayed old vote, rc-2026w47 refused all with no CPU change; rc-2026w48 and network-scale amplification untested |
| [T7](#t7-double-voting) | Double voting | final | Low | Medium | rc-2026w46 counts both votes of a 20 % double voter, rc-2026w47 only the on-chain one; no election certified twice; ≥50 % double-voting stake and rc-2026w48 untested |
| [T8](#t8-bls-key-compromise) | BLS key compromise | out of scope | — | — | Key theft and recovery not assessed |
| [T9](#t9-decline-to-create-eb) | Decline to create EB | final | Medium | Medium | Untested; T9 + T19 model predicts 36% EB-opportunity loss at 20% stake (1.8 times stake share); proposed proto-devnet throughput experiment not yet run |
| [T10](#t10-decline-to-vote) | Decline to vote | final | Medium | Medium | w45 Musashi testnet run with 9.52% of stake abstaining certified 2 of 223 EBs. Praos continued, transaction throughput fell to one third, and combined attacks remain untested. |
| [T11](#t11-create-invalid-eb) | Create invalid EB | final | High | Medium | An unauthorized spend settled on the w34-era Musashi testnet. On the w36 proto-devnet, 0 of 129 settled. No attack EB was endorsed on rc-2026w43, where the Trojan Horse remains untested. |
| [T12](#t12-create-invalid-vote) | Create invalid vote | final | Medium | Low | w34 memory grew about 1.2 KB per vote. rc-2026w46 verified the 128-point bound. rc-2026w47 counted no tested invalid vote. Malformed signatures from seat holders and rc-2026w48 remain untested. |
| [T13](#t13-reference-invalid-transactions-in-eb) | Reference invalid transactions in EB | final | Medium | Medium | w34 committee-node crash via certified EB; upstream fix identified, not re-verified on w43 |
| [T14](#t14-include-invalid-certificate-in-rb) | Include invalid certificate in RB | final | Low | Low | w38 rejected all 27 delivered blocks with at most one aggregate verification per block. The resource cost under repeated attack remains unmeasured. |
| [T15](#t15-forge-certificate-without-quorum) | Forge certificate without quorum | final | Low | Low | Tested one-key/full-committee forgery rejected |
| [T16](#t16-omit-targeted-transactions-from-rb-and-eb) | Omit targeted transactions from RB and EB | out of scope | — | — | Lower throughput or invalid block, but only for one given slot won by adversarial node |
| [T17](#t17-reorder-transactions-in-eb) | Reorder transactions in EB | final | Low | Low | Analysis identified no independent value-extraction mechanism through reordering alone. Scenarios requiring insertion or replacement fall under [T18](#t18-insert-or-replace-transactions-in-eb). |
| [T18](#t18-insert-or-replace-transactions-in-eb) | Insert or replace transactions in EB | final | Low | Low | Local network demonstrated insertion before a selected transaction in a certified EB; replacement and economic gain/loss untested |
| [T19](#t19-omit-available-eb-certificate-and-fill-rb-with-own-transactions) | Omit available EB certificate and fill RB with own transactions (extractive or defensive) | final | Low | Low | Local network established certificate omission and chosen attacker-before-victim order on three Haskell chains; financial impact unmeasured |
| [T20](#t20-withhold-announced-eb-or-endorsed-transactions) | Withhold announced EB or endorsed transactions | final | Low | Medium | In Rust emulation, withholding alone reduced throughput by less than the adversarial stake share, and repeated fetching reduced disruption with T27. The prototype-2026w35 and rc-2026w41 mitigations need retesting. |
| [T21](#t21-selectively-withhold-data-from-voting-committee) | Selectively withhold data from voting committee | final | Medium | High | T20 withholding alone degraded performance below stake share. Partitioning temporarily stalled certification in simulation. Flooding degraded Musashi voting. Targeted withholding and flooding with reduced committee participation remain untested here. |
| [T22](#t22-selectively-withhold-data-from-most-honest-nodes) | Selectively withhold data from most honest nodes | final | High | High | Emulated filtering caused forks after 10-20 blocks. No attack demonstrated Praos disruption on rc44. Real-network selective withholding remains unproven, and egress scheduling needs retesting. |
| [T23](#t23-withhold-then-release-large-number-of-ebs) | Withhold then release large number of EBs | final | Low | Medium | No measured harm at tested scale; sustained congestion untested |
| [T24](#t24-submit-duplicate-transactions) | Submit duplicate transactions | final | Medium | Low | w43 deduplicated node-to-node fetches and bounded local validation. rc-2026w44 mitigation is partial. Later Musashi BLS re-registrations more than halved throughput. Unprivileged peers, remote services, and distinct signatures remain untested. |
| [T25](#t25-submit-invalid-transactions) | Submit invalid transactions | prelim | — | — | No isolated real-node result established |
| [T26](#t26-submit-conflicting-transactions) | Submit conflicting transactions | final | Low | Low | One Musashi testnet run found one settled spender per input and no measurable degradation in certification or inclusion. Rejection costs and larger, sustained floods remain untested. |
| [T27](#t27-mempool-partitioning-via-network-control) | Mempool partitioning via network control | final | Medium | High | Simulated isolation temporarily stalled endorsements and delayed transactions. Certification fell during Musashi w32 floods under background load. Live partition testing and a flood retest on later releases remain open. |
| [T28](#t28-honeypot-contract-creating-transaction-races) | Honeypot contract creating transaction races | out of scope | — | — | Application economics not assessed |
| [T29](#t29-exploit-implementation-differences-between-node-versions) | Exploit implementation differences between node versions | out of scope | — | — | Adversarial mixed-version behavior not assessed |
| [T30](#t30-coordinate-governance-attacks-to-prevent-hard-fork) | Coordinate governance attacks to prevent hard fork | final | Low | High | Protocol analysis found no viable way to seriously disrupt the hard fork, and vote delay, hard fork software, and cross-version behavior remain untested. |
| [T31](#t31-honest-demand-exceeds-spo-storage-capabilities) | Honest demand exceeds SPO storage capabilities | out of scope | — | — | Long-term storage sustainability not assessed |
| [T32](#t32-silently-accumulate-bls-keys-to-forge-certificate) | Silently accumulate BLS keys to forge certificate | out of scope | — | — | Adaptive security and rotation effectiveness unresolved |
| [T33](#t33-silently-accumulate-vrf-keys-for-eligibility) | Silently accumulate VRF keys for eligibility | out of scope | — | — | Adaptive security and rotation effectiveness unvalidated |
| [T34](#t34-fork-to-extract-mev-from-a-recent-block) | Fork to extract MEV from a recent block | ? | — | — | Scope and feasibility pending; no mitigation validated |
| [T35](#t35-creating-many-fake-downstream-connections-and-requesting-the-same-eb-multiple-times) | Creating many "fake" downstream connections and requesting the same EB multiple times | in progress | High | Low | Under investigation; pending a retest of its mitigations |

**Legend:** Threat # = identifier in threat model version 0.6; EB = endorser
block; RB = ranking block; VRF = verifiable random function; BLS =
Boneh-Lynn-Shacham signature scheme; SPO = stake pool operator; MEV = maximal
extractable value. Status describes assessment progress: **final** = a final
report exists for the threat; **prelim** = preliminary assessment; **in
progress** = active investigation; **TODO** = pending analysis, not started;
**?** = pending analysis of feasibility or scope; **out of scope** = excluded
from this assessment. Impact and Effort are rated **High**, **Medium**, or
**Low** on the scales defined under [Risk Assessments](#risk-assessments), as
stated in the threat's report; **—** = not yet rated. A low rating applies to
its evaluated conditions, not every variant, implementation, or release. The
evidence assessment identifies validation gaps and historical failures that
require follow-up, including those under threats rated low.

## Threat assessments

### T1: Any threat to Praos

**Description.** Leios inherits the security assumptions of Ouroboros Praos, and AI-assisted cryptanalysis could weaken the elliptic-curve cryptography Cardano relies on.
Ed25519 authenticates payments and stake pool operations, while Praos uses verifiable random functions to prove block production eligibility and key-evolving signatures to authenticate blocks.

**Evidence.** On 2 December 2026, the US National Security Agency urged operators of national security systems to accelerate their transition to post-quantum cryptography, citing discoveries by AI researchers and the threat from future quantum computers.
On 5 December, OpenAI and Anthropic confirmed that their researchers had independently found mathematical weaknesses in some deployed cryptography while testing unreleased AI models and privately reported them to the US government.
Their public statement did not name the affected algorithms or key sizes. Whether the weaknesses affect Cardano signatures or Praos eligibility proofs remains unknown.

**Proposed mitigation.** Project Gibbon would preserve verifiable copies of Cardano’s chain history, including snapshots. [Gibbon announcement](https://www.youtube.com/watch?v=qXiUB42jSjY&t=3270s)
Cardano’s settlement-layer problem statement identifies transaction signatures, block signatures and proofs of slot eligibility as priorities for post-quantum migration. [CPS-0030](https://cips.cardano.org/cps/CPS-0030)

**Further attacks and analysis.** The report calls for tracking both AI-assisted cryptanalysis and quantum computing.
Whether the disclosed weaknesses apply to the algorithms and parameters Cardano uses remains open.

**Assessment.** A practical Ed25519 forgery has High impact. A forged payment signature could authorize spending without the key holder's consent, and a forged pool cold-key signature could certify a block-signing key in that pool's name.
The pool must also prove eligibility for the slot. A practical discrete logarithm break on Edwards25519 could compromise both that proof and block signatures, which rely on the same curve as Ed25519.
The High effort rating assumes state-backed research to discover a weakness and make it practical at Cardano's parameters.
The disclosures provide no cost estimate, and publication of a practical method could lower the effort for others.
The Red Team’s 7 December 2026 assessment relied on analysis alone and recorded mitigation as open, with no release providing one.
A broader assessment of Praos consensus remains outside the report's scope.

**Report:** [t01/t01-report.md](t01/t01-report.md)

### T2: VRF grinding on EB eligibility

**Assessment.** Out of scope.
Randomness manipulation and grinding resistance require separate protocol and security analysis.
Neither grinding resistance nor the proposed countermeasure was tested here.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T3: VRF grinding on voting eligibility

**Assessment.** Out of scope.
Randomness manipulation and grinding resistance require separate protocol and security analysis.
No empirical or cryptographic validation of the mitigation is claimed.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T4: VRF key compromise

**Assessment.** Out of scope.
VRF cryptography and key custody have not been assessed.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T5: EB equivocation

**Description.** A producer can distribute competing endorser-block announcements to waste resources or divide voting.
Exercising this threat requires production eligibility, valid variant EBs, and ranking blocks announcing their different hashes to different peers.
A relay merely modifying another producer's EB body creates a hash mismatch, not two valid competing announcements.

**Further attacks and analysis.** Exercise conflicting, valid EB announcements with controlled peer delivery and record each honest node's detection, voting, and chain choice.
Measure resource use and throughput against a matched baseline.

**Assessment.** Preliminary.
The mechanism is described above; direct EB-equivocation validation and its resource impact remain unestablished.

### T6: Vote equivocation

**Description.** Replayed or conflicting votes may interfere with certificate construction.
Repeating the same signed message is a duplicate-accounting case; signing valid votes for competing targets within the same voting context belongs to [T7](#t7-double-voting).
A Leios vote carries the hash of the ranking block (RB) that announces an endorser block (EB), the voter id and a BLS signature over the hash alone.
The vote carries no slot or epoch, so its signed contents remain valid while the voter keeps its seat.
BLS signatures are deterministic, so re-signing an earlier RB yields the bytes of the vote already sent: in the tested builds the distinct T6 instance is replay of valid votes.
A peer connection and captured honest votes are the only prerequisites for replay.
The forced-eviction test used a committee seat and induced eviction on rc-2026w46.

**Evidence.** On 20 November 2026 the Musashi testnet had a vote storm with no adversary: honest nodes re-accepted and re-relayed old, byte-identical votes, and certification stalled while Praos kept producing blocks.
The affected nodes ran builds from the `leios-prototype` branch.
Vote notification traffic reached about 1 Mbit/s, relays lost their idle CPU, and a transaction canary's inclusion time rose from 5–10 minutes to about 30 minutes.
The cause was given as a vote memory that kept the votes of only the last 128 points; rc-2026w47 shipped an 8-block vote window.
Between 30 November and 1 December 2026 the Red Team ran 14 fresh proto-devnet runs: three Haskell block producers holding 80 % of the stake ran rc-2026w46 or rc-2026w47, and net-rs, a fourth pool with 20 %, captured honest votes and sent them back unchanged.
A node counts and relays exactly the votes it adds, so a vote added a second time was counted and relayed again.

| Arm | Attack | Runs per build | rc-2026w46 | rc-2026w47 |
|---|---|---|---|---|
| A1 | 100 old votes per second for 15 minutes | 3 | Each node re-counted every replay it received, 54,161–70,657 re-counts per node; median CPU 18.5–24.9 % of a core; each old block certified again about 100–135 times | No replayed vote counted; median CPU moved 0.1–0.4 points |
| A2 | 130 votes per second for fabricated blocks, signed with net-rs's committee seat to evict old votes, then A1's replay | 3 | Every replayed vote re-counted on every node; median CPU rose from 0.6–5.3 % to 46.1–52.1 % of a core; about 370–470 certifications per old block | Neither flood nor replay counted; median CPU moved at most 0.6 points |
| A3 | 200 copies per second of votes for the newest 4 blocks, for 5 minutes | 1 | Each distinct vote counted once; CPU cost 2.2 points | Each distinct vote counted once; CPU cost 0.4–0.6 points |

**Legend:** Arm: attack variant. Old vote: a vote for a block at least 16 blocks behind the tip, twice the rc-2026w47 window. Re-count: a node adding a vote it had already added. Points: percentage points of one CPU core, against the node's own baseline.

Every announcing point (an RB hash with votes from at least two voters) was certified in every attack and recovery window of every run on both builds, and no connection was torn down by a vote.
On rc-2026w46 re-counting ended within 5 s of the attacker stopping, so the runs reproduce the storm's mechanism but not its stall.
On rc-2026w47 the window checked votes against the newest 8 blocks on the receiver's chain and refused old votes before unpacking their signatures, verifying the votes, or relaying them.
Deferring signature unpacking until validation also reduced the CPU cost of handling copies of votes the node already held.
In A1, connection teardowns after the epoch-1 boundary, none caused by a vote, left each node receiving 51–80 % of the replayed votes.

**Further attacks and analysis.** rc-2026w48, which disconnects a peer that sends old votes, was not tested.
Network-scale amplification, with honest nodes re-relaying old votes across many peers as on the Musashi testnet, was not tested, and relay traffic was not measured.
In the proto-devnet, relayed copies reached peers that had already counted the same votes.
All runs placed three nodes and net-rs on one host over loopback, with CPU sampled every 5 seconds; A3 rests on one run per build.

**Assessment.** On rc-2026w46, replay made every node in the three-node proto-devnet count and relay the old votes it received again and certify their blocks again.
When the sender used a committee seat to force eviction, median CPU reached 46.1–52.1 % of a core per node, and every announcing point was still certified.
On rc-2026w47, no replayed old vote was counted and median CPU moved by at most 0.6 points in the old-vote replay runs.
Each distinct in-window vote was counted once on both builds.
Impact is rated medium because nodes on rc-2026w46 counted and relayed old votes again, and the same mechanism stalled certification on the Musashi testnet.
Effort is rated low because replay needs only a peer connection and captured honest votes.
The proto-devnet runs verified the mitigation introduced in rc-2026w47, which combines an 8-block vote window with deferred signature unpacking.
The rc-2026w46 result does not describe rc-2026w47, and the negative result covers only the tested devnet conditions; rc-2026w48 and network-scale amplification remain open.

**Report:** [t6_t7_t12/t6-report.md](t6_t7_t12/t6-report.md)

### T7: Double voting

**Description.** An eligible voter signs individually valid votes for competing targets, supplied by producer equivocation or an existing fork.
In rc-2026w46 and rc-2026w47 a vote signs only the hash of the RB that announces an EB, so a slot leader that produces two valid RBs announcing the same EB creates two vote targets for one election.
The attacker needs a stake pool that wins slots and holds a committee seat.
These are distinct votes, not byte-identical replays.
Replays of one vote are [T6](#t6-vote-equivocation), and invalid votes are [T12](#t12-create-invalid-vote).
Competing certificates can affect chain selection only through their inclusion in RBs. [Threat model v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)

**Evidence.** Six counted proto-devnet runs, three on rc-2026w46 and three on rc-2026w47, ran between 2 and 3 December 2026 with three Haskell block producers holding 80 % of the stake and a net-rs pool holding 20 %.
On every slot it won, net-rs signed a second valid RB announcing the same EB, differing only in the protocol minor version, and sent each peer one of the two blocks (v0 and v1).
With Haskell weights of 0.2667 each, net-rs at 0.2 and a quorum of 0.75, two certificates for one election would need a double-voting stake of at least 0.5, so the test measured whether nodes count one seat twice.
After a 10-minute baseline, each run had a 15-minute control arm (A9), in which net-rs voted once, and a 15-minute attack arm (A8), in which it voted for both blocks.

| Release | A8 verdicts | A8 observation | A9 verdicts |
|---|---|---|---|
| rc-2026w46 | 3 DOUBLE-COUNTED | Every node counted both net-rs votes in 78 of 78 election–node pairs, each time one for a block its chain did not hold | 3 SINGLE-COUNTED |
| rc-2026w47 | 2 SWITCH-COUNTED, 1 SINGLE-COUNTED | No node counted a net-rs vote for a block off its chain; 3 election–node pairs counted both, each after a fork switch | 3 SINGLE-COUNTED |

**Legend:** A8, attack arm in which net-rs votes for both blocks; A9, control arm in which net-rs votes once; DOUBLE-COUNTED, a node counted both votes, one for a block off its chain; SWITCH-COUNTED, a node counted both only after its chain moved from one block to the other; SINGLE-COUNTED, no node counted both.

All 12 verdicts of the six counted runs matched the expectations registered before the runs.
The rc-2026w47 vote window refuses a vote for a block outside the newest 8 of the chain and does not remember a refused vote, so a resent copy is checked again after a fork switch.
No election had two certified blocks on any node on either release; when the honest votes split 2:1, neither block was certified.
Each Haskell node voted for at most one block per election in the tested runs.
Over the attack windows, 72–87 % of points were certified under A8 and 87–96 % under A9, against 100 % in every baseline, and every uncertified point was a block of a net-rs election.
On both releases the Haskell nodes vote on a slot after detecting its equivocation, which CIP-0164 Step 3 forbids: over eight runs, 264 of 315 Haskell votes for a block of an equivocated slot came after the voting node had traced that slot as an equivocation.
net-rs applies the rule and abstains.
No connection was torn down by a vote.
In A9, net-rs's single vote reached nodes as a vote for an election's block only when every node held v0 throughout, and it counted only when a Haskell node also voted.
Two further rc-2026w47 runs each had one such election with no honest vote, so their A9 arms were INCONCLUSIVE and the runs were repeated.
Their A8 arms were SINGLE-COUNTED.

**Further attacks and analysis.** Untested: a double-voting stake of 50 % or more, which needs a genesis stake change that the devnet guardrails forbid without approval; one key signing under different voter ids; competing EBs with different contents ([T5](#t5-eb-equivocation)); and rc-2026w48.
The CIP-0164 finding has not been checked against the current Leios branch.
The runs used one host and a single double voter.

**Assessment.** On rc-2026w46 every node counts a double voter's votes for both blocks of an election, one for a block off its chain, which is the precondition for two certificates with a double-voting stake of at least 0.5.
On rc-2026w47, under the tested conditions, a node counts the double voter only for the block on its chain, and both only after a fork switch; whether this suffices against a double-voting stake of 50 % or more is open.
At 20 % stake no election was certified twice on either release; the cost was lost certificates for elections whose honest votes split, the same with or without the second vote.
The split arises because the Haskell nodes vote on equivocated slots contrary to CIP-0164; under that rule the attack would cost the EB its certificate and nothing more.
Impact is low because even on unmitigated rc-2026w46 no election was certified twice at 20 % stake, although each split election lost its certificate.
The rc-2026w47 runs verified that the vote window prevented off-chain counting at the tested stake.
Effort is medium because the attack needs a stake pool that wins slots and holds a committee seat.

**Report:** [t6_t7_t12/t7-report.md](t6_t7_t12/t7-report.md)

### T8: BLS key compromise

**Assessment.** Out of scope.
T14 and T15 test certificate validation; they do not establish resistance to theft of genuine keys.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T9: Decline to create EB

**Description.** An eligible producer omits an EB, reducing the additional throughput available from Leios.
Leios requires an EB when the prepared transactions do not fit in the Praos block, and the omission carries no formal penalty.
Repeated omissions can reduce Leios throughput under load.
The only prerequisite is stake, which sets the attacker's share of RB production opportunities.

**Evidence.** The November–December 2026 analysis combines T9 with [T19](#t19-omit-available-eb-certificate-and-fill-rb-with-own-transactions) in a thought experiment where the producer skips its own EBs and omits EB certificates from its RBs but otherwise participates fully in Praos and Leios.
The model assumes RB producers are selected independently, with adversarial stake share `a`.
The adversary omits its own EB with probability `a` per production opportunity, and discards an honest predecessor's EB by omitting its certificate with probability `a(1-a)`.
The combined loss is `a + a(1-a)` of EB opportunities, or 36% at 20% stake, which is 1.8 times the stake share.

The report estimates that skipping the entire forging slot reduces throughput in proportion to the producer's stake and that including transactions in the RB can reduce that loss.
The report argues that producing empty RBs can be profitable because RB rewards are independent of transaction counts and an empty-block producer has lower hardware requirements.

**Proposed mitigation.** Use incentives or penalties to encourage inclusion of eligible EB certificates and production of EBs.

**Further attacks and analysis.** The report proposes a proto-devnet experiment with 3 Cardano nodes holding 80% of stake and 1 Piranha node holding 20%, under the same offered load from a magazine of 10,000 independent transactions.
It compares three setups: an honest control; Piranha including eligible certificates but adding no transactions to its own EBs or RBs; and Piranha skipping previous certificates and producing empty blocks.
Settled transaction throughput and EB certification are to be measured in each setup, with total throughput reported relative to the honest control, since RB transactions also contribute.
The honest control accounts for missed certifications under the parent-only rule.
If throughput is dominated by EBs and certification and payload sizes are comparable across producers, the model predicts roughly 80% and 64% of the honest control's EB throughput in the second and third setups.
The experiment has not been conducted.

**Assessment.** The report rates impact Medium because the combined attack could substantially reduce network throughput.
It rates effort Medium given the substantial stake required and the modest technical work and computing power involved.
In the report's model, the attack combined with T19 costs 36% of EB opportunities at 20% stake, 1.8 times the stake share, and rewards do not discourage it because RB production is rewarded regardless of the transactions in RBs and EBs.
The experimentation for actual impact of combined attack is yet to be performed.
The proposed mitigation remains open and has yet to appear in a release.

**Report:** [t09/t09-report.md](t09/t09-report.md)

### T10: Decline to vote

**Description.** Missing votes can prevent EBs from reaching quorum even while ranking-block production continues.
A node declines to vote for EBs while continuing all other protocol activity; the cause can be malicious or honest, such as misconfigured voting keys or technical failure.
The attacker needs only its own pools and enough stake that, together with any other non-voting stake, voting stake falls below the 75% quorum threshold.

**Evidence.** Two observations were made:

1. On Musashi in August 2026, omitted BLS-key configuration and newly registered, non-voting stake reduced participating weight below the historical 75% quorum threshold. Between 12 August 22:45 and 13 August 05:31 UTC, only two certified EBs were recorded, while Praos blocks continued.
A sample from 23:11:02 to 23:37:50 UTC on 12 August recorded 21.884 accepted transactions per slot and 19.14 slots per Praos block; the report's normal-operation examples, from other periods with EBs certified, show 18.3229 and 30.3082 transactions per slot.
The report does not name the node release for this period. Configuring voting restored sufficient weight and certification resumed. This was an operational observation, not a controlled abstention experiment; the threshold describes that deployment.

2. On the Musashi testnet on 12-13 November 2026, with release w45, one node holding 9.52% of stake was deliberately restarted without its BLS key; nothing else in the configuration changed.
During a full 1-hour transaction-generation session (20:00 to 21:00 UTC) and 43 further minutes of mempool processing, 2 of 223 EBs were certified while Praos blocks continued.
Two normal-configuration runs, the first starting at 22:00 UTC after the abstention run, certified 72 and 69 EBs.
Under abstention, accepted transactions per slot fell to about one third of the normal runs, and the Praos block rate rose by about 6%, which the report suggests may be a statistical artifact.
No instability or other problems beyond reduced throughput were observed.

| Run | Accepted txs | Slots | Txs per slot | Slots per RB | Avg. voting | EBs | Certified EBs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Abstention | 80163 | 6211 | 12.9066 | 24.549 | 75.00% | 223 | 2 |
| Normal, first | 199871 | 4623 | 43.2340 | 25.972 | 77.24% | 159 | 72 |
| Normal, second | 177367 | 4669 | 37.9882 | 25.939 | 76.50% | 156 | 69 |

**Legend:** Abstention: w45 run without the BLS key of the node holding 9.52% of stake; Normal: w45 runs with unchanged configuration; Accepted txs: transactions accepted over the run's block range; Slots: slots in that range; Txs per slot: accepted transactions per slot; Slots per RB: average slots per ranking block; Avg. voting: average voting percentage reported for the range; EBs: EBs produced in the range; Certified EBs: EBs that reached quorum.

**Proposed mitigation.** Adaptive endorsements, introduced in rc-2026w44 and refined in rc-2026w45, reduce the size of the EBs that producers forge when votes miss quorum.
This partial mitigation limits wasted capacity while certification still requires quorum.

**Further attacks and analysis.** Abstention combined with other attacks was not tested; the report expects continued operation only when abstention is not combined with them.
Results from one deliberate abstention run are reported, so repeated runs are needed to tell whether the roughly 6% rise in Praos block rate is real.

**Assessment.** On the Musashi testnet, EB certification nearly stopped while Praos block production continued, both when voting stake fell below the 75% quorum threshold in August and during the deliberate w45 run.
In the w45 run a node with 9.52% of stake sufficed, with normal-configuration voting averaging 76.50% and 77.24%, close to the threshold.
Throughput in that run fell to about one third of the normal-configuration runs, which the report reads as Praos-level performance, and a later normal-configuration run certified EBs again.
No instability was observed, so under these conditions the observed impact is loss of Leios throughput rather than loss of the chain.
The report rates impact Medium because voting disruptions can substantially reduce Leios throughput while Praos block production continues.
It rates effort Medium because suppressing certification requires substantial non-voting stake, with offline or misconfigured pools reducing the stake an attacker needs to control.
The evidence for abstention alone comes from one deliberate run on w45 and an August observation on an unnamed release, with combined attacks and the Praos block-rate change still open.

**Report:** [t10/t10-report.md](t10/t10-report.md)

### T11: Create invalid EB

**Description.** A stake pool that wins ranking block (RB) slots can use a modified node to announce and serve invalid endorser blocks (EBs), potentially lowering throughput or wasting resources during validation.
In the Trojan Horse variant, the EB is well-formed and correctly signed, but a transaction inside it carries a witness that does not authorize the spend.

**Evidence.** In November 2026, the w43 proto-devnet campaign (cardano-node 11.2.0.164, rc-2026w43) covered five variants in 13 fresh runs.
There were three runs each for duplicate manifests (one valid transaction named twice), huge manifests (100,000 entries, about 3.8 MB), oversized manifests (13,889 entries, about 514 KB), and hollow bodies (an empty manifest announced with a false, larger declared size), plus one run for malformed CBOR bodies.
A net-rs pool with 20 % of the stake announced 105 invalid EBs on its own RBs, with three Haskell block producers holding the other 80 %.
The header check rejected EBs announced above the devnet's 100,000-byte size limit before any body fetch, with about 3–5 drops of the attacker's connection per node per EB.
The decoder rejected empty manifests and structurally corrupted bodies, with all 36 node × EB pairs in the six structural corruption sub-phases rejected 1–8 ms after the body request.
A post-decode check rejected all 36 duplicate-manifest EBs at every node offered the body, accounting for 107 of 108 node × EB pairs.
Truncated bodies stalled the fetch, with one EB timing out and four EBs having no recorded outcome before the observation window ended.
No attack EB was validated, voted, or certified; no crash or fatal error occurred; no link between two honest nodes was torn down; and the three honest nodes finished every run on the same tip.

Of the 13 runs, 9 passed, 1 failed and 3 were inconclusive: the pre-harness duplicate run logged no growth samples, one huge run had only 2 EBs reach a node against a gate of 3, and the malformed run's truncate sub-phase stalled.
The only failing verdict came from an oversized run whose chain grew at 0.49 times its baseline rate during a host-load peak.
The dip did not recur in the other two oversized runs, and its cause remains uncertain.
All runs used one host over loopback, with host load of 28–76 from unrelated processes making chain-growth measurements noisy.

The w34 results are historical.
The w34 oversized-vector crash — a stored 13,889-entry manifest overflowing a fixed 13,888-entry vector while being served, stalling the chain — no longer reproduces on w43: the size and item limits now sit in the header check, and the fetch buffers are derived from the message limit rather than a fixed vector.
The huge body that w34 rejected only at the wire-size gate is now rejected at the announcement, before any fetch begins, and the w34 size-mismatch disconnect for a declared-size lie is no longer reached: a hollow body declared above the limit is rejected at the announcement, and one declared below the limit is rejected at decoding because an empty manifest is itself invalid.
The duplicate-manifest experiment, first filed under T24, is reclassified as the T11 duplicate variant, because duplicates inside an EB require producer stake and make the EB itself invalid.

On 27 August 2026, the w34-era committee on the Musashi testnet certified a Trojan Horse EB without validating its transaction, and an unauthorized spend of 1,000 test ADA from an IOG pool's address settled in block #80,676.
The first retest on the Musashi testnet was inconclusive because the transactions never reached the committee.
On 17 September 2026, in one w36 proto-devnet run with a single relay, the committee fetched the EBs, found their transactions invalid during ledger validation and declined to vote.
No attack EB was certified and 0 of 129 unauthorized spends settled.

**Proposed mitigation.** The threat model proposes validation before forwarding and reduced rewards.
In the remaining duplicate-manifest pair, the other two nodes rejected the EB and did not offer its body to the third node.
The campaign did not measure reduced rewards.
The Trojan Horse fix first shipped in prototype-2026w35 on 30 August 2026 and requires the committee to validate an EB's transactions before voting.

**Further attacks and analysis.** Exercise the untested stages: a decodable but cryptographically invalid EB (bad VRF or body signature) and a declared-size lie with a non-empty body below the header limit.
Characterize the malformed-truncate fetch stall and its cost under a sustained flood.
Re-run the boundary variants on a quiet host, run the malformed variant to the campaign's three-run bar, and measure the reconnect churn that announcement-stage rejections cause at higher adversarial stake or EB rates.

**Assessment.** On rc-2026w43, no tested invalid EB was endorsed, no node crashed, the honest nodes agreed on the tip after every run, and the w34 crash did not reproduce.
The report rates impact High because an unauthorized spend settled on the w34-era Musashi testnet and the same flaw could have allowed any UTxO to be spent.
Effort is Medium because the attack requires a stake pool that wins RB slots and a modified node.
The w36 proto-devnet run verified the Trojan Horse fix, which remains unconfirmed on the Musashi testnet and untested on rc-2026w43.
The rc-2026w43 campaign verified the size, item and decode checks.
The cryptographic rejection stage was never reached, the truncate case stalls rather than rejects, sustained-flood resource cost is unmeasured, and the malformed variant has fewer runs than the campaign's own three-run integrity bar requires.

**Report:** [t11/t11-report.md](t11/t11-report.md)

### T12: Create invalid vote

**Description.** Vote admission must check both cryptographic validity and target context, while bounding retained state.
A vote can be invalid in three ways: its target is a block no node knows or an old one, its signature does not decode, or its signature decodes but does not verify.
A vote carries only the hash of the ranking block (RB) that announces an endorser block (EB), the voter id and a BLS signature over that hash, with no slot, epoch or EB hash, so nothing in a vote expires.
A current committee-key holder can sign fresh, arbitrary ranking-block hashes rather than replaying identical votes.
Invalid signatures need only a peer connection, not a committee seat.
Valid votes sent again fall under [T6](#t6-vote-equivocation), and valid votes for competing blocks under [T7](#t7-double-voting).

**Evidence.** The Red Team ran a fabricated-target flood on the w34 prototype in September 2026, then eight fresh proto-devnet runs on release candidates rc-2026w46 and rc-2026w47 between 30 November and 1 December 2026.

#### Fabricated targets on w34

On 3 September 2026, net-rs, holding a committee key, signed votes for fresh random RB hashes at 200 per tick and then at 10,000 per tick for 17 minutes.
Membership and signature checks accepted them despite the unknown targets.
At 200 votes per tick, acquired votes grew from 12 to 129,012 per node, with sampled memory rising from about 160 MB to 310 MB, about 1.2 KB per vote, and no observed reclaim during a 70-second post-test interval.
At 10,000 per tick, memory grew by 4.9–6.8 MB/min per node, about 1 GB per hour over the three nodes.
These observations suggest retained-state growth, but internal collection cardinality was not measured and eventual exhaustion was not demonstrated.
The nodes survived.
Only a restart released the memory.
Stopping the sender alone did not reclaim memory during the measured interval.
This is a semantic-admission and lifecycle finding, not evidence of a bad signature passing verification.

#### Fabricated targets on the release candidates (A2)

The proto-devnet ran three Haskell block producers holding 80 % of the stake, with net-rs as a fourth, forging pool at 20 %.
Arm A2 sent, each second for 15 minutes, 130 votes for random 32-byte hashes that no block has, signed with net-rs's own seat, followed by 100 replayed old honest votes; it ran three times per build.
Each node received about 117,000 fabricated votes per run.
On rc-2026w46 every node acquired every one of them, yet memory grew by 1.6–4.4 MB/min during the attack, against about 9 MB/min expected at w34's 1.2 KB per vote.
Its 128-point vote store evicts the oldest point for each fabricated one, so the replayed old honest votes are counted again, at about 47 % of a core per node, as reported under [T6](#t6-vote-equivocation).
On rc-2026w47 the vote window refused every fabricated vote before unpacking or verifying it, no node acquired any, and median CPU moved by at most 0.6 points.
Its memory grew by 0.7–3.8 MB/min during the attack and kept rising after disarm, so the slope is not tied to the flood; rc-2026w47 runs with no flood drifted by −2.3 to +3.3 MB/min.
Every announcing point was certified in every window.

#### Invalid signatures (A4–A6)

A4, A5 and A6 ran once per build on 1 December 2026, with voter id 65535, which has no committee seat and which no node had seen, so the nodes would not discard the test votes as already known.
A4 and A5 ran for 2 minutes and A6 for 3 minutes.

| Arm | Vote target | Signature | rc-2026w46 | rc-2026w47 |
|---|---|---|---|---|
| A4 | At least 16 blocks old | Garbage | Disconnected, 9–10 drops per node | Kept; 120 received per node, none acquired |
| A5 | One of the newest 4 blocks | Garbage | Disconnected, 10 drops per node | Disconnected, 10 drops per node |
| A6 | One of the newest 4 blocks | Another captured vote's valid signature | Kept; 1,790 received per node, none acquired | Kept; 1,800 received per node, none acquired |

**Legend:** Garbage: 48 bytes of `0xFF` that are not a BLS12-381 curve point.
Disconnected: a node dropped net-rs within 10 s of a test vote and logged a vote error.
Kept: a node received at least 10 test votes and kept the connection.
Acquired: added, and so counted and relayed, by the node.

rc-2026w46 failed to decode the garbage signature in the LeiosNotify codec, before the node traced the receive, and so disconnects at any block age.
On rc-2026w47 the A5 error named voter 65535, so that build reads the signature before, or without, checking the seat; its vote window refused the old A4 votes before reading the signature.
After each drop net-rs reconnected, and its next garbage vote dropped it again.
Across A4–A6 the largest per-node increase in median CPU was 0.6–0.8 % of a core on rc-2026w46 and 0.2–0.8 % on rc-2026w47, and every announcing point was certified in every window.
The classifier first returned inconclusive for A4 and A5 on rc-2026w46 because its error pattern missed the decoder's wording; after the pattern was widened, re-classifying every archive changed only those two verdicts.

**Further attacks and analysis.** The report leaves these open:

- A seat holder signing garbage under its own id; the signature arms used a voter id with no seat, so they do not separate a bad signature from an unknown seat.
- An out-of-range voter id with a valid signature.
- Repeat runs of A4–A6, which rest on one run per build.
- The flood's own cost on rc-2026w46, separated from the replay it enables.
- rc-2026w48, which disconnects a peer that sends old votes.
- A direct measure of vote-store size; retained state was measured by resident memory only, because no Haskell metric exposes it on these builds.

**Assessment.** Impact is Medium because a committee member’s flood on w34 grew each node’s memory by about 1.2 KB per vote with no observed reclaim, and a sustained flood could exhaust memory.
The rc-2026w46 tests verified the first mitigation, introduced in prototype-2026w40a, which limits the vote store to the 128 most recent points.
The rc-2026w47 tests also verified the 8-block vote window.
On rc-2026w47, no tested invalid vote was counted and no test raised a node’s median CPU usage by more than 0.8 % of a core.
The node rejected votes for fabricated or old targets after decoding the vote and before reading the signature.
In the signature tests, a malformed signature on a recent vote disconnected the sender, and votes carrying an incorrect signature were dropped.
Effort is Low because invalid signatures need only a peer connection, not a committee seat.
On rc-2026w46 the 128-point bound removes the memory growth seen on w34, but fabricated points evict honest ones and let replayed old honest votes be counted again, a cost reported under [T6](#t6-vote-equivocation).
Both builds dropped votes carrying a well-formed but incorrect signature from a voter ID with no committee seat, kept the connection open, and showed a per-node CPU increase under 1 % of a core at the tested rates.
The unbounded growth describes the w34 prototype only.
A seat holder signing garbage under its own id, an out-of-range voter id with a valid signature, the flood's own cost on rc-2026w46, and rc-2026w48 remain untested.

**Report:** [t6_t7_t12/t12-report.md](t6_t7_t12/t12-report.md)

### T13: Reference invalid transactions in EB

**Description.** A producer eligible to create an EB can reference transactions whose bodies are fetchable and hash-consistent but malformed, so they pass the availability check without being valid transactions.
Availability and transaction validity require separate checks.
The attack requires a stake pool that wins ranking block (RB) slots and a node modified to serve malformed transaction bodies.

**Evidence.** An earlier 50-node Rust-only net-cluster exercise certified the fabricated EBs at each tested attacker stake (7.2%, 14.4%, and 21.6%), which did not establish Haskell behavior.
In a w34 proto-devnet, a net-rs producer with about 20% of stake announced EBs with eight fabricated transactions each to three Haskell block producers (cardano-node 11.1.0.164) holding about 80%: a byte string appeared where the decoder expected a transaction-body map.
Fetching and certification succeeded, but later decoding on the forging/tracing path raised a fatal error.
A short run certified all three fabricated EBs without a crash; in the subsequent 19-minute run on 2 September 2026, ten fabricated EBs were produced and three were certified.
Two independent local runs crashed the same two of three nodes.
The variable delay to the first crash indicates that reaching the malformed body on the forge/trace path depended on timing.
In one observed eligible child RB, an honest producer omitted the fabricated EB's certificate.

On 3 September 2026 on the Musashi testnet, a net-rs pool with about 19.7% active stake behind a local Haskell relay delivered the bodies and all eight transactions of each of four fabricated EBs to the IOG relay.
The final hop to the committee was inside IOG's network; the case report records IOG SRE confirmation that several committee nodes crashed on the same deserialization path, but raw IOG-node logs are not included.
The attack was then disarmed and the affected nodes restored.
An earlier 27 August attempt did not reach the committee because the producer did not offer the bodies for fetch, not because the committee rejected them.
Neither certification nor a decoder crash establishes successful application of invalid transactions to an honest ledger.
Upstream fix #2272 landed on 17 September 2026; it was not re-verified on w43.

**Proposed mitigation.** First included in prototype-2026w38, fix #2272 makes a node abstain when it cannot read an EB closure.
Release prototype-2026w40 made the Leios decoders strict (#2358).
The malformed-body attack has not been re-run on either release.

**Further attacks and analysis.** Re-run the attack on w43 or a later release to verify fix #2272.
Verify both rejection and process survival with confirmed delivery, including restart conditions; separately verify honest ledger non-application.

**Assessment.** The attack caused committee-node crashes, a liveness impact, on the attacked local w34 nodes and in the September 2026 Musashi exercise, where the crashes rest on operator confirmation.
The report rates impact Medium based on these crashes and effort Medium based on the stake pool and node modification requirements.
The w34 dummy-transaction decoder crash has an identified upstream fix that is not yet re-verified on a current release; regression tests confirming rejection, process survival, and recovery remain outstanding.
The runs do not show invalid transactions reaching an honest ledger, and no claim about the current node version follows.

**Report:** [t13/t13-report.md](t13/t13-report.md)

### T14: Include invalid certificate in RB

**Description.** A producer can include an invalid certificate in a ranking block, forcing honest nodes to validate it.
A pool with block-production stake and modified forging code can attempt this when it wins the right to produce the ranking block directly following the one that announced a certifiable endorser block (EB).
Rejection correctness and verification cost are separate questions.

**Evidence.** Four variants were tested against unmodified w38 Haskell nodes, with one 20%-stake adversary and three honest pools holding 80% collectively.
Each variant had three runs, each with a fresh devnet and fresh transaction inputs.
Between 24 September and 1 October 2026, net-rs acted as the adversary in all 12 proto-devnet runs.
For the delivered blocks, headers passed validation before certificate checks.

| Certificate defect | Delivered blocks | Rejection stage and verdict |
|---|---:|---|
| Signer bitmap one byte too long | 9 | Length check: `MalformedSigners` |
| Only out-of-range signer bits | 4 | Committee-weight check: `InsufficientWeight` |
| Wrong ranking-block hash plus signer-set mismatch | 7 | Aggregate signature check: `InvalidSignature` |
| One-key aggregate claiming all committee seats (T15) | 7 | Aggregate signature check: `InvalidSignature` |

**Legend:** Delivered blocks are distinct forged-certificate blocks recorded in honest-ledger rejection logs, not forge attempts or per-node log counts.
All 27 were rejected; none was adopted.
T15's seven blocks are shared samples, counted once.
One out-of-range-signers run delivered no samples and adds no rejection evidence.
The counts rest on the contemporaneous run record because the node logs were not archived.

The honest pools continued to certify their own EBs throughout the campaign, producing 14–18 certificates and settling 519–966 transactions per run in the wrong-length tests.

The wrong-context variant also mismatched the named signer set; pure message binding was isolated only in a one-member unit test.
Length and weight failures were rejected before aggregate verification; signature failures reached that costlier stage.
This qualitative ordering does not quantify resource impact.

**Further attacks and analysis.** Two cases remain untested: a zero or random aggregate under an honest signer bitmap, and a certificate in a block with no certifiable EB.
Retain evidence of actual honest validation, rather than counting adversary-side forge attempts.
Under repeated delivered invalid certificates, compare CPU use, validation latency, queue growth, honest certification throughput, and recovery against a matched baseline.

**Assessment.** The final assessment rates impact and effort Low and finds no mitigation needed for the tested variants on w38.
The attacker lost each rejected block, and each block required at most one aggregate signature verification per honest node.
Verification cost and effects on honest throughput under repeated attack remain unquantified.

**Report:** [t14/t14-report.md](t14/t14-report.md)

### T15: Forge certificate without quorum

**Description.** The adversary supplied a one-key aggregate while the signer bitmap claimed all four committee seats.
This passed the claimed-weight gate and tested whether the aggregate was bound to the named signers.
A pool with block-production stake and modified forging code can attempt this forgery when it produces the ranking block (RB) that directly extends the RB announcing a certifiable endorser block (EB).

**Evidence.** In the proto-devnet runs on 24–25 September 2026, net-rs held 20 % of the stake and three unmodified Haskell block producers running `cardano-node` w38 held 80 %.
The three fresh runs in [T14](#t14-include-invalid-certificate-in-rb) delivered two, three, and two blocks respectively; all seven reached signature verification and were rejected with `InvalidSignature`, with none adopted.
All three honest nodes checked each aggregate against the public keys of the four named seats and continued certifying their own EBs.
The counts come from the contemporaneous run record because the node logs were not archived.

**Further attacks and analysis.** Retain this as an interoperability regression for signer-set binding and repeat it when committee or certificate encoding changes.

**Assessment.** The tested one-key/full-committee forgery was rejected.
Each attempt cost the honest nodes one aggregate verification and the attacker its own block.
The report rates impact and effort Low and finds no mitigation necessary on w38.
This is an implementation check, not a proof of BLS cryptographic security or a test of stolen quorum keys.

**Report:** [t15/t15-report.md](t15/t15-report.md)

### T16: Omit targeted transactions from RB and EB

**Description.** A producer can delay selected transactions by omitting them.
The model expects honest mempool persistence and distributed production to limit censorship, but even temporary delay can affect time-sensitive transactions.

**Further attacks and analysis.** Define the intended censorship duration, adversarial stake, and workload, including deadline-sensitive transactions, before selecting an experiment.

**Assessment.** Scope, feasibility, and risk remain to be assessed.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T17: Reorder transactions in EB

**Description.** Reordering a fixed set of compatible, signed UTXO transactions within an endorser block preserves their economic outputs, provided the ordering remains valid.
Any block producer can reorder transactions within an EB.

**Evidence.** The analysis identified no independent value-extraction mechanism through transaction reordering alone.

**Further attacks and analysis.** Scenarios that require inserting or replacing transactions fall under [T18](#t18-insert-or-replace-transactions-in-eb).

**Assessment.** The final assessment rates impact and effort as Low for valid reordering of a fixed set of compatible, signed transactions.
No mitigation is needed because valid reordering preserves their economic outputs.

**Report:** [t17/t17-report.md](t17/t17-report.md)

### T18: Insert or replace transactions in EB

**Description.** An EB producer can insert its private transaction before a selected user's transaction or replace selected transactions.
Such control may create MEV when application economics make the transaction order valuable.
The attacker needs only a leader slot in which it produces an EB; the report rates the mechanism as executable by any block producer.

**Evidence.** On 27 November 2026, in one fresh local four-pool proto-devnet run with Leios w43 Haskell binaries and 20% Piranha stake, Piranha changed its ordinary EB candidate from victim transaction `V` alone to attacker transaction `A` followed by `V`.
A Haskell child ranking block certified the EB.
Haskell node1 adopted the announcing and certifying ranking blocks and one later block, captured `A` before `V` in the EB, and found both transaction outputs in its ledger.
The saved evidence establishes insertion and certified EB order for this run.
The transactions were self-transfers, so it does not establish financial gain or loss, which is outside the report's scope.
Only node1's chain was captured, with one later block; adoption by the other Haskell nodes and longer-term finality were not measured, the verifier did not independently check the certificate signature, and no separate unmodified control run was made.

**Further attacks and analysis.** Replacement of a selected transaction was not exercised.
The workflow accepts testnet inputs, but only a local proto-devnet run is reported.
Attacker gain and victim loss under an application where transaction order carries value remain unmeasured.

**Assessment.** The report is final: in one local proto-devnet run on w43, an EB producer inserted a private transaction ahead of a chosen victim transaction, and the EB was certified and both transactions applied.
Impact is rated Low because this is classical MEV and the financial effect is unquantified; Effort is rated Low because any block producer can execute the simple mechanism.
The report concludes that no protocol mitigation is needed because protection against insertion belongs at the application layer.
Estimating financial loss is outside the scope of this mechanism test; replacement and testnet behavior remain untested.

**Report:** [t18/t18-report.md](t18/t18-report.md)

### T19: Omit available EB certificate and fill RB with own transactions

**Description.** When an eligible ranking-block (RB) producer has an available certificate for an honest endorser block (EB), it can omit the certificate and put its own transaction directly in the RB.
This can place the producer's transaction before a transaction in the EB.
The EB transaction need not be lost; its later application can still create an opportunity for MEV.
Any block producer can do this; the threat model credits the pool for RB production and assigns no direct performance penalty for omitting a certificate.

**Evidence.** On 26 November 2026, an omission run and a control run each used a fresh four-pool local proto-devnet with two signed self-transfers: a chosen attacker transaction `A` and a chosen victim transaction `V`.
In each run, an honest EB announced by a Haskell node contained `V` as the last of eight transactions, and the recorded voting stake was 90 trillion against a threshold of 67.5 trillion.
Piranha, holding 20% of the stake, assembled and self-verified a certificate candidate for that EB before forging the immediate child RB.
In the omission run, it omitted the certificate and put its chosen attacker transaction `A` directly in the RB.
All three Haskell nodes adopted that RB and the next RB, which included the same `V`.
Their observed order was `A` before `V`, with eleven later RBs after `V` in the saved attack run.
In the control run, Piranha included the certificate in its child RB 12, which applied `V` from the EB.
The logs do not show whether `A` was in Piranha's pool when RB 12 was built, and `A` reached the chain in RB 22 only after being rebroadcast, so the runs are not a fully matched comparison.
The saved evidence relies on Piranha's recorded result for the certificate signature rather than verifying it independently.

**Proposed mitigation.** The threat model proposes allowing an RB to carry transactions alongside an EB certificate and counting certification toward pool performance.
No release implements either proposal, and mitigation remains open.

**Further attacks and analysis.** Measure attacker profit and victim loss with transactions whose order carries value.
Measure the effect of omission on throughput, fees and pool incentives, including the defensive omission the threat model describes.
Repeat the control with `A` confirmed in Piranha's pool when the certificate-bearing RB is built.
Only a local proto-devnet was tested; on a live network, omission alone would not reveal whether the producer received enough votes in time.

**Assessment.** Final and positive for the tested local ordering mechanism.
With 20% of the local stake, an RB producer holding a self-verified certificate candidate placed its own transaction ahead of the victim's, and all three Haskell nodes adopted that order.
Impact is rated low because this is classical MEV inherent to Leios: the victim transaction was delayed to the next RB, and the observed ordering does not establish permanent transaction loss or a consensus-safety failure.
Effort is rated low because any block producer can execute this simple mechanism.
The self-transfer transactions do not establish financial gain or loss.
Throughput and fee costs, omission incentives, and behavior outside the local proto-devnet remain unmeasured, and the control run is not a fully matched comparison.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/18249e72f76b576281f42439855cbb062a682546/docs/threat-model.md#value-extraction-mev).

**Report:** [t19/t19-report.md](t19/t19-report.md)

### T20: Withhold announced EB or endorsed transactions

**Description.** Withholding transaction bodies can leave voters unable to validate an announced EB before the voting deadline.
Adversarial stake-holding nodes stop serving transactions through tx-submission and, in stronger variants, Leios Fetch, aiming to stop EB certification and degrade throughput.

**Evidence.** In July–August 2026, ledger-less Piranha (net-rs) emulated clusters with random topology, diameter 4, emulated delays of 10–300 ms, and uniform stake ran 10-minute normal, adversarial, and normal phases.
Adversarial nodes blocked transaction submission and, in some variants, Leios Fetch.
At 1 tps per node (30 tps network-wide), 20% adversarial stake cancelling tx-submission reduced certified transactions from 40–60 to 35–50 per slot, a 12–16% loss, mostly through smaller blocks.
Also cancelling Leios Fetch caused a larger drop with stall episodes, partly because adversarial producers created EBs with new transactions no other node knew.
Because these runs showed no substantial degradation, the attack was combined with a [T27](#t27-mempool-partitioning-via-network-control) tx-flood to shift transaction diffusion from tx-submission onto Leios Fetch.
A node that requested transactions only once could miss bodies that its peer acquired later.
Retrying once per slot within the configured fetch window allowed those later bodies to arrive.
A 20-node, diameter-four comparison with 20% adversarial stake offered 80 transactions/s with link delays up to 300 ms.
With one fetch wave, throughput peaked at 60 tps and production degraded 1.5 times, with episodes of stalled EB certification, an effect larger than the 20% stake share.
With per-slot fetch waves, throughput peaked at 70 tps in separate spikes and still slowly degraded.
Repeated fetching improved observed performance, but near saturation the attack's effect was difficult to separate from ordinary degradation.
No experiment used Haskell nodes, and only high-level metrics were measured: EB voting rate, certification rate, and throughput.

**Proposed mitigation.** The report concludes that properly implementing and tuning Leios Fetch, as with multi-wave fetching, mitigates the combined attack.
It also proposes improving error recovery, detecting and avoiding poorly responding nodes, rotating nodes to distribute load across the network, and avoiding stake concentration that makes a node easy to isolate.

**Further attacks and analysis.** Repeat the attack with Haskell nodes on the Musashi testnet or a similar network to rule out implementation-specific behavior and bugs.
Measure the effect on lower-level protocol and security metrics, which this study did not examine.

**Assessment.** In ledger-less Piranha (net-rs) emulation with 20% adversarial stake, withholding alone degraded certified throughput by less than the adversarial stake share.
Only combined with a T27 tx-flood near saturation did it disrupt EB certification, and multi-wave Leios Fetch reduced that effect to a level not clearly distinguishable from ordinary degradation.
The report argues that the tested network favored the attacker and that real-network topology and protections such as connection management and node reliability ranking can only weaken the attack; this is inference, not measurement.
The first mitigation, in prototype-2026w35, fetches EBs more aggressively and prioritizes them by certification window.
From rc-2026w41, a node fetches an EB only for an election it saw or a certificate it verified, and it neither relays nor votes for an announcement with the wrong EB size.
The mitigation needs retesting because the Rust emulation did not exercise either release.
Haskell-node behavior, Musashi testnet confirmation, and lower-level metrics remain open.
The report rates Impact as Low because the experiments showed no reliable network disruption.
It rates Effort as Medium because the attack requires malicious nodes and enough stake and equipment to operate the required block-producing nodes on the network.

**Report:** [t20/t20-report.md](t20/t20-report.md)

### T21: Selectively withhold data from voting committee

**Description.** Controlling delivery to selected voters can prevent certification without withholding data from everyone.
The adversary prevents or delays diffusion of EB transaction data to disrupt certification and degrade throughput.
The Red Team studied [T20](#t20-withhold-announced-eb-or-endorsed-transactions) withholding and two [T27](#t27-mempool-partitioning-via-network-control) attack vectors, network partitioning and transaction flooding.
The report states that an exact implementation needs extensive control over topology and node connections, and that the Red Team knows no instrument for this in a real network, although one cannot be excluded.
[T9](#t9-decline-to-create-eb) and [T24](#t24-submit-duplicate-transactions) also disrupt certification but do not use data withholding and do not formally correspond to this threat.

**Evidence.** From July to November 2026 the Red Team measured vote percentage and throughput under each vector; low-level characteristics such as vote and EB delays were not specifically measured.
The report gives no node release, adversarial stake or number of runs for these experiments.

| Vector | Mechanism | Environment | Result |
| --- | --- | --- | --- |
| [T20](#t20-withhold-announced-eb-or-endorsed-transactions) | Adversarial EB and transaction relaying | Controlled environment | Withholding alone degraded performance by less than the attacking nodes' stake share |
| [T27](#t27-mempool-partitioning-via-network-control) | Network partitioning | Simulation | Isolating a region temporarily stalled EB certification |
| [T27](#t27-mempool-partitioning-via-network-control) | Transaction flood fragments mempools, so a validating node may lack data to vote | Musashi testnet | Non-voted EBs rose from 4-7% to 22-26%; average vote fell by 1-5% |

**Legend:** EB: endorser block. Vector: the threat whose attack is used to implement T21.

The report expects peer rotation and peer discovery in the full-scale Cardano network to make T20 harder than in the controlled environment; this was not tested.
It cites the T20 report as showing that T20 combined with a transaction flood may succeed.
On the Musashi testnet the flood did not make the network unstable by itself; the report infers it matters in a combined attack, for example with 10-20% of committee members switched off or misconfigured.

**Proposed mitigation.** The report proposes general measures:

- Fix existing and new attack vectors as soon as they appear.
- Apply mitigations proposed by other teams: better control over EB distribution, egress scheduling, and `L_diff` parameter sizing.
- Use anti-DDoS instruments and protocols, such as connection limits, against flood attacks.
- Spread stake over more nodes with less stake per node, against DDoS and eclipse attacks.
- Use effective node rotation and larger network connectivity parameters, against eclipse attacks and adversarial network control.
- Motivate all nodes with stake to participate in block production and Leios voting, since passive nodes give leverage to smaller-scale attacks.

**Further attacks and analysis.** Vote and EB delays were not measured, so their link to the observed certification and throughput effects is open.
The combined attack of a transaction flood with 10-20% of committee members switched off or misconfigured was not measured in this report.
Partitioning evidence comes from simulation only.
Targeted withholding from selected voters, as the threat is formulated, remains untested for lack of an instrument to control topology in a real network.

**Assessment.** Under the tested conditions, withholding alone did not produce a disproportionate effect: degradation stayed below the attackers' stake share.
Certification was disrupted through other vectors: temporarily by partitioning in simulation, and by transaction flooding on the Musashi testnet, where the flood alone did not make the network unstable.
The report concludes that T27, and to some extent T9 and T24, can imitate targeted withholding.
Targeted withholding, flooding with reduced committee participation, and low-level delays remain open.
The report rates Impact as Medium and Effort as High based on T27, the most advanced attack vector it assessed.
The first mitigation release was prototype-2026w35, and rc-2026w44 added egress scheduling.
The T20 and T27 mitigations and egress scheduling still need retesting against T21.

**Report:** [t21/t21-report.md](t21/t21-report.md)

### T22: Selectively withhold data from most honest nodes

**Description.** The adversary supplies enough voters to obtain a certificate while delaying data to other honest nodes, potentially delaying ranking-chain processing.
The attack can cause an honest node to fork from an earlier block because the node cannot validate the ranking block (RB) carrying a certificate until it has the certified endorser block (EB) and all its transactions.
It depends on network position and control of the receivers' alternate paths; merely withholding from everyone would instead exercise certification denial.

**Evidence.** In a fully controlled Piranha emulation, nodes accepted only 78% of incoming EBs and never downloaded the EBs they skipped.
Forks appeared 10-20 blocks after filtering began.
The report estimates that if the excluded nodes held 22% of total stake, the stake needed to take over Praos would fall to 39%.

The July–November 2026 assessment used voting statistics, block production, and transaction throughput, leaving vote and EB diffusion delays unmeasured.
[T20](#t20-withhold-announced-eb-or-endorsed-transactions) withholding, including withholding combined with a transaction flood, and [T24](#t24-submit-duplicate-transactions) duplicate-transaction flooding showed no disruption to Praos block production in the reported tests.
[T27](#t27-mempool-partitioning-via-network-control) simulations likewise showed no such disruption under regional isolation or transaction flooding aimed at partitioning mempools.
For combined [T9](#t9-decline-to-create-eb) and [T19](#t19-omit-available-eb-certificate-and-fill-rb-with-own-transactions), the finding that Praos block production would continue rests on theoretical analysis alone.

**Proposed mitigation.** rc-2026w44 introduced experimental egress scheduling across peers, which requires retesting.
The report also proposes improving EB distribution, sizing the diffusion allowance, limiting connections during floods, spreading stake across more nodes, and improving peer rotation and connectivity.

**Further attacks and analysis.** Measure certified-data arrival at non-voting honest nodes under adverse topology and realistic bandwidth.
Validate the diffusion allowance against worst-case origins, not only average propagation, and distinguish occasional delays from persistent violations of Praos assumptions.
Extend research on combined T9 and T19 withholding and on T20, and measure the distributions of block and transaction arrival delays.

**Assessment.** Receiver-side filtering caused forks in emulation, but the Red Team knew of no way to impose that filtering on a real network and no attack that demonstrated Praos disruption on rc44.
Impact is High because excluding honest stake can compromise Praos security, and effort is High because the attack requires substantial stake and extensive computing power.

**Report:** [t22/t22-report.md](t22/t22-report.md)

### T23: Withhold then release large number of EBs

**Description.** A producer can accumulate EBs and release them together to compete with fresh traffic for bandwidth and processing.
The producer also withholds the associated transaction closures, and the number of EBs it can accumulate depends on its stake and how long it withholds them.
Leios requires nodes to fetch a correctly announced EB even when it arrives too late to vote on.

**Evidence.** On 4 September 2026 a net-rs pool with 20 % of the stake released two batches of its own EBs on a local proto-devnet with three w34 Haskell committee nodes, each batch in one tick.
In the first run the pool accumulated 20 EBs over about 29 minutes, and the committee logged 15 EB acquisitions with their transactions in the release window.
In the second run the pool accumulated 100 EBs over about 3.7 hours and released them with up to 3.6 hours of staleness and a 150 ms delay on every inter-node link.
All 100 identifiers appeared in the inspected honest node's log, but none appeared in its certificate log; the 20 certificates in the release window concerned fresh EBs.
Announcements/offers arrived at roughly 16–20 per minute, and chain growth continued.
In both runs fresh certification continued at its normal rate, voters logged no missing transactions, and resource samples showed no CPU spike or change in memory trend.
The figures come from the contemporaneous run record because the node logs were not archived.
There was no bandwidth cap, so this was a paced acquisition test rather than demonstrated bandwidth saturation.
Receiving stale EBs does not by itself establish the absence of traffic prioritization.

**Proposed mitigation.** The threat model calls for serving Praos traffic before Leios traffic and fresh Leios traffic before stale traffic.
Neither burst exercised this ordering, and the mitigation remains open.

**Further attacks and analysis.** Test bandwidth-constrained links and repeated releases, measure fresh-EB delivery and Praos ranking-block propagation latency at finer resolution under congestion, and verify traffic prioritization explicitly.
Delay alone does not reproduce bandwidth congestion.
The largest burst fell short of the threat model's example of about 720 EBs accumulated over 12 hours with a third of the stake.
The runs did not measure ranking block propagation latency, and the run record gives neither EB sizes nor bytes fetched.
Sampling about once a minute could have missed brief contention.

**Assessment.** The final report rates impact Low on uncongested links and effort Medium given the stake and time needed to accumulate a burst.
No harm was measured at this scale, and no released EB was certified in the inspected log.
Protection under sustained congestion remains unverified.

**Report:** [t23/t23-report.md](t23/t23-report.md)

### T24: Submit duplicate transactions

**Description.** A client can submit the same valid signed transaction repeatedly through normal submission mechanisms to waste bandwidth and processing.
The threat model names no submission path, so both client paths to a Haskell node were tested: node-to-node TxSubmission, which is pull-based (the receiver asks for identifiers, then requests only bodies it does not already hold), and local submission, the interface used by wallets and HTTP submission services.
Duplicates inside an endorser block (EB) are assessed under [T11](#t11-create-invalid-eb).

A special variant of the attack repeats pool BLS key re-registrations, which are cheap because the same keys are resubmitted, but heavy to validate if BLS processing is implemented unoptimally; it is inspired by the [re-registration attack](https://github.com/IntersectMBO/cardano-ledger/issues/6242) cardano-ledger issue.
The BLS re-registration variant requires one registered pool.

**Evidence.** Three fresh proto-devnet runs (23 November 2026, w43 Haskell nodes running cardano-node 11.2.0.164) produced identical verdicts, with attacker-side and receiver-side evidence recorded for every vector.
Only repeats made while the transaction was in flight or in the receiver's mempool were counted.
On the node-to-node path, the receiver fetched and validated the transaction once when its identifier was announced 20 times on one connection or offered once on each of three concurrent connections.
On the single connection, repeat announcements cost the receiver 43 bytes each.
On the local path, every resubmission went through ledger validation and was rejected because the first copy had already spent the inputs.
Each duplicate carried the full 239-byte signed transaction and cost about 0.15 ms to reject, with no amplification over admitting a valid transaction of the same size.
In every vector, downstream peers fetched the transaction once each, and no duplicate caused a further downstream fetch.
The node-to-node senders had zero stake and were configured as the receiver's local roots, a privileged position.
The unprivileged node-to-node case, repeats within a single reply, remote HTTP submission services, and sustained volume were not measured.

In the 29 November 2026 Musashi testnet run, ten Piranha nodes submitted 600 re-registrations each, for 6,000 transactions in total.
Compared with the pre-test baseline, accepted transactions per slot fell from 57.7486 to 24.9741 on average, and the share of EBs counted as receiving no votes rose from 5.68% to 24.44%, a pattern similar to the [T27](#t27-mempool-partitioning-via-network-control) transaction flood.
The report counted an EB as receiving no votes if it lacked a certificate and its next ranking block (RB) came at least 14 slots later.
After the run, accepted transactions averaged 42.6457 per slot, and 5.97% of EBs were counted as receiving no votes.
The transactions were identical, including the BLS keys, except for their funding UTxO, and were sent over node-to-node TxSubmission; submission ran from 21:08:29 to 21:08:50 UTC, and all were processed by 21:29:00.
Each re-registration cost 0.202 ada, totaling 1,212 ada for the 6,000 transactions.

**Proposed mitigation.** The planned protocol update that optimizes BLS signature processing by moving it to the mempool stage is considered essential for network stability.

**Further attacks and analysis.** Repeat the measurement from an unprivileged network position and against remote submission services, and test same-reply repeats and sustained volume.
The Musashi run measured network-level impact.
The processor cost attributable specifically to BLS signature verification remains unmeasured.
Measure whether distinct BLS signatures per re-registration increase node processing load.
Check protocol updates, including the BLS optimization, against this and similar attacks, since the attack has big adaptation potential.

**Assessment.** Final for the tested conditions.
In proto-devnet, node-to-node deduplication limited repeated fetches and validation, and local resubmission caused bounded validation work without amplification.
In rc-2026w44, the node rejects a transaction-submission reply that lists the same transaction twice, and an experimental change reduces how often it polls most peers for inbound transactions.
This first mitigation is partial because neither change covers computation-heavy BLS re-registrations.
In the Musashi testnet run, repeated BLS key re-registrations reduced transaction throughput and increased the share of EBs counted as receiving no votes.
The network remained stable during the run.
The report rates impact as Medium based on the Musashi results and effort as Low given the single registered pool and the measured re-registration cost.
Identical transactions alone would rate Low impact because each duplicate cost at most one bounded validation.
The unprivileged node-to-node path, remote submission services, and a re-registration variant with distinct BLS signatures per transaction remain open.

**Report:** [t24/t24-report.md](t24/t24-report.md)

### T25: Submit invalid transactions

**Description.** Invalid submissions test validation before propagation and the cost of rejection.
Random malformed bytes may stop at decoding; decodable but invalid transactions are needed to exercise later validation stages.
The tooling distinguishes these cases, but their rejection costs have not been isolated in a Haskell experiment.
Ledger-less Rust clusters emulate validation and cannot establish rejection before propagation.
The EB-carried malformed-data findings in [T13](#t13-reference-invalid-transactions-in-eb) exercise a different path from transaction submission.

**Further attacks and analysis.** Isolate invalid submissions, verify which validation path rejects them, and compare propagation and resource cost against a matched honest load.

**Assessment.** Preliminary.
Rejection before propagation and its resource cost require isolated real-node validation.

### T26: Submit conflicting transactions

**Description.** When different transactions spend the same input, nodes may spend resources processing alternatives before one settles.
The attack requires ordinary signed transactions and no stake, and only the winning transaction for each input pays a fee.
A geographically spread flood could fragment mempools if different producers hold different variants.
Because conflicting transactions cancel each other in the mempool, the attack is also expected to be less severe than the [T27](#t27-mempool-partitioning-via-network-control) transaction flood.

**Evidence.** One Musashi testnet run on 29 November 2026 used ten Piranha nodes to submit ten magazines of 1,000 transactions spending the same 1,000 UTXOs while the background transaction generator was running.
The report does not name the node release or the adversarial stake.
Submission ran from 04:15:04 to 04:15:24 UTC, and all winners settled before 04:19 UTC.
Of the 1,000 UTXOs, 990 were spent by the transaction from the first magazine, 9 by the fourth and 1 by the seventh.
No UTXO was left undecided, no multi-win anomaly occurred, no conflicting transactions were committed and no UTXOs were lost.
Accepted transactions per slot, including background load, were 25.0 before the attack, 76.6 during it and 38.4 after it.
Endorser block (EB) certification was 11 of 34 before, 4 of 8 during and 6 of 14 after the attack.
Mean recorded voting percentages among certified EBs were 81.3 % before, 64.3 % during and 84.3 % after, with a percentage recorded for only three of the four certified EBs during the attack.
The share of EBs left uncertified with at least 14 slots to the next ranking block (RB) was 11.8 % before, 0 % during and 21.4 % after the attack.

The report estimates that the 1,000 winners could fit in about 15 full RB bodies even without Leios certification.
Fees were about a tenth of those for an equal-volume flood of independent transactions such as T27's.

**Further attacks and analysis.** A larger, sustained and geographically spread flood and a direct comparison with the [T27](#t27-mempool-partitioning-via-network-control) flood on the release build remain untested.
The volume at which both floods have the same impact per ADA remains unknown.
The run left per-node rejection costs and mempool fragmentation unmeasured.
The Linear Leios simulator run reported under [T27](#t27-mempool-partitioning-via-network-control) resumed endorsements after a partition with 10 % conflicting transactions, leaving which variants finalized unresolved.

**Assessment.** In the single Musashi testnet run on 29 November 2026, exactly one transaction per UTXO settled, with no measurable degradation in certification or transaction inclusion.
The samples were too small to distinguish changes in voting percentages or the share of uncertified EBs from normal testnet variation.
Whether a larger or longer conflicting flood degrades voting or throughput, and how its cost-to-impact ratio compares with T27, remains open.
The threat model identifies the Linear Leios design as the safeguard that prevents conflicting spends from reaching permanent storage.
The report rates both Impact and Effort as Low.
It concludes that no additional mitigation is needed.

**Report:** [t26/t26-report.md](t26/t26-report.md)

### T27: Mempool partitioning via network control

**Description.** Two mechanisms of mempool partitioning were tested: 1.
Physical network connection control: separating transaction pools and voting participants, preventing timely quorum and delaying transaction inclusion.
2.
Mempool fragmentation via transaction flood: the nodes stay connected, but filling different nodes' mempools with disjoint transaction sets is intended to produce a fragmentation effect.
In the tested scenarios the partition attacker only changed network connectivity, blocking all traffic across a regional boundary, while the flood used two unstaked relays submitting valid, signed transactions and spending only transaction fees.

**Evidence.** The final report (19 November 2026) consolidates the studies; its measurements and qualifications supersede stronger interpretations in the earlier preliminary and per-run reports.

The evidence for the mechanisms was collected using two different experimentation approaches, and they are separately described here.

#### Physical network connection control.

A June 2026 study in the Rust Linear Leios simulator modeled physical network separation, using the variant in which EBs reference transactions that voters must obtain separately.
The primary simulation used 2,685 nodes, seed 0, a conflict-free 120 kB/s workload, and a complete bidirectional partition — 1,052 European nodes isolated from the other 1,633, cutting 84,746 directed edges — during slots 300–700 of a 1,500-slot run.
Neither side held the configured 75% voting-stake threshold, so endorsements stalled: the count of blocks carrying endorsements froze between slots 360 and 720 while the unpartitioned baseline added seven, and endorsed transaction references held at 18,402 until counters resumed after reconnection.
Final results were a 97.58% block-inclusion proxy against 97.71% without the partition (the proxy is not an independently verified count of unique finalized transactions); 17 of 64 endorser blocks below the vote threshold against 6 of 64 at baseline; whole-run mean transaction-to-block time of 214.6 seconds against 84.1; and final mean pending-transaction age of 68.5 seconds against 16.5.
Sampled mean pending age peaked at 427.1 seconds, and the sampled mempool returned near baseline about 680 seconds after reconnection.
The similar endpoints conceal substantial delay: the whole-run latency average includes partition-delayed transactions and does not isolate post-recovery arrivals, so persistent slowdown for new transactions after recovery was not established.

A higher-load run at 150 kB/s, isolated during slots 300–500, also drained its backlog after reconnection (97.65% block-inclusion proxy), but without a matching unpartitioned run at that load, capacity limits cannot be separated from partition effects.
An earlier partial cut of direct Europe–North America links recorded a temporary voting drop and recovery, but no raw log is retained.
A conflicting-transaction run (10% conflict probability, partition during seconds 300–900) resumed endorsements after reconnection, with 22 of 64 EBs below quorum and a final mean pending age of 539.2 seconds.
Its counters do not establish which conflicting transactions reached the ledger, and the longer partition prevents separating conflict effects from partition duration.
Earlier non-recovery observations were attributed to an unimplemented simulator transaction-fetch path, not a demonstrated protocol failure; the obsolete reports were removed and the retained runs use the corrected path.
These findings remain limited to one seed and topology, partition windows of 200–600 seconds, and a simulator fetch path not compared with the live node's implementation.

#### Mempool fragmentation via transaction flood.

Three floods ran on the Musashi testnet with Haskell Leios prototype w32 on 20 August 2026, two of them alongside background transaction generation.
Two geographically separated relays submitted prepared batches of valid transactions, approximately 4,000 per source in the second background-load run, while the network stayed physically connected.
The hypothesis was that full mempools holding different transactions at different nodes would leave voters without the transactions an EB references, unable to fetch them in time to validate the EB and vote.
Voting committee participation was approximately 75–77% during planning, close to the 75% certification threshold.

| Run | Phase | Certified / total EBs | Uncertified, ≥14-slot gap | Mean certified vote | Transactions/slot |
| --- | --- | ---: | ---: | ---: | ---: |
| First, background load | Before flood | 11 / 24 | 1 / 24 (4.17%) | 84.18% | 24.3630 |
| First, background load | During flood | 3 / 9 | 2 / 9 (22.22%) | 83.00% | 33.0936 |
| First, background load | After flood | 9 / 16 | 2 / 16 (12.50%) | 83.78% | 27.0852 |
| Second, background load | Before flood | 11 / 14 | 1 / 14 (7.14%) | 85.09% | 29.8012 |
| Second, background load | During flood | 5 / 15 | 4 / 15 (26.67%) | 80.20% | 24.0736 |
| Second, background load | First 15 blocks after | 3 / 15 | 7 / 15 (46.67%) | 80.00% | 37.3773 |
| Second, background load | Later | 11 / 21 | 2 / 21 (9.52%) | 82.91% | 31.2688 |

**Legend:** EB = endorser block. Uncertified, ≥14-slot gap = uncertified EBs whose next ranking block came at least 14 slots later, divided by all EBs in the phase; it does not identify the cause of non-certification. Mean certified vote = average voting percentage of certified EBs only. Transactions/slot = accepted transactions, flood and background traffic combined, per elapsed slot.

The certified share of EBs fell from 45.8% to 33.3% in the first background-load run and from 78.6% to 33.3% in the second, and mean certified vote fell by 1.18 and 4.89 percentage points.
Throughput rose during the first flood, but its 3 minutes 55 seconds window held only three certified EBs, so the figure is sensitive to individual blocks; it fell during the second flood and rose afterward, consistent with delayed inclusion followed by backlog processing.
The run without background load showed no comparable pattern (12.50% timing-filtered uncertified share during the flood, 18.18% after), and its export has no before-flood interval.
Praos ranking blocks continued to include transactions during flooding, and some EBs were certified in every flood window.
Certification partially recovered later, but in both background-load runs later mean certified votes stayed below before-flood values and timing-filtered uncertified shares stayed higher.
The samples are small, and ordinary load, ranking-block timing and other live-network conditions were not isolated.

The attack was specifically modeled to achieve mempool partition effect, and mempool fragmentation explanation seems plausible; however, no direct measurements on nodes' mempools were performed to confirm this hypothesis.

**Proposed mitigation.** The first mitigation, in prototype-2026w35, prioritized EB fetching by certification window and added a transaction cache.
rc-2026w43 added local copies of transactions a node already holds, and rc-2026w44 added adaptive endorsements and egress scheduling.
The Musashi floods ran only on w32, so the mitigation needs retesting.

**Further attacks and analysis.** Validate worst-case diffusion timing and recovery on real implementations.
Extend simulation across seeds, topologies, and recurrent or selective partitions; isolate transaction-load effects with controlled comparisons.
Record per-input finalized spends to directly check the inferred single-spend behavior.
Repeat transaction flooding on later releases with more sources, longer floods and direct mempool measurements, to test the fragmentation hypothesis, sustained impact and the throughput effect.
Evaluate combinations with other attacks.

**Assessment.** Final report for the experimentation.
In the simulator, complete regional isolation temporarily stalled certification and caused substantial transaction delay, with backlog drain after reconnection in the tested conflict-free runs; the conflicting-transaction run resumed endorsements without independently proving double-spend safety.
On the Musashi testnet with w32, transaction flooding under background load partially reduced EB certification while Praos inclusion continued and certification partially recovered.
Real-implementation partition validation, sustained or repeated isolation, and mitigation effectiveness remain open.
Direct confirmation for mempool fragmentation via transaction flood hypothesis was not obtained yet.
Impact is rated medium because the attack can block Leios, and effort high because it requires a large amount of resources to plan and execute.

**Report:** [t27/t27-report.md](t27/t27-report.md)

### T28: Honeypot contract creating transaction races

**Assessment.** Out of scope.
Generic conflicting-transaction tests do not establish the economics or resource impact of such a contract.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T29: Exploit implementation differences between node versions

**Assessment.** Out of scope.
No cross-version safety conclusion is made by this report.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T30: Coordinate governance attacks to prevent hard fork

**Description.** Adversarial parties may perform network interference actions, allowing them to disrupt hard fork voting, ratification or enaction.
The goal is to cancel the hard fork or to split the network between nodes that follow it and nodes that ignore it.
The report places the organizational side (information campaigns, competing releases, malicious but formally correct governance actions) outside Red Team scope and analyzes only the voting process and hard fork mechanics.
Votes are Praos transactions, and the report assesses that disrupting a large portion of the network would require stake, equipment, and advanced public relations effort.
The report specifies no stake threshold or key requirement for the attacker.

**Evidence.** The final report (ver. 1.1, 2 December 2026) describes protocol analysis from July–August 2026.
Experiments were deferred because the hard fork software was incomplete.

Protocol analysis shows that, beyond general Praos vulnerabilities, a specific disruption exists because hard fork voting is time-limited: `govActionLifetime` is 6 epochs, or 30 days, on Mainnet as of 2026.11.10.
Ratification needs 2/3 of the Constitutional Committee, 0.6 of DReps and 0.51 of SPOs under the same Mainnet parameters.

So, if a party votes close to the deadline, possible interference to the voting process (eclipse attacks, forks) may delay its vote and include it into later-than-the-deadline block.
The report reasons that a disruption that creates competing branches cannot span the whole voting window without manual intervention, since branches longer than K=2160 blocks (about 720 minutes of normal operation) need a manual merge.
The report notes that such intervention can lose votes.
Vote blocking can only remove support, because a missing vote counts as No, so the report reasons that an SPO who agrees with the hard fork would generally have no interest in blocking votes.
The analysis lists further untested failure points:

- **Vote computation:** nodes running un-updated software, latent bugs in rarely exercised hard fork code, alternative nodes (Amaru, Dingo) counting votes differently, and adversarial nodes.
- **Enactment:** A hard fork that depends on another hard fork must wait for that fork to be enacted and is rejected if that fork is rejected.
  Enactment ordering can delay a hard fork when proposals are enacted at the same moment, and a motion of no confidence can cancel it.
  The report treats these outcomes as decisions by network owners, outside Red Team analysis.
- **Network split:** Governance action computation depends only on the blockchain, and the report expects that in most cases forks either merge automatically before enactment or prompt manual intervention, given K=2160 and a minimum delay of 1 epoch between ratification and enactment.
  The report expects no persistent fork at enactment if nodes run compatible, properly configured versions and no manual intervention occurred.
  Software bugs, version incompatibility and non-deterministic cardano-node behavior remain possible.

**Proposed mitigation.** Vote early, so that possible Praos attacks on votes could be timely countered.
Perform hard fork testing and rehearsals when cardano-node release and alternative nodes releases are finalized.
Check manually that votes reached the blockchain, give cast votes special attention after any manual intervention, and check for unresolved forks before ratification computation starts (1/3 of epoch length).
Inform parties to update in time and use telemetry, for example based on produced blocks, to warn early about incompatible node software.

**Further attacks and analysis.** Once the hard fork software versions are fixed, the report recommends a hard fork rehearsal, possibly with Red Team instruments, to check compatibility between Cardano node releases and Amaru/Dingo.
It also recommends compatibility testing across release candidate versions and local testing of how the hard fork proceeds on parallel forked chains.
Vote delay under network disruption has not been tested.

**Assessment.** The analysis concludes that malicious disruption of hard fork governance is theoretically possible but no easier than disrupting other Praos transactions; late votes, hard fork software bugs and node incompatibility are the main technical risks.
Theoretical analysis does not replace real-life experimentation.
Network attack experiments were not performed.
Hard fork code, vote computation across node implementations and split behavior remain untested.
The report rates Impact Low because the analysis found no viable way to seriously disrupt the hard fork and identified inexpensive mitigations.
It rates Effort High because serious disruption would require interfering with a large portion of the network.
The report lists no mitigation release, marks mitigation as not needed, and recommends organizational measures and a hard fork rehearsal.

**Report:** [t30/t30-report.md](t30/t30-report.md)

### T31: Honest demand exceeds SPO storage capabilities

**Assessment.** Out of scope.
Short attack runs and transient memory measurements are not evidence of long-term storage sustainability.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T32: Silently accumulate BLS keys to forge certificate

**Assessment.** Out of scope.
The threat model explicitly leaves adaptive security and rotation effectiveness for further research.
T15 does not test this case: a stolen quorum uses genuine signatures.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T33: Silently accumulate VRF keys for eligibility

**Assessment.** Out of scope.
No empirical or formal mitigation validation is claimed.
Source: [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md).

### T34: Fork to extract MEV from a recent block

**Description.** A producer may prefer a competing history when extractable value outweighs the incentive to extend the current chain.
The threat model treats this as inherited from Praos.
Periodic reorganization in the older certificate suppression experiment did not model application value or a targeted profitable fork.

**Assessment.** Pending analysis of feasibility and scope.
No Leios-specific mitigation has been validated here.
See the [threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md) and the [suppression experiment in T19](#t19-omit-available-eb-certificate-and-fill-rb-with-own-transactions).

### T35: Creating many "fake" downstream connections and requesting the same EB multiple times

**Description.** As defined in the threat model, an attacker opens many downstream connections from multiple IP addresses and requests the same EB repeatedly, aiming at bandwidth saturation and processing delays.

**Assessment.** In progress.
T35 is rated Medium impact and remains under investigation pending a retest of its mitigations; its evidence is not yet published.

## Mitigation validation and remaining analysis

Issue #1150 asks for confidence in the threat model and in high-importance risks and mitigations.
This draft provides an evidence map; it does not close the following validation gaps.

| Assessment area | Evidence available | What remains to establish |
|---|---|---|
| Coverage of agreed inventory | Of T1-T35, 21 assessments are final, 2 are preliminary, 1 is in progress, 1 awaits a scope or feasibility decision, and 10 threats are out of scope | Inventory coverage does not establish threat-model completeness |
| Inherited cryptographic risk ([T1](#t1-any-threat-to-praos)) | OpenAI and Anthropic independently found mathematical weaknesses in some deployed cryptography while testing unreleased AI models. They privately reported the findings to the US government. Their public statement does not name the affected algorithms or key sizes. [Joint statement, 5 December 2026](https://openai.com/index/joint-statement-recent-advances-cryptography/) A pool needs both a certified block-signing key and a proof of slot eligibility. A practical break of the curve underlying Ed25519 could compromise both block signing and eligibility proofs. | Whether these weaknesses affect Cardano signatures or Praos eligibility proofs remains unknown. Track further advances in AI-assisted cryptanalysis and quantum computing. Project Gibbon proposes preserving verifiable chain history. [Gibbon announcement](https://www.youtube.com/watch?v=qXiUB42jSjY&t=3270s) Cardano’s settlement-layer problem statement identifies signatures and slot-eligibility proofs as priorities for post-quantum migration. [CPS-0030](https://cips.cardano.org/cps/CPS-0030) |
| Certificate verification ([T14](#t14-include-invalid-certificate-in-rb), [T15](#t15-forge-certificate-without-quorum)) | On w38, honest nodes rejected all 27 delivered blocks, including the seven one-key forgeries claiming the full committee. Each rejected block cost its producer the block and each honest node at most one aggregate signature verification. Honest pools continued certifying their own EBs. | Check zero or random aggregates with an honest signer bitmap and certificates in blocks with no certifiable EB. Isolate binding to the block context and repeat the signer-set check when encodings change. On the current release, measure processor use, validation latency, queue growth, honest certification throughput, and recovery under repeated delivery against a matched baseline. |
| Invalid data handling ([T11](#t11-create-invalid-eb), [T13](#t13-reference-invalid-transactions-in-eb)) | On the w36 proto-devnet, the committee declined to vote after checking the transactions, and 0 of 129 unauthorized spends settled. This verified the pre-vote check shipped in prototype-2026w35. On w43, no tested invalid EB was endorsed and the w34 oversized-vector crash did not recur. Truncated bodies stalled fetches, some with no recorded outcome. | Confirm the Trojan Horse result on Musashi, where the first retest never reached the committee. The w43 campaign did not exercise that variant. Verify that the separate malformed-body protections shipped in prototype-2026w38 and prototype-2026w40 reject delivered malformed transactions, that committee nodes survive and recover, and that the ledger never applies those transactions. Cryptographic validation, non-empty bodies with incorrect declared sizes, stalled fetches, and sustained-flood costs still need coverage on the current release. |
| Vote admission and retention | On w34, votes for unknown targets grew each node’s memory by about 1.2 KB per vote. The rc-2026w46 tests verified the 128-point retention limit introduced in prototype-2026w40a. Nodes on rc-2026w46 still re-counted the old votes they received and counted double votes for off-chain blocks. On rc-2026w47, nodes checked votes against the newest 8 blocks on the receiver’s chain, refused old votes before signature unpacking, verification, or relay, counted no tested invalid vote, and counted both votes from a double voter only after a fork switch. Deferring signature unpacking reduced processor cost for copies of votes the node already held. Median processor use on rc-2026w47 moved by at most 0.6 percentage points of one core in the old-vote replay runs. Both releases counted each distinct in-window vote once in the replay tests, and neither certified two blocks for the same election at the tested 20 % double-voting stake. Both releases recorded votes after the voting node detected slot equivocation. | rc-2026w48; network-scale replay amplification; garbage signatures from a seat holder and valid signatures under out-of-range voter IDs; double-voting stake of 50 % or more; CIP-0164 Step 3 compliance on the current Leios branch; direct vote-store size |
| Withholding and diffusion | In ledger-less net-rs emulation, withholding alone reduced throughput by less than the adversary’s stake share, and multi-wave Leios Fetch reduced disruption under flooding. Partitions stalled certification in simulation, and w32 Musashi floods reduced certification under background load. In controlled emulation, forks appeared 10-20 blocks after receivers began filtering EBs. Real-network selective withholding remains unproven, and no attack demonstrated Praos disruption on rc44. [T22](#t22-selectively-withhold-data-from-most-honest-nodes) On w34, fresh certification continued at its normal rate during bursts of 20 and 100 stale EBs on links without a bandwidth cap. [T23](#t23-withhold-then-release-large-number-of-ebs) | Validate withholding and partition recovery on Haskell nodes with the fetch and cache changes from prototype-2026w35, rc-2026w41 and rc-2026w43 and the egress scheduling from rc-2026w44. Repeat the w32 floods with direct mempool measurements to establish whether the pools fragment. Measure vote and EB delays under selective delivery and flooding with reduced committee participation, and check certified-data arrival at non-voters against the diffusion allowance under realistic bandwidth and topology, including the worst-case origins. During repeated stale bursts on congested links, measure ranking-block propagation and fresh-EB delivery and verify that nodes serve Praos traffic first and fresh Leios traffic before stale traffic. |
| Transaction submission | In the w43 proto-devnet duplicate runs, node-to-node deduplication held and local resubmission cost one bounded validation per duplicate. The rc-2026w44 check for duplicate identifiers within a reply and its experimental change to peer polling leave BLS re-registrations outside those controls. The later Musashi BLS re-registration run raised the share of all EBs with no certificate and at least 14 slots to the next ranking block from 5.68% to 24.44%. One Musashi conflicting-transaction run found one settled spender per input and no measurable degradation in certification or inclusion. | Unprivileged peers, remote submission services, and distinct-signature re-registrations; BLS verification cost and validation of the planned processing optimization; isolated real-node invalid-submission results; per-node rejection costs, mempool fragmentation, and the impact and cost of larger conflicting floods relative to T27 |
| Inaction and incentives | In the w45 Musashi abstention run, 2 of 223 EBs were certified while Praos continued and throughput fell to about one third. Certification also nearly stopped during the August 2026 misconfiguration. Adaptive endorsements, introduced in rc-2026w44 and refined in rc-2026w45, limit wasted capacity by reducing EB size when votes miss quorum. From analysis alone, the combined [T9](#t9-decline-to-create-eb) and [T19](#t19-omit-available-eb-certificate-and-fill-rb-with-own-transactions) model predicts a loss of 36% of EB opportunities at 20% stake. | Measure settled throughput in the proposed T9 proto-devnet comparison. Incentives to discourage omission remain open. Repeat the abstention runs to measure how much throughput the partial mitigation preserves under load and when abstention coincides with other disruptions. |
| Censorship and value extraction | Analysis identified no independent value-extraction mechanism from valid reordering of a fixed set of compatible, signed transactions ([T17](#t17-reorder-transactions-in-eb)). Local proto-devnet runs demonstrated insertion and certificate omission with the producer’s transaction ahead of the user’s. Both used self-transfers. [T18](#t18-insert-or-replace-transactions-in-eb), [T19](#t19-omit-available-eb-certificate-and-fill-rb-with-own-transactions) | Protection against insertion belongs at the application layer, and replacement remains untested. Both proposed changes for certificate omission have yet to ship. A matched comparison using transactions whose order carries value would establish the financial effect and whether a mitigation removes the producer’s advantage. |
| Hard fork readiness and version compatibility ([T29](#t29-exploit-implementation-differences-between-node-versions), [T30](#t30-coordinate-governance-attacks-to-prevent-hard-fork)) | Protocol analysis identified late governance votes, hard fork software bugs, and node incompatibility as the main technical risks | Vote delay under network disruption, vote computation across node implementations, compatibility across release candidates, and hard fork behavior on parallel chains |
| Node resources and block production ([T35](#t35-creating-many-fake-downstream-connections-and-requesting-the-same-eb-multiple-times)) | Repeated EB requests exhausted memory on targeted infrastructure, a node restarted, and block production had a 22-minute gap. Network-wide certification continued without a sustained interruption. | Retest the shipped limits on an identified release and record memory use, block production, and recovery on the target alongside network-wide certification. The underlying node evidence awaits publication. |
| Evidence completeness | The T14, T15, and T23 figures come from contemporaneous run records because the node logs were not archived. One T14 run delivered no samples and contributes no rejection evidence. | Establish experimental results for T9 and T25 and retain the honest-node delivery and outcome records needed to verify historical fixes. |

**Legend:** T1-T35 = the threat identifiers covered here; EB = endorser block; BLS = Boneh-Lynn-Shacham signature scheme; net-rs = the Red Team's adversarial Rust node (Piranha); w32 = the Haskell Leios prototype in the Musashi transaction floods; w34 = the prototype release of the historical invalid-EB, invalid-transaction, vote-flood, and stale-EB burst experiments; w36 = the prototype release used to retest unauthorized spending; w38 = the prototype release tested in the certificate experiments; w43 = the prototype release tested in the invalid-EB and duplicate-submission campaigns; w45 = the release in the deliberate Musashi abstention run; rc-2026w46 and rc-2026w47 = the release candidates tested in the vote runs; rc-2026w48 = an untested release candidate that disconnects a peer sending old votes; CIP-0164 Step 3 = the rule, cited in T7, against voting on a slot after detecting its equivocation; Praos = the underlying Ouroboros chain-consensus protocol.
The labels prototype-2026w35, prototype-2026w38, prototype-2026w40 and prototype-2026w40a identify weekly prototype builds that first carried the changes described in the table.
The labels rc-2026w41, rc-2026w43 (w43), rc-2026w44 (rc44) and rc-2026w45 (w45) identify release candidates by year and week.
KB means kilobytes, and voter IDs are voter identifiers.
AI means artificial intelligence, US means United States, and CPS-0030 refers to Cardano’s settlement-layer problem statement.
"Delivered" means an attack block reached honest-ledger validation.
"Current-release" refers to the release selected for a new validation campaign, not a claim that one was tested for this draft.

The immediate priorities on the next release candidate are to verify the malformed-transaction fix and EB request limits, measure certified-data arrival at non-voters, and check that ranking blocks and fresh EBs retain priority under congestion.
Economic and adaptive security work needs explicit coordination with the relevant research and operational assessments.
Each final claim should identify the tested revision, prerequisites, actual attack delivery, an honest-node outcome, and any remaining limitations.
A lack of samples or missing evidence should remain inconclusive.

## Assessment methodology and evidence limitations

Experimental findings are separated from mechanism analysis and proposed tests.
Each finding identifies the environment, attack exercised, and observed outcome
where these were recorded. Corrected experiments supersede initial attempts.

This assessment combines experiments and mechanism analysis. The November 2026
update incorporated the w43 invalid-EB campaign, the duplicate-submission runs,
and the final T27 simulation report. The December 2026 update adds the
rc-2026w46 and rc-2026w47 vote campaigns (T6, T7, T12), the Musashi BLS
re-registration flood (T24), the T1 and T17 analyses, the Trojan Horse record
(T11) and T35.

Prototype release labels do not establish the behavior of later builds. Closing
an implementation finding requires an identified fix and a regression that
confirms attack delivery, rejection, process survival, and recovery as applicable.

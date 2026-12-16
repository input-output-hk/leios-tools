# Threat T27: Mempool partitioning via network control, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: August–November 2026; final report: 19 November 2026

## Abstract

T27 examines how differences in transaction availability affect endorser-block
(EB) certification.

- **Regional network partition in the Linear Leios simulator (June 2026).**
  Complete isolation of Europe temporarily stalled endorsements. After
  reconnection, the primary conflict-free run approached baseline inclusion
  totals, although its whole-run average transaction delay was higher.
- **Transaction flooding on the Musashi testnet (20 August 2026).** Under
  background load, a smaller share of announced EBs was certified during both
  floods. Certification and transaction inclusion continued. Differences between
  nodes' mempools were a proposed explanation and were not measured.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Medium**

Effort: **High**

Mitigation: **prototype-2026w35**; status: **retest needed**. EB fetching
prioritized by certification window with a transaction cache (consensus #2237,
#2188), local copies of transactions a node already holds (rc-2026w43), and
adaptive endorsements and egress scheduling (rc-2026w44). The Musashi flood ran
on w32 and was not repeated.

Impact is assessed as medium as this attack can block Leios and, theoretically,
may allow to lower the stake needed to attack Praos protocol (though that is
entirely not practical).

Effort is High because this the attack requires a large amount of resources to
plan and execute.

## Experiment 1 — Regional network partition in the Linear Leios simulator

### Setup

The conflict-free runs measured endorsement progress and transaction delay
during isolation and recovery. They counted EBs that failed to reach quorum, an
indicator of voting work spent on unsuccessful EBs. The processing cost of that
work was not measured. A separate workload introduced conflicting transactions
to observe how the simulator handled them.

The study used the Rust simulator from `leios-tools`, a pseudo-mainnet topology
of 2,685 nodes, seed 0, a sequential engine, and six simulation shards. The main
variant was `linear-with-tx-references`, where EBs reference transaction
contents that voters must obtain separately.

The adversarial action was a bidirectional network partition: 1,052 European
nodes were isolated from the other 1,633 nodes, cutting 84,746 directed edges in
the simulated network. All traffic across that boundary was blocked. The study
therefore tests complete network isolation, a stronger disruption than
selectively blocking transaction propagation. The adversary only changed network
connectivity. Transaction generation, including the conflicts in the additional
experiment, was a background-workload property, not a separate adversarial
action.

The primary comparison used a nominal load of 120 kilobytes per second,
1,500-byte transactions, and 1,500 one-second slots. Both runs generated 115,200
transactions. The partition lasted from simulated time 300 to 700 seconds. In
the logs, its events follow the announcements for slots 299 and 699. The study
describes neither side as holding the configured 75% voting stake threshold; the
observed endorsement stall is consistent with that setup.

The 120-kilobyte-per-second load was chosen below the default 200 to provide a
baseline whose backlog could drain. The historical analysis identifies the rate
of certificate inclusion in ranking blocks as a capacity constraint and treats
150 kilobytes per second as near its estimated limit. These are observations
about this configuration, not a general throughput limit for Leios.

### Unpartitioned baseline

Without a partition, the simulator reported 110,280 transaction references
through Leios endorsements and 2,280 direct inclusions in Praos blocks. Their
sum was 97.71% of offered transactions. Mean transaction-to-block time was 84.1
seconds, and final mean pending-transaction age was 16.5 seconds.

The baseline also experienced backlog fluctuations and unsuccessful EBs: 6 of 64
EBs failed to reach the vote threshold. Partition effects must therefore be
assessed against this baseline, rather than against an assumption that every EB
succeeds immediately.

### Comparison of complete runs

The table compares final results from two 1,500-second runs: one without a
partition, and one with isolation during seconds 300–700.

| Measurement                                                       | Run without partition | Run with partition (300–700 s) |
| ----------------------------------------------------------------- | --------------------: | -----------------------------: |
| Transactions offered                                              |               115,200 |                        115,200 |
| Transaction references through Leios endorsements                 |               110,280 |                        110,072 |
| Direct transaction inclusions in Praos blocks                     |                 2,280 |                          2,340 |
| Block-inclusion proxy / offered transactions                      |                97.71% |                         97.58% |
| EBs below the vote threshold                                      |                6 / 64 |                        17 / 64 |
| EBs expired before an EB from their stage reached a ranking block |               31 / 64 |                        38 / 64 |
| WrongEB validation failures                                       |                 5,396 |                          1,800 |
| Redundant endorsement references                                  |            0 (0.000%) |                    18 (0.016%) |
| Whole-run mean transaction-to-block time                          |          84.1 seconds |                  214.6 seconds |
| Final mean pending-transaction age                                |          16.5 seconds |                   68.5 seconds |

Legend: s = seconds; EB = endorser block. WrongEB = the simulator's reason for
rejecting a vote attempt associated with an unexpected EB. The block-inclusion
proxy is the sum of endorsement references and direct Praos inclusions divided
by transactions offered; it is not an independently verified count of unique,
finalized ledger transactions. Redundant references count repeated references to
a transaction, not distinct transactions spending the same input. The expiry
counter is distinct from failure to reach the vote threshold.

Sources: the saved
[baseline log](evidence/network-partition/topology-v4-mainnet-120kb-1500sl-full)
and
[partition log](evidence/network-partition/topology-v4-mainnet-120kb-1500sl-eu-isolate),
final protocol statistics. The
[comparison plot](evidence/network-partition/ab-120kb-eu-isolate.png) shows the
two runs over time. Across all three plots, pending age measures how long
transactions are still waiting for inclusion. The logs do not measure time to
ledger finality. All five published logs start at the first simulator message
and omit the preceding command and build output.

The number of blocks carrying endorsements rose from 4 at slot 300 to 7 at slot
360, then stayed at 7 through slot 720. Over slots 360–720, the baseline rose
from 5 to 12. Thus the partitioned run added no endorsed blocks in that interval
while the baseline added seven. At slot 780, after reconnection, the partitioned
counter had risen to 8. This confirms an endorsement stall after an initial
transition; the aggregate logs do not establish when each individual certificate
formed or that none formed throughout the entire partition.

Endorsed transaction references remained at 18,402 from the slot-360 report
through slot 720, then increased after reconnection. The sampled mean pending
age peaked at 427.1 seconds at slot 1080. Node 0's mempool peaked at 26,796
transactions at slot 1140 and returned to the baseline's 3,518 transactions by
slot 1380, about 680 seconds after reconnection.

The partition therefore caused substantial delay even though the final
block-inclusion proxy differed by only 0.13 percentage points. The whole-run
latency average includes transactions delayed during the partition and backlog
drain; it does not isolate transactions submitted after recovery. Final pending
age describes the transactions still waiting, not the latency of new arrivals.
The lower WrongEB count does not demonstrate improved voting: fewer
opportunities to vote during isolation can also reduce this counter.

### Additional partition runs

#### Higher transaction load

At 150 kilobytes per second, with isolation from seconds 300 to 500, the
simulator reported 138,340 endorsed transaction references and 2,280 direct
Praos inclusions out of 144,000 offered transactions: a 97.65% block-inclusion
proxy. Node 0's mempool declined from a sampled peak of 33,722 to 4,560 at
slot 1440. Final mean pending age was 42.4 seconds. Of 64 EBs, 13 failed to
reach the voting threshold and 36 expired before an EB from their stage reached
a ranking block. WrongEB failures numbered 4,012; redundant endorsement
references were zero.

The
[run log](evidence/network-partition/topology-v4-mainnet-150kb-1500sl-eu-isolate)
and [plot](evidence/network-partition/t27-150kb-eu-isolate.png) show the backlog
declining at higher load. Without a matching unpartitioned run at that load, it
cannot separate partition effects from capacity limits. In particular, the 36
expired EBs were measured in the partitioned run; they do not establish how many
would expire at this load without a partition.

#### Partial regional cut

An earlier experiment cut direct connections between Europe and North America
while leaving routes through other regions. The
[retained run summary](evidence/network-partition/eu-na-results.md) describes a
temporary voting drop and subsequent recovery. The run note and saved
configuration give different partition windows. No matching raw log confirms the
timing or the size of the drop. The remaining routes distinguish this partial
cut from complete isolation. The experiment does not establish that partial cuts
are harmless or that complete isolation is necessary for every T27 effect.

#### Conflicting transactions

A further run used 120 kilobytes per second, a configured 10% probability of
generating a transaction conflicting with a recent input, and a longer partition
from seconds 300 to 900. The 10% rate is a stress setting, not a measured
mainnet conflict rate. The model reuses a single input identifier and does not
model scripts or collateral. Endorsements resumed after reconnection.

The
[saved log](evidence/network-partition/topology-v4-mainnet-120kb-1500sl-eu-isolate-conflict)
reports 102,620 of 115,200 transactions included in at least one EB, 96,560
endorsed transaction references, 22 of 64 EBs below quorum, and final mean
pending age of 539.2 seconds. At the last periodic snapshot, slot 1440, node 0
had 7,893 mempool entries and 90,844 entries in its spent-input set; redundant
endorsement references were zero. WrongEB failures totalled 1,800, matching the
conflict-free partitioned run, while 41 of 64 EBs expired before an EB from
their stage reached a ranking block.

Node 0's mempool decreased from 34,022 transactions at slot 1140 to 7,893 at
slot 1440. Because this run also used a longer partition, the results cannot
separate the effects of conflicting transactions from those of partition
duration.

The final log ends immediately after the 96,560-reference counter. The direct
Praos inclusion count of 2,358 and zero redundant references quoted in the
earlier analysis are available at slot 1440, not in the final summary. They
should not be combined with final counters as an exact finalization result.

The
[historical conflict-run plot](evidence/network-partition/t27-120kb-eu-isolate-conflict.png)
labels two panels “one winner per input” and “finalization progress”. The first
counts spent-input entries. The second counts transactions included in at least
one EB. Neither counter identifies which conflicting transactions reached the
ledger. The observations are consistent with conflict rejection, but do not
establish ledger safety or how many transactions finalized.

### Interpretation and limits of the simulation

The clearest supported effect is temporary loss of certification progress and
increased transaction delay. Recovery is demonstrated for the tested
conflict-free runs; the conflict run shows resumed endorsements with a remaining
backlog. These finite runs support temporary disruption, rather than a permanent
failure to resume progress after reconnection.

The
[threat model](https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md#transaction-based-denial-of-service)
rates T27's mitigation as limited. Transactions flow from clients towards block
producers, whereas block diffusion carries endorsed data back towards voters and
the wider network; disrupting those flows requires different network
positioning. The model expects Linear Leios to prevent conflicting transactions
from reaching permanent storage and therefore primarily incur temporary, local
resource waste. Recovery in these runs is consistent with that expectation, but
the saved counters do not independently verify ledger safety or establish that
every impact is local.

The qualifications in this report take precedence over the earlier run notes for
the [120 kB/s comparison](#comparison-of-complete-runs), the
[150 kB/s run](#higher-transaction-load), and the
[conflict workload](#conflicting-transactions).

The simulations cover one topology and one seed. The three complete regional
isolation windows lasted 200, 400, and 600 seconds. The runs did not establish
outcomes under repeated or sustained isolation, or under a selective partition
where both sides continue producing blocks. Variability across seeds and
topologies remains unknown.

Earlier non-recovery observations were attributed to an unimplemented simulator
transaction-fetch path (`RequestEBTxs` / `EBTxs`), not a demonstrated protocol
failure. Those obsolete reports were removed; the retained runs use the
corrected path. The study did not compare its behaviour with the live node's
`LeiosFetch`.

The
[inline-transaction control](evidence/network-partition/topology-v4-mainnet-120kb-1500sl-leios-variant-linear-eu-isolate)
reached the same final inclusion counters as the reference-based variant. The
saved material does not pin an exact simulator revision. The retained
`eu-isolate.yaml` configuration specifies seconds 300–900. The primary
comparison's recorded window was seconds 300–700.

## Experiment 2 — Transaction flooding on the Musashi testnet

This experiment asked whether mempool fragmentation could be achieved by
transaction flooding, while the network remained physically connected. The runs
tracked EB certification as a possible sign of fragmentation. Mempool contents
were not measured directly.

### Setup

An earlier Piranha network experiment explored this approach. The three runs
reported here used the Musashi testnet and Haskell Leios prototype **w32**. Two
geographically separated Haskell relays had no stake and did not produce blocks.
Each relay had a small configured peer set and its own prepared batch of valid,
signed transactions, called a magazine. The transactions distributed and
recollected funds from Red Team addresses, spending fees in the process.

The relay nodes and submission tools ran on two laptops. Transaction magazines
were built and signed before flooding, leaving submission and relay operation
for the run.

The experiment notes report approximately 75–77% voting committee participation
during planning, close to the 75% certification threshold. Some nodes were not
voting; the Red Team pool PIR0 was confirmed to be voting.

The experiment notes record adoption of submitted transactions. The aggregate
counts do not identify individual flood transactions.

Transactions were submitted either through scripts using `cardano-cli` or
through `net-rs` forwarding transactions to the relays using Leios protocol
messages. The Haskell relays handled onward diffusion to configured and
discovered peers. The experiment notes describe similar results for both
submission modes; the saved result tables do not distinguish their effects. The
second experiment with background load used two magazines of approximately 4,000
transactions each.

Three intervals were recorded on 20 August 2026: two floods alongside the
centrifuge background transaction generator, and one without it. Kleioscan
monitored transaction adoption and EB certification/inclusion and provided the
saved block data. `net-cluster` monitored forks and EB certification.

A flood began when transaction submission started and ended when both sources
finished submitting their magazines. Flood phases use the recorded inclusive
block ranges. Transactions could remain pending after submission stopped, so an
after-flood interval is not necessarily an unloaded baseline.

#### Measurements

The tables were calculated from the saved Kleioscan block exports using
`compute_attack_stats.py`. An independent calculation checked the figures using
the same field definitions.

- **Accepted transactions:** counts attributed by the saved explorer-data
  convention. A certification mark on row N refers to the preceding block; that
  row's transaction count is assigned to the preceding block to avoid double
  counting. The totals cover all recorded traffic, not just the flood sources.
- **Slots:** the difference between the first block's slot and the slot of the
  block immediately after the inclusive range. The latest captured block is
  excluded from range totals because its following slot is unknown.
- **Mean certified vote:** the arithmetic mean of the recorded voting
  percentages for certified EBs only. It does not measure the average vote
  across all EBs or the network's participating stake.
- **Uncertified with ≥14-slot gap:** an EB without a recorded certificate whose
  next ranking block is at least 14 slots later. This timing filter is the
  script's `non_voted` measure. Its percentage uses all EBs in the interval as
  the denominator. It excludes shorter-gap failures and does not identify the
  cause of non-certification.

Each table covers one run. Its whole-interval row aggregates the phases shown
below it.

### Before-flood observations

Transactions reach voting nodes through ordinary peer-to-peer transaction
diffusion or through requests to fetch missing transactions referenced by an EB.
Voters need those transactions in time to validate the EB and vote.

The two experiments with background load provide before-flood observations.
Their mean certified votes were 84.18% and 85.09%; the timing-filtered
uncertified shares were 4.17% and 7.14%. These are local reference intervals
within a live testnet session, not a universal normal rate or separate matched
control runs.

### Behaviour during and after flooding

The hypothesis was that full mempools held different transactions at different
nodes, leaving little room for transactions received from peers. If voters
lacked transactions referenced by an EB and could not fetch them in time, they
could miss the opportunity to validate it and vote. The captures recorded
certification outcomes. Mempool occupancy and contents were not measured.

#### Two sources without background load

Flood submission was assigned to blocks 54679–54689. The CSV starts at block
54679, so the table compares the during- and after-flood intervals only.

| Phase          | Block range | Accepted transactions | Slots | Transactions/slot | Mean certified vote | Certified / total EBs | Uncertified with ≥14-slot gap |
| -------------- | ----------- | --------------------: | ----: | ----------------: | ------------------: | --------------------: | ----------------------------: |
| Whole interval | 54679–54702 |                15,741 |   570 |           27.6158 |              80.78% |                9 / 19 |               3 / 19 (15.79%) |
| During flood   | 54679–54689 |                 6,211 |   223 |           27.8520 |              79.67% |                 3 / 8 |                1 / 8 (12.50%) |
| After flood    | 54690–54702 |                 9,530 |   347 |           27.4640 |              81.33% |                6 / 11 |               2 / 11 (18.18%) |

Legend: EB = endorser block. Block ranges are inclusive ranking-block numbers.
Slots are elapsed slots; transactions/slot is accepted transactions divided by
slots. Mean certified vote averages only certified EBs. The last column counts
uncertified EBs followed by a gap of at least 14 slots, divided by all EBs in
the interval.

The table uses the CSV vote of 84% for block 54700. The explorer capture shows
88%, which gives a mean of 81.22% for the whole interval and 82.00% after
flooding. Both sources give 79.67% during flooding.

The explorer capture also shows the three preceding blocks, 54676–54678. Its
caption says 2 August. The block timestamps and CSV date the run to **20 August
2026**. [Block export](evidence/transaction-flooding/attack3.csv) ·
[Derived statistics](evidence/transaction-flooding/attack3-result.md) ·
[Explorer capture](evidence/transaction-flooding/attack3.png)

The timing-filtered uncertified share was 12.50% during flooding and 18.18%
afterward, while accepted throughput stayed close to 27.5 transactions per slot.
This interval alone does not demonstrate increased certification failure during
flooding.

#### First flood with background load

Flood submission was assigned to blocks 54583–54592 while the centrifuge was
active.

| Phase          | Block range | Accepted transactions | Slots | Transactions/slot | Mean certified vote | Certified / total EBs | Uncertified with ≥14-slot gap |
| -------------- | ----------- | --------------------: | ----: | ----------------: | ------------------: | --------------------: | ----------------------------: |
| Whole interval | 54551–54609 |                36,627 | 1,368 |           26.7741 |              83.87% |               23 / 49 |               5 / 49 (10.20%) |
| Before flood   | 54551–54582 |                16,445 |   675 |           24.3630 |              84.18% |               11 / 24 |                1 / 24 (4.17%) |
| During flood   | 54583–54592 |                 7,777 |   235 |           33.0936 |              83.00% |                 3 / 9 |                2 / 9 (22.22%) |
| After flood    | 54593–54609 |                12,405 |   458 |           27.0852 |              83.78% |                9 / 16 |               2 / 16 (12.50%) |

Legend: EB = endorser block. Block ranges are inclusive ranking-block numbers.
Slots are elapsed slots; transactions/slot is accepted transactions divided by
slots. Mean certified vote averages only certified EBs. The last column counts
uncertified EBs followed by a gap of at least 14 slots, divided by all EBs in
the interval.

Sources: [block export](evidence/transaction-flooding/attack2.csv) and
[derived statistics](evidence/transaction-flooding/attack2-result.md).

Mean certified vote fell by 1.18 percentage points during flooding. The
timing-filtered uncertified share rose from 4.17% to 22.22%, then declined to
12.50%.

Certified EBs became less frequent, falling from **0.98 to 0.77 per minute**.
However, their mean transaction count rose from approximately **846 to 1,507**.
These averages use transaction counts from the following certificate-bearing
rows. Together with direct transaction inclusion through Praos ranking blocks,
these larger certified EBs allowed total accepted throughput to rise from
**24.36 to 33.09 transactions per slot** despite fewer certifications per
minute. The totals include both flood transactions and background traffic.

The recorded flood window lasted **3 minutes 55 seconds** and contained only
**three certified EBs**, with **1,915, 744 and 1,861 transactions**. The two
larger EBs strongly influence the mean; the before-flood interval already
included an EB with **2,184 transactions**. This small sample makes the observed
throughput sensitive to individual block contents. The short window may
therefore be insufficient to characterize the attack’s sustained throughput
effect.

#### Second flood with background load

Flood submission was assigned to blocks 54816–54830. The first 15 blocks after
the flood, 54831–54845, form a separate post-flood interval. This window was
chosen as an estimate of backlog-drain time based on the experiment without
background load. It is not a measured time at which the backlog emptied. Equal
block counts do not imply equal elapsed time.

| Phase                       | Block range | Accepted transactions | Slots | Transactions/slot | Mean certified vote | Certified / total EBs | Uncertified with ≥14-slot gap |
| --------------------------- | ----------- | --------------------: | ----: | ----------------: | ------------------: | --------------------: | ----------------------------: |
| Whole interval              | 54801–54870 |                47,887 | 1,580 |           30.3082 |              82.97% |               30 / 65 |              14 / 65 (21.54%) |
| Before flood                | 54801–54815 |                 9,745 |   327 |           29.8012 |              85.09% |               11 / 14 |                1 / 14 (7.14%) |
| During flood                | 54816–54830 |                10,135 |   421 |           24.0736 |              80.20% |                5 / 15 |               4 / 15 (26.67%) |
| First 15 blocks after flood | 54831–54845 |                12,185 |   326 |           37.3773 |              80.00% |                3 / 15 |               7 / 15 (46.67%) |
| Later                       | 54846–54870 |                15,822 |   506 |           31.2688 |              82.91% |               11 / 21 |                2 / 21 (9.52%) |

Legend: EB = endorser block. Block ranges are inclusive ranking-block numbers.
Slots are elapsed slots; transactions/slot is accepted transactions divided by
slots. Mean certified vote averages only certified EBs. The last column counts
uncertified EBs followed by a gap of at least 14 slots, divided by all EBs in
the interval.

Sources: [block export](evidence/transaction-flooding/attack4.csv),
[derived statistics](evidence/transaction-flooding/attack4-result.md) and
[explorer capture](evidence/transaction-flooding/attack4.png).

Mean certified vote fell by 4.89 percentage points during flooding. The
timing-filtered uncertified share rose from 7.14% before flooding to 26.67%
during it and 46.67% immediately afterward. It later fell to 9.52%.

Accepted throughput fell from 29.8012 to 24.0736 transactions per slot during
the flood, then rose to 37.3773 in the first post-flood interval and 31.2688
later. This is consistent with delayed inclusion followed by backlog processing;
the aggregate data does not measure individual transaction waiting times.

### Interpretation and limits of the testnet results

Both experiments with background load show reduced voting percentages among
certified EBs and an increased timing-filtered uncertified share during the
flood. The stronger effect persisted into the second experiment's immediate
post-flood interval before diminishing. In both runs, later mean certified votes
remained below their before-flood values, and the timing-filtered uncertified
shares remained higher. The experiment without background load does not show
that same uncertified-share pattern.

The experiment notes describe an approximately five-minute flood with no EB
certification or inclusion, followed by certification resuming within several
minutes after submission ended. That account has no identified block range in
the saved results, so these timings are reported observations rather than
measurements established by the tables.

The results support the attack’s success in partially disrupting EB
certification under background load. The share of announced EBs successfully
certified fell from **45.8% before flooding to 33.3% during the first run**, and
from **78.6% to 33.3% in the second**. The share of uncertified EBs followed by
gaps of at least 14 slots also increased. Missed certifications therefore
occurred even when the next ranking block was at least 14 slots away. The timing
alone does not establish why votes were missed. Some EBs were certified in every
flood window.

Praos ranking blocks continued to include transactions during flooding. For
example, blocks 54584–54586 in the
[first export](evidence/transaction-flooding/attack2.csv) each carried 436
transactions without a certificate for the preceding EB; blocks 54820–54822 in
the [second export](evidence/transaction-flooding/attack4.csv) carried 432–436.
Reduced EB certification therefore did not stop direct transaction inclusion
through Praos, although it could reduce the additional throughput provided by
Leios.

Different transaction availability at different nodes could explain some missed
votes. With participation close to the certification threshold, even a small
additional loss of timely votes could prevent certification. The saved data
contains no direct comparison of node mempools. Ordinary load, ranking-block
timing, and other live-network conditions are not isolated by these
before/during/after comparisons. The samples are small: the during-flood voting
averages in the background-load experiments cover only three and five certified
EBs respectively.

The findings concern these three finite experiments on prototype w32. They do
not establish sustained denial of service, behaviour on later versions, or a
measured relationship between the number of flood sources and attack impact. The
Haskell nodes continued to communicate during these runs. Combinations with
other attacks were not evaluated. Regional isolation was tested only in the
simulator.

## Results

**Regional isolation** temporarily stalled endorsements in the simulator. The
primary conflict-free run ended within 0.13 percentage points of baseline block
inclusion, while whole-run mean transaction-to-block time rose from 84.1 to
214.6 seconds. That average includes the stall and backlog drain. The
conflicting-transaction run resumed endorsements, but its counters do not
establish which conflicting transactions reached the ledger.

**Transaction flooding** coincided with partial certification disruption on
Musashi. In the two runs with background load, the certified share fell from
11/24 to 3/9 and from 11/14 to 5/15. Transactions continued to enter blocks, and
certification partially recovered later. The run without background load has no
before-flood interval in its CSV. The exports record certification outcomes.
Mempool fragmentation remains a hypothesis.

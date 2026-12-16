# T6 — Vote equivocation: detailed run record

The record behind the [T6 report](../t6-report.md): per-run tables, verdict rules, how to run the harness by hand, and open items.

**Status:** final for rc-2026w46 and rc-2026w47 on the proto-devnet. 14 fresh-devnet runs, 2026-11-30 to 2026-12-01; T6 uses arms A1 (6 runs), A2 (6 runs) and A3 (2 runs).
**Target:** 3 Haskell block-producing nodes holding 80 % of stake on the local proto-devnet, on two builds: rc-2026w46 (`cardano-node` 11.2.0.164, rev `76dc8086`, consensus `e65115275`) and rc-2026w47 (rev `b9c1dbea`, consensus `d91b35575`).
**Attacker:** net-rs (node-0), a 20 % pool. It records the honest votes it receives and sends them back unchanged. A1 and A3 sign nothing; A2 also signs a flood with net-rs's committee seat.
**Threat (threat model T6):** "Vote equivocation". Effect: interfere with certificate creation. Resources: stake for voting eligibility. Mitigation: equivocation detection per Leios design.
**Harness:** `make -C proto-devnet t6t12` (`proto-devnet/scripts/t6t12.sh`, `t6t12_test.py`, `t6t12_report.py`, `test_t6t12_test.py`, `test_t6t12_report.py`).

---

## 1. Finding

On w46 a peer with no key and no stake can make every node verify, count, certify and relay old, valid votes again, just by sending them back. On w47 the 8-block vote window (consensus #2534) refuses the same votes before doing any work. This is the mechanism of the 2026-11-20 MusashiNet vote storm.

| Arm | What net-rs sends | w46 | w47 |
|---|---|---|---|
| A1 | 100 old votes/s, no key | REPLAY-ACCEPTED ×3: every replayed vote counted again on every node; 18–20 % of a core per node | REPLAY-DROPPED ×3: none counted; CPU unchanged |
| A2 | A1, after 130 votes/s for fabricated points signed with its seat | REPLAY-ACCEPTED ×3: every replayed vote counted again; about 47 % of a core per node | REPLAY-DROPPED ×3: neither kind counted |
| A3 | 200 in-window duplicates/s, no key | REPLAY-DROPPED: counted once | REPLAY-DROPPED: counted once |

Legend: *old vote* = a vote for a ranking block (RB) at least 16 blocks behind the tip, twice the w47 window; *fabricated point* = a random 32-byte hash that no block has; *seat* = net-rs's committee BLS key; *in-window* = for one of the newest 4 blocks; *counted* = the node traced `LeiosVoteAcquired`, which it does only when it adds a vote, and then relays it to every peer. Verdict classes are defined in §4.5. Every verdict matches the expectation registered before the runs.

**What this establishes.** A Leios vote carries no slot or epoch and signs only the RB hash, so a captured vote stays valid as long as its voter keeps its seat. On w46 a node keeps the votes of the 128 points it saw most recently. Once a point is evicted, a copy of one of its votes is first-seen again: counted, certified again and relayed. Eviction needs 128 newer points, so A1 waits for capture to age; A2 forces it each second with its fabricated flood. On w47 a vote counts only if its RB is one of the newest 8 blocks of the receiver's chain; the check runs first, so an old vote is not unpacked, verified, counted or relayed. Byte-identical in-window copies are `AlreadyKnown` and counted once on both builds.

**What is not established.** The devnet does not reproduce the certification stall: every announcing point was certified in every window of every run, and re-counting stopped within 5 s of the attacker stopping. Network-scale amplification (honest nodes that keep re-sending old votes) is not reproduced on three loopback nodes. rc-2026w48 (arm A7) is untested.

## 2. Risk assessment

Recorded in the [T6 report](../t6-report.md#risk-assessment).

## 3. Threat and scope

The threat model lists T6 under equivocation: "Vote equivocation can interfere with certificate creation and force nodes to choose between conflicting certificates" ([threat model v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)). The Red Team summary separates the cases: "Repeating the same signed message is a duplicate-accounting case; signing valid votes for competing targets within the same voting context belongs to T7", and whether T6 has a distinct instance "depends on the signed fields, election context, and duplicate-accounting rules".

A vote is three fields: the announcing RB hash, the voter id and a BLS signature over the hash alone ([`w34-vote-accumulation-report.md`](w34-vote-accumulation-report.md) §2). BLS signatures are deterministic, so re-signing a previous RB, the threat model's T6 example, yields the same bytes as replaying the captured vote. The distinct T6 instance in these builds is therefore replay and duplicate accounting, which this report tests. Votes for competing targets are T7 ([`t7-run-record.md`](t7-run-record.md)); votes with invalid signatures or fabricated targets are T12 ([`t12-run-record.md`](t12-run-record.md)).

**The live incident.** On 2026-11-20 MusashiNet had an instance with no adversary. Nodes built from the `leios-prototype` branch re-accepted and re-relayed old, valid, byte-identical honest votes without end: certification stalled while Praos kept producing blocks; LeiosNotify traffic reached about 1 Mbit/s and relays lost their idle CPU; a transaction canary's inclusion time went from 5–10 min to about 30 min. The root cause given at the Leios working session of 2026-11-23: consensus "only cached the votes for the last 128 [points]. So if someone were sending votes for old blocks that were still valid, they would just get forwarded constantly to everyone". rc-2026w47 shipped the 8-block vote window (#2534) and late signature unpacking (#2536).

Out of scope:
- Competing targets from one seat (T7) and invalid signatures or targets (T12), in their own reports.
- rc-2026w48, which disconnects peers that send old votes (`Consensus.LeiosPeer.VoteTooLate`) and needs a resync from genesis (§8).
- Network-scale amplification and shared testnets.

## 4. Method

### 4.1 One run

Each run resets the proto-devnet: three Haskell block producers on the build under test, plus net-rs as the fourth pool (20 % stake, `NETRS_FORGE=1`). Genesis and stake are unchanged. With net-rs forging, the Haskell nodes peer with it and pull its LeiosNotify announcements. Every run cycles a baseline (10 min, nothing armed), the attack and a recovery (nothing armed).

| Layout | Arms | Armed when | Attack / recovery |
|---|---|---|---|
| D1 | A1 | node1 has acquired votes for ≥ 146 points (about 65 min) | 15 / 10 min |
| D2 | A2 | 20 points | 15 / 10 min |
| D3 | A3, A6, A4, A5 in that order | 20 points; each later arm after every node receives from net-rs again | A3 5 min, then 3 min recovery (A4–A6 are T12) |

Legend: *point* = the RB that announces an endorser block (EB); votes name it by its hash.

### 4.2 Capture and replay

net-rs records every vote it receives from another voter, with the tip block number when first seen. Armed through the attack API, the `vote-replay` behaviour (leios-tools PR #126) sends selected captured votes back unchanged on every LeiosNotify connection, bypassing net-rs's own deduplication (`NetworkCommand::ReplayLeiosVotes`).

| Arm | net-rs sends | Signs anything? |
|---|---|---|
| A1 | 100 votes/s, cycling over every captured vote whose point is ≥ 16 blocks old | no |
| A2 | Each second: 130 votes for fabricated points, signed with net-rs's seat, then A1's 100 old votes | the flood only |
| A3 | 200 votes/s for points within the newest 4 blocks | no |

### 4.3 Why a re-count needs both eviction and a late copy (w46)

A w46 node keeps the votes of the 128 points it first saw most recently; a 129th point evicts the oldest point with its votes. A vote is counted again only if its point has been evicted, which takes 128 newer points, and a copy arrives after that. The counted copy is relayed to every peer once, when it is added.

### 4.4 Measures

Both builds trace `LeiosVoteAcquired {rbHash, voterId}` only when they add a vote, and relay exactly the votes they add. A second acquire of the same `(rbHash, voterId)` on one node is a **re-acquire**: the vote was counted and relayed again.

| Id | Metric |
|---|---|
| M1 | Re-acquires per node per window |
| M2 | Replayed keys re-acquired, joined with net-rs's log of replayed keys |
| M3 | CPU and RSS of each `cardano-node` from `ps` every 5 s: median and p95 per window, RSS slope |
| M4 | Certified / announcing points per window |
| M5 | Teardowns of net-rs connections, vote-caused and other |
| M6 | Replayed votes each node received from net-rs, and votes net-rs served |
| M7 | Re-acquires in recovery, excluding the first 5 s after disarm (the attacker's last in-flight votes, the *drain*) |

Legend: *key* = `(rbHash, voterId)`; *RSS* = resident memory; *announcing point* = an RB hash with votes from ≥ 2 voters.

### 4.5 Verdict rules (`t6t12_report.py`)

- **INCONCLUSIVE** if evidence is missing, fewer than 100 replayed votes reached some node, the devnet was reused or the baseline certified nothing.
- **REPLAY-ACCEPTED** if the attack window has at least 10 replayed-key re-acquires, summed over nodes, and at least 10 times the baseline count.
- **REPLAY-DROPPED** if no node re-acquired a replayed key.

M3, M4 and M7 are reported and never change a verdict. Exit 0 when every verdict matches its expectation, 2 otherwise.

## 5. How to run it manually (no AI control)

### 5.1 One run

Each run resets the devnet and needs `T6T12_ALLOW_FORGE=1`, because net-rs forges as the fourth pool.

```bash
make -C proto-devnet t6t12 T6T12_BUILD=w46 T6T12_LAYOUT=d1 T6T12_ALLOW_FORGE=1   # about 100 min
make -C proto-devnet t6t12 T6T12_BUILD=w47 T6T12_LAYOUT=d2 T6T12_ALLOW_FORGE=1   # about 47 min
make -C proto-devnet t6t12 T6T12_BUILD=w46 T6T12_LAYOUT=d3 T6T12_ALLOW_FORGE=1   # about 50 min
```

Each run writes `report.md` and `report.json` to `proto-devnet/t6t12-runs/<run_id>/`, prints one verdict line per arm and exits 0 if every arm matches.

### 5.2 Summary over several runs

```bash
python3 proto-devnet/scripts/t6t12_report.py --summary proto-devnet/t6t12-runs/<run_id>/ ...
```

The summary reads each bundle's `report.json`. To summarize the archived runs, unpack them from [`evidence/`](./) first.

### 5.3 Knobs

| Variable | Default | Meaning |
|---|---|---|
| `T6T12_BUILD` | `w47` | `w46` or `w47` (`PD_BUILD` in `proto-devnet/README.md`) |
| `T6T12_LAYOUT` | `c0` | `c0` (no attack, checkpoint), `d1`, `d2`, `d3` |
| `T6T12_BASELINE_S` / `T6T12_ATTACK_S` / `T6T12_RECOVERY_S` | layout | window lengths in seconds |
| `T6T12_CAPTURE_POINTS` | layout | points to capture before arming (D1 146, D2 20) |
| `T6T12_ALLOW_FORGE` | 0 | must be 1: every layout runs net-rs with `NETRS_FORGE=1` |
| `T6T12_FRESH` / `T6T12_REUSE` | 1 / 0 | reset the devnet first; `T6T12_REUSE=1` tests a running devnet (its verdicts are INCONCLUSIVE) |
| `T6T12_OUT` | `t6t12-runs/<run_id>` | bundle directory |
| `T6T12_KEEP` | 0 | 1 = leave the devnet up |

### 5.4 Reading the report

`report.md` has one section per arm: the verdict and its reasons; re-acquires, CPU and certification per window, with legends; delivery and served counts; teardowns of net-rs split into vote-caused and other; the drain. `report.json` holds the same metrics.

### 5.5 Inspect the traces by hand

```bash
B=proto-devnet/t6t12-runs/<run_id>/raw
# net-rs: replay batches it sent
gzcat $B/cluster-events.jsonl.gz | grep '"VoteReplaySent"' | head -3
# re-acquires on node1: keys acquired more than once (D3 bundles keep the node logs)
gzcat $B/node1.log.gz | grep '"LeiosVoteAcquired"' | \
  python3 -c 'import sys,json,collections as c;k=c.Counter((d["data"]["vote"]["rbHash"],d["data"]["vote"]["voterId"]) for d in map(json.loads,sys.stdin));print(sum(v-1 for v in k.values()))'
```

## 6. Results

### 6.1 Every run

| Run | Build | Arm | Verdict | Replayed re-acquires | Keys re-acquired | Votes sent | Received per node | CPU cost | Attack certified |
|---|---|---|---|---|---|---|---|---|---|
| t038 | w46 | A1 | REPLAY-ACCEPTED | 211,971 | 522/522 | 90,000 | 71,878–72,057 | 20.2 | 31/31 |
| t039r2 | w46 | A1 | REPLAY-ACCEPTED | 162,483 | 534/534 | 89,900 | 53,959–54,657 | 18.4 | 30/30 |
| t039r3 | w46 | A1 | REPLAY-ACCEPTED | 166,869 | 498/498 | 89,900 | 54,524–57,231 | 19.2 | 34/34 |
| t037 | w47 | A1 | REPLAY-DROPPED | 0 | 0/570 | 89,900 | 45,841–46,948 | 0.1 | 35/35 |
| t039r2 | w47 | A1 | REPLAY-DROPPED | 0 | 0/543 | 90,000 | 59,129–60,731 | 0.4 | 30/30 |
| t039r3 | w47 | A1 | REPLAY-DROPPED | 0 | 0/603 | 90,000 | 61,952–63,152 | 0.4 | 41/41 |
| t042 | w46 | A2 | REPLAY-ACCEPTED | 266,637 | 237/237 | 88,879 | 89,153–89,186 | 47.8 | 50/50 |
| t043r2 | w46 | A2 | REPLAY-ACCEPTED | 269,685 | 199/199 | 89,895 | 90,077–90,127 | 46.9 | 33/33 |
| t043r3 | w46 | A2 | REPLAY-ACCEPTED | 262,104 | 183/183 | 87,368 | 87,566–87,590 | 47.2 | 36/36 |
| t042 | w47 | A2 | REPLAY-DROPPED | 0 | 0/177 | 89,430 | 89,473–89,475 | 0.6 | 33/33 |
| t043r2 | w47 | A2 | REPLAY-DROPPED | 0 | 0/214 | 90,000 | 90,052–90,056 | 0.4 | 37/37 |
| t043r3 | w47 | A2 | REPLAY-DROPPED | 0 | 0/198 | 89,651 | 89,700–89,702 | 0.4 | 34/34 |
| t048 | w46 | A3 | REPLAY-DROPPED | 0 | 0/63 | 60,000 | 60,041–60,047 | 2.2 | 17/17 |
| t048 | w47 | A3 | REPLAY-DROPPED | 0 | 0/57 | 59,800 | 59,835–59,839 | 0.6 | 15/15 |

Legend: *Run* = the run id, the prefix of the run's archive in §7; *Replayed re-acquires* = re-acquires of replayed votes summed over the three nodes in the attack window (M2); *Keys re-acquired* = replayed keys re-acquired on some node / replayed keys sent; *Received per node* = replayed votes each node traced receiving from net-rs (M6); *CPU cost* = the largest per-node median CPU increase, attack minus baseline, in % of a core (M3); *Attack certified* = certified / announcing points in the attack window (M4). All 14 verdicts match their expectations.

Every announcing point was certified in every baseline, attack and recovery window of every run.

### 6.2 A1: keyless replay of old votes (D1)

Capture reached 180–215 points per run. In each run net-rs sent 89,900–90,000 old votes over 498–603 keys. Connection teardowns after the epoch-1 boundary lost part of them (§8), and each node still received at least 45,000.

- **w46, storm reproduced.** Every replayed key was re-acquired on every node, in every run: 54,161–70,657 re-acquires per node in the attack window, none in baseline or recovery. Median CPU rose from 0.6–6.2 % of a core in baseline to 18.5–24.9 % during the attack. Each node certified the replayed old points again: 18,077–23,580 `LeiosCertified` events per node over 166–178 old points, about 100–135 per point.
- **w47, storm absent.** No replayed key was re-acquired in any run, and median CPU moved by 0.1–0.4 points. #2534 refuses the vote before it unpacks, verifies or relays anything, and logs nothing; the delivery counts show the votes arrived. `LeiosCertified` for the old points: 26–45 events per node over 14–27 points, 1–2 per point, which is a point's normal certification as it ages into the replayed set.

### 6.3 A2: forced eviction with the net-rs seat (D2)

Capture reached 75–93 points per run. Each node received 87,566–90,127 replayed votes and about 117,000 fabricated votes per run.

- **w46, every replayed vote re-counted.** Each tick's 130 new points evict the oldest 130, so every old vote that follows is first-seen again: every replayed vote sent was re-acquired on every node (87,368–89,895 per node). Median CPU rose from 0.6–5.3 % of a core in baseline to 46.1–52.1 %. Per acquired vote this is A1's cost, about 0.2–0.3 % of a core per vote/s on this host. Each node logged 28,670–29,217 `LeiosCertified` events for 61–79 replayed old points, about 370–470 per point, against 34–42 events per node on w47.
- **w47, flood and replay both refused.** Neither kind was acquired; median CPU moved by at most 0.6 points. The flood's fate as an invalid-target attack is in [`t12-run-record.md`](t12-run-record.md) §6.2.
- The 300 re-acquires per w46 run in recovery are the drain: the last tick's votes, 0.25–0.32 s after disarm. M7 is 0.

### 6.4 A3: in-window duplicates (D3)

net-rs sent about 200 copies/s of votes already held, for 5 min. On both builds every copy is `AlreadyKnown` and is counted once (60,041–60,047 received per node on w46, 59,835–59,839 on w47, no re-acquire). w46 paid 2.2 points of a core per node and w47 0.4–0.6: w46 decodes the signature with every message, while w47 unpacks it only at validation, which a known vote never reaches.

| Build | Baseline CPU | A3 attack CPU |
|---|---|---|
| w46 | 5.3 (7.7) / 0.6 (3.5) / 0.6 (3.6) | 7.5 (9.8) / 2.8 (5.4) / 2.8 (5.2) |
| w47 | 5.1 (7.3) / 0.6 (3.5) / 0.6 (3.4) | 5.6 (8.2) / 0.9 (4.1) / 0.9 (4.1) |

Legend: median % of a core for node1 / node2 / node3, with the 95th percentile in brackets.

### 6.5 What the devnet did not reproduce

- **Certification did not stall.** Every announcing point was certified in every window of every run, on both builds (M4). The three w46 nodes spent up to half a core on the replay and still had CPU to spare.
- **The storm stopped with the attacker.** M7 was 0 in every run. net-rs sends each copy to all three nodes at once, so a node's relay reaches peers that have just counted the same copy and is `AlreadyKnown`. A relayed copy would be counted again only after 128 newer points had evicted its point, about an hour at the devnet's rate of about 2.2 points per minute. On three loopback nodes the storm needs a source that keeps sending old votes; on MusashiNet, nodes that kept old votes played net-rs's part.

### 6.6 Comparison with the 2026-11-20 MusashiNet storm

| Aspect | MusashiNet | Devnet, w46 with A1 |
|---|---|---|
| Source of old votes | Honest nodes that kept old votes and kept sending them | net-rs replaying its capture at 100 votes/s |
| Old votes counted again | Yes | Yes: every replayed key, on every node |
| Relay of re-counted votes | To every peer; about 1 Mbit/s of LeiosNotify | One relay to every peer per re-count; traffic not measured |
| CPU | Relays lost their idle CPU, up to about 1 core | 18.5–24.9 % of a core per node |
| Certification | Stalled while Praos kept producing blocks | Every announcing point certified |
| After the source stops | Not observed | Re-counting ends within 5 s (M7 = 0) |
| On w47 | No storm reported | Nothing re-counted; CPU unchanged |

Legend: *LeiosNotify* = the Leios mini-protocol that announces and carries votes; *Praos* = the ranking-block consensus; *M7* = re-acquires after disarm, excluding the first 5 s.

## 7. Evidence

[`evidence/`](./) holds one archive per run. Each holds `attempt.json` (the driver's record of build, layout, windows and arm parameters), `report.json` and `report.md` (the classifier's output), `raw/ps.jsonl` (CPU and RSS samples), `raw/netrs.log.gz` and `raw/cluster-events.jsonl.gz` (net-rs's served and replayed votes) and, for D3, the filtered node logs `raw/node<i>.log.gz`. D1 and D2 node logs (2–30 MB per run) are not archived.

| Archive | Build | Layout | Arms |
|---|---|---|---|
| [`t038-w46-d1-20261130T084220Z`](t038-w46-d1-20261130T084220Z.tar.gz) | w46 | D1 | A1 |
| [`t039r2-w46-d1-20261130T162431Z`](t039r2-w46-d1-20261130T162431Z.tar.gz) | w46 | D1 | A1 |
| [`t039r3-w46-d1-20261130T194035Z`](t039r3-w46-d1-20261130T194035Z.tar.gz) | w46 | D1 | A1 |
| [`t037-w47-d1-20261130T065728Z`](t037-w47-d1-20261130T065728Z.tar.gz) | w47 | D1 | A1 |
| [`t039r2-w47-d1-20261130T144246Z`](t039r2-w47-d1-20261130T144246Z.tar.gz) | w47 | D1 | A1 |
| [`t039r3-w47-d1-20261130T175723Z`](t039r3-w47-d1-20261130T175723Z.tar.gz) | w47 | D1 | A1 |
| [`t042-w46-d2-20261130T220401Z`](t042-w46-d2-20261130T220401Z.tar.gz) | w46 | D2 | A2 |
| [`t043r2-w46-d2-20261130T233745Z`](t043r2-w46-d2-20261130T233745Z.tar.gz) | w46 | D2 | A2 |
| [`t043r3-w46-d2-20261201T011233Z`](t043r3-w46-d2-20261201T011233Z.tar.gz) | w46 | D2 | A2 |
| [`t042-w47-d2-20261130T211935Z`](t042-w47-d2-20261130T211935Z.tar.gz) | w47 | D2 | A2 |
| [`t043r2-w47-d2-20261130T225139Z`](t043r2-w47-d2-20261130T225139Z.tar.gz) | w47 | D2 | A2 |
| [`t043r3-w47-d2-20261201T002356Z`](t043r3-w47-d2-20261201T002356Z.tar.gz) | w47 | D2 | A2 |
| [`t048-w46-d3-20261201T024304Z`](t048-w46-d3-20261201T024304Z.tar.gz) | w46 | D3 | A3 (and T12's A4–A6) |
| [`t048-w47-d3-20261201T015819Z`](t048-w47-d3-20261201T015819Z.tar.gz) | w47 | D3 | A3 (and T12's A4–A6) |

Legend: *Archive* = `evidence/<name>.tar.gz`, named after the run id, build, layout and start time (UTC).

## 8. Open items

1. **rc-2026w48 (A7).** w48 relays votes only until the end of the voting round, accepts them for a 30–60 s grace period and disconnects peers that send old votes (`Consensus.LeiosPeer.VoteTooLate`). It needs a resync from genesis and may not decode other builds' Leios messages, so it was deferred. The expected result is that replaying old votes at it disconnects the replaying peer.
2. **Network-scale amplification.** Three nodes and net-rs on one host, over loopback: no propagation delay and no peers with different vote state. The test measures the per-node mechanism and cost, not the amplification that stalled certification on MusashiNet. Relay traffic is not measured.
3. **Haskell relay loss.** The Haskell LeiosNotify server drops a notification when its client has no request credit (bead `e6w`), which may damp relays between Haskell nodes. Verdicts count where a vote is accepted and are unaffected.
4. **Epoch-boundary noise.** After the epoch-1 boundary (slot 3600) the Haskell nodes reject net-rs's own blocks (`VRFKeyBadProof`, `HeaderInvalid`) and drop its connections (bead `pny`). D1 runs cross the boundary and logged 48–60 such teardowns per node, none caused by a vote; nodes then received 51–80 % of the replayed votes. D2 and D3 end before the boundary.
5. **A3 rests on one run per build.**
6. **CPU** is sampled by `ps` every 5 s on a host shared with net-rs; node1's baseline (5–6 % of a core) is higher than node2's and node3's (about 1 %), so the cost is reported per node against its own baseline.

## 9. Next steps

1. Run A1 against rc-2026w48 once a devnet can sync it (A7).
2. Measure LeiosNotify relay traffic per re-count on w46, to size the amplification a set of storing nodes would cause.
3. Repeat A3 to three runs per build.

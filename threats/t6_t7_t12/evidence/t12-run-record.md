# T12 — Create invalid vote: detailed run record

The record behind the [T12 report](../t12-report.md): per-run tables, verdict rules, how to run the harness by hand, and open items.

**Status:** prelim. Fresh-devnet runs on rc-2026w46 and rc-2026w47, 2026-11-30 to 2026-12-01: arm A2 (3 runs per build) and arms A4–A6 (1 run per build), with the w34 vote-flood result of 2026-09-03 as the starting point.
**Target:** 3 Haskell block-producing nodes holding 80 % of stake on the local proto-devnet, on rc-2026w46 (`cardano-node` 11.2.0.164, rev `76dc8086`, consensus `e65115275`) and rc-2026w47 (rev `b9c1dbea`, consensus `d91b35575`); earlier, cardano-node w34 (`prototype-2026w34`).
**Attacker:** net-rs (node-0), a 20 % pool. A2 signs votes for fabricated targets with net-rs's committee seat. A4–A6 sign nothing: they send votes with a garbage or a wrong signature under voter id 65535.
**Threat (threat model T12):** "Create invalid vote". Effect: lower throughput, resource waste. Resources: stake for voting eligibility. Mitigation: reduced rewards, validate before forward.
**Harness:** `make -C proto-devnet t6t12` (`proto-devnet/scripts/t6t12.sh`, `t6t12_test.py`, `t6t12_report.py`, `test_t6t12_test.py`, `test_t6t12_report.py`).

---

## 1. Finding

On w47 every invalid vote tested is stopped before it costs a node anything measurable, and none was counted. The temporal check comes first: a vote whose ranking block (RB) is not one of the newest 8 blocks of the receiver's chain is refused unread (#2534). Inside that window a malformed signature disconnects the sender (#2536) and a wrong signature is dropped. The retained-state growth seen on w34 recurs on neither w46 nor w47.

| Invalid vote | w34 (2026-09-03) | w46 | w47 |
|---|---|---|---|
| Fabricated target, signed with a real seat (A2's flood) | Accepted and kept: about 1.2 KB of RSS per vote, no reclaim | Accepted, but the 128-point bound caps vote state; each fabricated point evicts an honest one | Refused before any work |
| Garbage signature, old point (A4) | — | DISCONNECTED: the codec rejects it | KEPT: refused by the window before the signature is read |
| Garbage signature, in-window point (A5) | — | DISCONNECTED | DISCONNECTED: `LeiosNotifyMalformedVote` |
| Well-formed wrong signature, in-window point (A6) | — | KEPT: dropped, not counted | KEPT: dropped, not counted |

Legend: *fabricated target* = a random 32-byte hash that no block has; *seat* = a committee BLS key; *old point* = an RB at least 16 blocks behind the tip; *in-window* = one of the newest 4 blocks; *garbage signature* = 48 bytes that are not a BLS12-381 G1 point (`[0xFF; 48]`); *wrong signature* = another captured vote's valid signature; *DISCONNECTED* / *KEPT* = the node drops / keeps the LeiosNotify connection to net-rs (§4.4); *RSS* = resident memory. Every verdict matches the expectation registered before the runs.

**What this establishes.** w34 checked a vote's committee membership and signature but not its target, so a seat holder could grow every node's vote state without bound. w46 accepts the same votes but keeps only the 128 most recent points, which caps the state; the cost moves elsewhere, because each fabricated point evicts an honest one and lets old honest votes be counted again (T6, [`t6-run-record.md`](t6-run-record.md) §6.3). w47 refuses fabricated targets, old or not, by the window check. Signature errors are handled per build: w46 decodes the signature in the LeiosNotify codec and disconnects for a vote of any age; w47 unpacks it only at validation, so only a votable vote with a malformed signature disconnects.

**What is not established.** A real seat with a wrong signature and an unknown voter id with a valid signature are untested: A4–A6 used voter 65535, which has no seat. The cost of the fabricated flood on w46 is measured only together with the replay that follows it. A4–A6 rest on one run per build. rc-2026w48 is untested.

## 2. Risk assessment

Recorded in the [T12 report](../t12-report.md#risk-assessment).

## 3. Threat and scope

The threat model puts T12 with the inaction and nuisance attacks: invalid submissions "create computational overhead for validation but are quickly detected and discarded" ([threat model v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)). The Red Team summary adds that vote admission "must check both cryptographic validity and target context, while bounding retained state", and that malformed signatures and voter identifiers be tested separately.

A vote is three fields: the announcing RB hash, the voter id and a BLS signature over the hash alone, with no slot, epoch or EB hash ([`w34-vote-accumulation-report.md`](w34-vote-accumulation-report.md) §2). Any 32-byte value is therefore a signable target for a seat holder, and nothing in a vote expires. A vote can be invalid in three ways, each tested here:

| Way | Tested by |
|---|---|
| Target context: a target no node knows, or an old one | w34 vote flood; A2's fabricated flood |
| Signature that does not decode | A4 (old point), A5 (in-window point) |
| Signature that decodes but does not verify | A6 |

Valid votes sent again (replay, duplicates) are T6 ([`t6-run-record.md`](t6-run-record.md)); valid votes for competing targets are T7 ([`t7-run-record.md`](t7-run-record.md)).

Out of scope: a real seat with a wrong signature, an out-of-range voter id with a valid signature, rc-2026w48, and shared testnets.

## 4. Method

### 4.1 One run

Each run resets the proto-devnet: three Haskell block producers on the build under test, plus net-rs as the fourth pool (20 % stake, `NETRS_FORGE=1`). Genesis and stake are unchanged. Every run cycles a baseline (10 min, nothing armed), the attack and a recovery (nothing armed).

| Layout | Arms | Armed when | Attack / recovery |
|---|---|---|---|
| D2 | A2 | node1 has acquired votes for 20 points | 15 / 10 min |
| D3 | A3, A6, A4, A5 in that order | 20 points; each later arm after every node receives from net-rs again | A6 3 min, A4 2 min, A5 2 min, each followed by 3 min of recovery (A3 is T6) |

### 4.2 Arms

| Arm | net-rs sends | Voter |
|---|---|---|
| A2 | Each second: 130 votes for fabricated points, then 100 replayed old honest votes | net-rs's seat (voter 3) for the flood |
| A4 | One vote per message, garbage signature, old point | 65535 |
| A5 | One vote per message, garbage signature, in-window point | 65535 |
| A6 | An in-window vote carrying another captured vote's signature | 65535 |

Voter 65535 has never been seen by any node, so each copy reaches signature handling instead of being dropped as already known. The `vote-replay` behaviour that sends them is in leios-tools PR #126.

### 4.3 Measures

Both builds trace `LeiosVoteAcquired {rbHash, voterId}` only when they add a vote; a fabricated or invalid vote that is acquired has been counted and relayed.

| Id | Metric |
|---|---|
| M3 | CPU and RSS of each `cardano-node` from `ps` every 5 s: median and p95 per window, RSS slope |
| M4 | Certified / announcing points per window |
| M5 | Teardowns of net-rs connections, vote-caused (a vote error within 10 s of a sent test vote) and other |
| M6 | Test votes each node traced receiving from net-rs (`LeiosNotify.Remote.Receive.Votes`) |

### 4.4 Verdict rules (`t6t12_report.py`)

- **INCONCLUSIVE** if evidence is missing, the devnet was reused, the baseline certified nothing or too few test votes reached a node.
- **DISCONNECTED** if a node drops net-rs within 10 s of net-rs sending a test vote and logs a vote-caused error.
- **KEPT** if a node received at least 10 test votes and kept the connection.

A2's verdict is on its replay (T6). Its flood is read from the acquire and receive counts.

## 5. How to run it manually (no AI control)

### 5.1 One run

Each run resets the devnet and needs `T6T12_ALLOW_FORGE=1`, because net-rs forges as the fourth pool.

```bash
make -C proto-devnet t6t12 T6T12_BUILD=w47 T6T12_LAYOUT=d2 T6T12_ALLOW_FORGE=1   # A2, about 47 min
make -C proto-devnet t6t12 T6T12_BUILD=w46 T6T12_LAYOUT=d3 T6T12_ALLOW_FORGE=1   # A3, A6, A4, A5, about 50 min
python3 proto-devnet/scripts/t6t12_report.py --summary proto-devnet/t6t12-runs/<run_id>/ ...
```

Each run writes `report.md` and `report.json` to `proto-devnet/t6t12-runs/<run_id>/`. The knobs are those of [`t6-run-record.md`](t6-run-record.md) §5.3. The w34 vote flood is reproduced through the attack API, as in [`w34-vote-accumulation-report.md`](w34-vote-accumulation-report.md) §9.

### 5.2 Reading the report

For A4–A6 the arm section of `report.md` gives the verdict, the test votes each node received, and each vote-caused teardown with its time after the first test vote and its error text.

### 5.3 Inspect the traces by hand

```bash
B=proto-devnet/t6t12-runs/<run_id>/raw
# vote-caused teardowns of net-rs (port 4010) and their error
gzcat $B/node1.log.gz | grep '"Net.Mux.Remote.ExceptionExit"' | grep 4010 | \
  python3 -c 'import sys,json;[print(json.loads(l)["data"]["event"]["exception"][:160]) for l in sys.stdin]'
# test votes from voter 65535 that a node counted (expected: none)
gzcat $B/node1.log.gz | grep '"LeiosVoteAcquired"' | grep -c '"voterId":65535'
```

## 6. Results

### 6.1 w34: fabricated targets accumulate (2026-09-03)

net-rs, holding a committee key, signed votes for fresh random RB hashes. At 200 votes per tick every node acquired them: 12 → 129,012 acquired votes per node, with RSS rising from 160 MB to 310 MB (about 1.2 KB per vote) and no reclaim in the 70 s after disarm. At 10,000 per tick for 17 min, RSS grew 4.9–6.8 MB/min per node, about 1 GB per hour over the three. The nodes stayed up; restarting them is the only way to release the memory. Full report: [`w34-vote-accumulation-report.md`](w34-vote-accumulation-report.md).

### 6.2 A2's fabricated flood on w46 and w47 (D2, 3 runs per build)

| Run | Build | Fabricated votes received per node | Counted? | RSS slope, attack | Largest CPU increase | Attack certified |
|---|---|---|---|---|---|---|
| t042 | w46 | about 117,000 | every one | 2.3–4.4 | 47.8 | 50/50 |
| t043r2 | w46 | about 117,000 | every one | 1.6–3.3 | 46.9 | 33/33 |
| t043r3 | w46 | about 117,000 | every one | 2.1–4.3 | 47.2 | 36/36 |
| t042 | w47 | about 117,000 | none | 1.4–3.8 | 0.6 | 33/33 |
| t043r2 | w47 | about 117,000 | none | 1.3–2.1 | 0.4 | 37/37 |
| t043r3 | w47 | about 117,000 | none | 0.7–2.6 | 0.4 | 34/34 |

Legend: *Run* = the run id, the prefix of the run's archive; *Counted?* = acquired by every node (`LeiosVoteAcquired`); *RSS slope* = range over the three nodes of RSS growth during the attack, in MB/min; *Largest CPU increase* = the largest per-node median CPU increase, attack minus baseline, in % of a core, for the flood and the replay together; *Attack certified* = certified / announcing points in the attack window.

- **w46** acquires the whole flood. At w34's 1.2 KB per vote, 130 votes/s would grow RSS by about 9 MB/min; the slope was 1.6–4.4 MB/min, close to w47's 0.7–3.8 MB/min, and w47 acquires nothing. The 128-point bound (#2367) caps the state: the w34 growth does not recur. The flood's 130 new points per second evict the oldest 130, so every old honest vote replayed after it is counted again; that cost, about 47 % of a core per node, is reported under T6.
- **w47** refuses every fabricated vote by the window check, before it unpacks or verifies it. Median CPU moved by at most 0.6 points. On w47 median RSS kept rising after disarm, and w47 D1 runs with no flood show −2.3 to +3.3 MB/min, so the slope is not tied to the flood.

### 6.3 Signatures: A4, A5, A6 (D3, 1 run per build)

| Arm | net-rs sent | w46 | w47 |
|---|---|---|---|
| A6 | In-window votes carrying another vote's signature, 3 min | KEPT: 1,790 received per node, none acquired | KEPT: 1,800 received per node, none acquired |
| A4 | Garbage signature, old point, 2 min | DISCONNECTED: 9–10 drops per node, first 0.57 s after arming | KEPT: 120 received per node, none acquired |
| A5 | Garbage signature, in-window point, 2 min | DISCONNECTED: 10 drops per node, first 0.49 s after arming | DISCONNECTED: 10 drops per node, first 0.64 s after arming |

Legend: *received* = test votes a node traced receiving from net-rs (M6); *drops* = LeiosNotify connections from net-rs that the node closed with a vote error (M5).

- **A4 and A5, garbage signatures.** After each drop net-rs reconnected, and its next garbage vote dropped it again. Each drop was on LeiosNotify (mini-protocol 18), traced as `Net.Mux.Remote.ExceptionExit`, with these errors:
  - w47: `LeiosNotifyMalformedVote (MkLeiosVote {announcingRbHash = 7fb1f8c4…, voterId = LeiosSeatId {leiosSeatIndex = 65535}, voteSignature = MkLeiosSignatureBytes {leiosSignatureBytes = "\255\255…"}})`;
  - w46: `DecoderFailure (LeiosNotify … LeiosVote) ServerHasAgency (SingBusy) (DeserialiseFailure 91 "SigDSIGN BLS12381DSIGN: deserialisation failed (BLST_BAD_ENCODING)")`.
  w46 fails in the codec, before it traces the receive, so its received count is 0. w47 reported the malformed signature of voter 65535, so it reads the signature before, or without, checking the seat.
- **A6, wrong signature.** A well-formed signature that does not match the vote is dropped silently on both builds; the sender stays connected.
- **Cost.** The largest per-node median CPU increase was 0.6–0.8 % of a core on w46 and 0.2–0.8 on w47, and every announcing point was certified in every window. Neither D3 run had any other teardown.
- **Classifier fix after the w46 run.** The classifier first returned INCONCLUSIVE for w46 A4 and A5: its vote-error pattern expected the word "signature" in w46's decode error, a wording guessed before any w46 run. The rule is unchanged (a drop within 10 s of a sent garbage vote, with a vote error); the pattern now also matches `SigDSIGN` and is tested against the real line. Re-classifying all bundles changed only these two verdicts. The first classification is kept in the w46 D3 archive as `report.pre-fix.md`.

## 7. Evidence

[`evidence/`](./) holds one archive per run. Each holds `attempt.json`, `report.json` and `report.md`, `raw/ps.jsonl` (CPU and RSS samples), `raw/netrs.log.gz` and `raw/cluster-events.jsonl.gz` (net-rs's sent votes) and, for D3, the filtered node logs `raw/node<i>.log.gz`.

| Evidence | Build | Arms |
|---|---|---|
| [`w34-vote-accumulation-report.md`](w34-vote-accumulation-report.md) | w34 | vote flood (2026-09-03) |
| [`t042-w46-d2-20261130T220401Z`](t042-w46-d2-20261130T220401Z.tar.gz) | w46 | A2 |
| [`t043r2-w46-d2-20261130T233745Z`](t043r2-w46-d2-20261130T233745Z.tar.gz) | w46 | A2 |
| [`t043r3-w46-d2-20261201T011233Z`](t043r3-w46-d2-20261201T011233Z.tar.gz) | w46 | A2 |
| [`t042-w47-d2-20261130T211935Z`](t042-w47-d2-20261130T211935Z.tar.gz) | w47 | A2 |
| [`t043r2-w47-d2-20261130T225139Z`](t043r2-w47-d2-20261130T225139Z.tar.gz) | w47 | A2 |
| [`t043r3-w47-d2-20261201T002356Z`](t043r3-w47-d2-20261201T002356Z.tar.gz) | w47 | A2 |
| [`t048-w46-d3-20261201T024304Z`](t048-w46-d3-20261201T024304Z.tar.gz) | w46 | A6, A4, A5 (and T6's A3); with `report.pre-fix.*` |
| [`t048-w47-d3-20261201T015819Z`](t048-w47-d3-20261201T015819Z.tar.gz) | w47 | A6, A4, A5 (and T6's A3) |

Legend: *archive* = `evidence/<name>.tar.gz`, named after the run id, build, layout and start time (UTC).

## 8. Open items

1. **A real seat with a wrong signature.** A4–A6 used voter 65535, which has no seat, so the tests do not separate a bad signature from an unknown seat, and do not test a seat holder signing garbage under its own id.
2. **An out-of-range voter id with a valid signature** is untested.
3. **One run per build** for A4–A6.
4. **Retained state is measured by RSS only.** No Haskell metric exposes the vote-state cardinality on these builds.
5. **rc-2026w48** is untested; it disconnects peers that send old votes (`Consensus.LeiosPeer.VoteTooLate`).
6. **The fabricated flood's own cost on w46** is not separated from the replay it enables.

## 9. Next steps

1. Add arms for a real seat with a garbage signature and with a wrong signature, and for an out-of-range voter id with a valid signature; run D3 three times per build.
2. Run the fabricated flood on w46 without the replay, to measure its own cost.
3. Repeat on rc-2026w48 once a devnet can sync it.

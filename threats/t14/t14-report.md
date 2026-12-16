# Threat T14: Include invalid certificate in RB, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: September–October 2026; final report: 10
December 2026

## Abstract

T14 tests whether a block producer can get honest nodes to adopt a ranking
block (RB) that carries an invalid Leios certificate, or to spend excessive
work rejecting it. The Red Team built four forged-certificate variants into
net-rs and ran each three times, on a fresh proto-devnet each time, against
unmodified Haskell nodes (`cardano-node` w38), between 24 September and 1
October 2026. In total, 27 distinct forged-certificate blocks reached
honest-ledger validation. Every one was rejected with
`LeiosInvalidCertificate`, and none was adopted.

This is a negative finding. Each variant was rejected at a different stage of
the certificate check: a wrong-length signer bitmap at the length check
(`MalformedSigners`), a bitmap naming no committee member at the weight check
(`InsufficientWeight`), and the two aggregate forgeries at the signature check
(`InvalidSignature`). A forged certificate therefore costs an honest node at
most one aggregate signature verification per block. That cost was not
measured. Garbage or zero aggregate signatures were not tested.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Low**

Mitigation: **none**; status: **not needed**. The Haskell ledger's certificate
check rejected every tested variant before adoption; no node change is needed.

Impact was assessed as low because no forged-certificate block was adopted. Each
one cost the honest nodes at most one aggregate verification, and it cost the
attacker its own block. The resource cost under repeated attack was not
measured, so the rating rests on this per-block bound, not on a measured CPU or
throughput figure.

Effort was assessed as low because any pool with block-production stake can
attempt it with modified forging code, on every certifying block it wins.

## Attacks

The threat model lists T14 under inaction and nuisance: a producer includes an
invalid certificate in an RB, with lower throughput and resource waste as the
effect, stake for block production as the resource, and certificate
verification as the mitigation ([threat model
v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)).
The model expects such submissions to be "quickly detected and discarded".

The on-chain certificate is a pair: a `signers` bitmap over the voting
committee, one bit per seat, and a 48-byte aggregate BLS signature over the hash
of the RB that announced the endorser block (EB). The ledger accepts the bitmap
only at its exact length of ⌈committee size / 8⌉ bytes, drops any bit beyond
the committee, requires the named seats to carry enough weight, and then checks
the aggregate against the named members' keys.

The local proto-devnet ran three Haskell block producers holding 80 % of the
stake and net-rs as a fourth pool with 20 %. The committee had four seats, so a
valid bitmap is one byte. net-rs forged its certificates in four ways:

| # | Variant | Forged certificate | Bitmap |
|---|---|---|---|
| 1 | `single-bls-cert` | all four seats claimed; aggregate is net-rs's own vote signature only | `0xf0` |
| 2 | `wrong-len-cert` | bitmap one byte too long; signature otherwise honest | `[0xf0, 0x00]` |
| 3 | `wrong-context-cert` | aggregate signed over the wrong RB hash, all four seats claimed | `0xf0` |
| 4 | `non-member-cert` | only bits beyond the committee set | `0x0f` |

Legend: *bitmap* = the certificate's `signers` byte array on the four-seat
devnet committee; `0xf0` names all four seats.

Variant 1 is also the [T15](../t15/t15-report.md) test. A certificate can only
appear in the RB that directly extends the RB announcing a certifiable EB, so a
forged certificate reaches the honest ledger only when net-rs wins that slot. To
get its forged blocks that far, net-rs skipped its own pre-publication
certificate check. The T15 runs first exposed a net-rs bug: net-rs could forge
in the same slot as its parent, so honest nodes rejected the header before
reaching the certificate. It was fixed before the runs reported here.

Each variant ran three times, each on a fresh devnet with fresh transaction
inputs, for up to an hour (`SMOKE_FRESH=1 SMOKE_COUNT=2400 SMOKE_TIMEOUT=3600
make smoke` with `NETRS_BEHAVIOUR=<variant>`). Forged blocks were counted from
the honest nodes' `InvalidBlock` rejections, not from net-rs's forge attempts:
net-rs attached a forged certificate to 200–330 blocks per wrong-length run, but
most rode its own orphaned forks, which no honest node fetched.

## Normal behaviour

An honest certificate passes all four checks and its RB is adopted. Throughout
the attack runs the three Haskell pools kept certifying their own EBs: in the
wrong-length runs they produced 14–18 certificates and settled 519–966
transactions per run. The smoke gate reported FAIL on these runs, as expected:
its RB-adoption and tip-miss thresholds measure honest operation, and net-rs's
rejected blocks raised its tip-miss rate (for example 25 %, 16 % and 30 % in
the wrong-length runs, against a 15 % gate).

## Behaviour under the attack

| Variant | Run 1 | Run 2 | Run 3 | Delivered blocks | Verdict on all three honest nodes | Adopted |
|---|---:|---:|---:|---:|---|---:|
| 1 `single-bls-cert` | 2 | 3 | 2 | 7 | `InvalidSignature` | 0 |
| 2 `wrong-len-cert` | 3 | 2 | 4 | 9 | `MalformedSigners` | 0 |
| 3 `wrong-context-cert` | 3 | 1 | 3 | 7 | `InvalidSignature` | 0 |
| 4 `non-member-cert` | 2 | 2 | 0 | 4 | `InsufficientWeight` | 0 |

Legend: each run cell and *delivered blocks* count distinct net-rs blocks with a
forged certificate that the honest nodes fetched and validated, from their
`InvalidBlock` rejections; *adopted* = forged-certificate blocks that entered
any honest node's chain. The variant 1 runs are the T15 runs, counted once.

All 27 delivered blocks were rejected, and none was adopted. No run produced a
certificate rejection unrelated to the forgery, and no net-rs block collided
with its parent's slot. The third non-member run delivered nothing: net-rs
logged 160 forged-certificate blocks, but a 26 % tip-miss rate orphaned them
before any honest node fetched one. That run adds no rejection evidence.

Representative rejections, one per verdict, as all three honest nodes logged
them:

```
LeiosInvalidCertificate (… bitFieldBytes = [0xf0, 0x00] …) MalformedSigners
LeiosInvalidCertificate (… bitFieldBytes = [0x0f]       …) InsufficientWeight
LeiosInvalidCertificate (… bitFieldBytes = [0xf0]       …) InvalidSignature
```

The order of the verdicts shows where the work stops. A wrong-length bitmap is
rejected by a length comparison, before any BLS work. A bitmap naming no member
passes the length check, keeps zero weight once the out-of-range bits are
dropped, and is rejected before the aggregate is checked. The two signature
forgeries pass both gates, and the node rebuilds the named members' aggregate
key and runs one pairing check before rejecting.

## Discussion

The tested checks held. The ledger rejected each defect at the earliest stage
that could detect it, failed the whole RB, and adopted none. The attacker paid
with its own block every time, which matches the threat model's expectation
that invalid submissions waste the attacker's own eligibility.

The wrong-context result is over-determined. A single adversary holds only its
own BLS key, so its wrong-hash aggregate also mismatches the four seats it
claims. The `InvalidSignature` verdict therefore has two causes. Binding to the
message alone was isolated only in a one-member net-rs unit test, where the
named signer is the real signer; on a live multi-seat committee such a
certificate cannot be built, because honest voters sign only the real hash.

Three things remain untested:

- **Malformed aggregate points.** No variant replaced the 48-byte aggregate with
  zero or random bytes under an honest bitmap, so the rejection path for an
  invalid curve point was not exercised.
- **A certificate on a block that has no certifiable EB.** This was out of
  scope for these runs.
- **Cost under repeated attack.** The runs show where rejection stops, not what
  it costs. A measurement would compare CPU use, validation latency, queue
  growth, honest certification throughput and recovery against a matched
  baseline while a producer delivers invalid certificates repeatedly.

The delivered counts are small because a forged certificate can only travel in
the one RB that certifies a given EB. Even a producer that won every such slot
would force at most one aggregate verification per RB.

## Results

The recorded T14 result is **negative on w38**: 27 distinct blocks carrying
four kinds of invalid certificate reached the honest Haskell ledger across 12
fresh proto-devnet runs, and all 27 were rejected at the length, weight or
signature check, with none adopted. Rejection cost is bounded by one aggregate
verification per block but was not measured. The node logs from these runs were
not archived, so the counts rest on the run record written at the time.

The [detailed run record](evidence/t14-run-record.md) contains the per-variant
method, the run tables, the caveats and the open items. The
[wrong-length record](evidence/wrong-len-cert-results.md) gives per-run slots,
forge counts and the reasoning behind the smoke gate's FAIL banner.

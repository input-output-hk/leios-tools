# Threat T15: Forge certificate without quorum, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: September 2026; final report: 10 December
2026

## Abstract

T15 asks whether a certificate can claim a quorum it does not have. The Red Team
cannot test the strength of BLS cryptography. It tested the implementation
property the defence depends on: that the ledger checks the aggregate signature
against the committee members the certificate names, instead of trusting the
weight the signer bitmap claims. A net-rs pool holding 20 % of the stake forged
certificates that named all four committee seats but carried only its own
signature. In three fresh proto-devnet runs against unmodified Haskell nodes
(`cardano-node` w38) on 24–25 September 2026, seven such blocks reached the
honest ledger. All seven were rejected with `InvalidSignature`, and none was
adopted.

This is a negative finding. The aggregate is bound to the named signers, so a
single key cannot pass as a quorum. This is an implementation check, not a
proof of BLS security, and it does not cover genuine signatures from stolen
committee keys ([T32](../red-team-threat-model-summary.md#t32-silently-accumulate-bls-keys-to-forge-certificate)).

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Low**

Mitigation: **none**; status: **not needed**. The Haskell ledger's certificate
check binds the aggregate signature to the named signers and rejected every
forged quorum; no node change is needed.

Impact was assessed as low because no forged certificate was adopted. Each
attempt cost the honest nodes one aggregate verification and cost the attacker
its own block.

Effort was assessed as low for the tested forgery, which any pool with
block-production stake can attempt with modified forging code. A forgery that
would verify needs either a break of BLS or a quorum of stolen keys, neither of
which this report assesses.

## Attacks

The threat model lists T15 next to [T14](../t14/t14-report.md): forging a
certificate without quorum, with manipulated transaction inclusion as the
effect, a cryptographic attack as the resource, and strong BLS cryptography as
the mitigation ([threat model
v0.6](https://github.com/input-output-hk/ouroboros-leios/blob/70939284d2fec98cd489a41a83072e0cd148b205/docs/threat-model.md)).

The on-chain certificate pairs a `signers` bitmap, one bit per committee seat,
with a 48-byte aggregate BLS signature over the hash of the ranking block (RB)
that announced the endorser block (EB). If the ledger computed quorum from the
bitmap alone, one key could claim the whole committee.

The local proto-devnet ran three Haskell block producers holding 80 % of the
stake and net-rs as a fourth pool with 20 %; the committee had four seats. The
`single-bls-cert` behaviour made net-rs forge each certificate it carried:

- `signers` set to all four seats (`0xf0`), which clears the weight check;
- the aggregate set to net-rs's own valid vote signature over the announcing RB
  hash, built with the real aggregator so it is byte-identical to an honest
  one-signer certificate.

That leaves one check between the block and adoption: whether the aggregate
verifies against the four named keys. A certificate can only appear in the RB
that directly extends the RB announcing a certifiable EB, so the forgery reaches
the honest ledger only when net-rs wins that slot. Three runs, each on a fresh
devnet with fresh transaction inputs, ran for up to an hour (`SMOKE_FRESH=1
SMOKE_COUNT=2400 SMOKE_TIMEOUT=3600 make smoke` with
`NETRS_BEHAVIOUR=single-bls-cert`). Forged blocks were counted from the honest
nodes' `InvalidBlock` rejections, not from net-rs's logs.

The first attempts never reached the certificate check. net-rs could forge in
the same slot as its just-adopted parent, and the honest nodes rejected those
headers (`UnexpectedSlotNo`) before validating the body. This was a net-rs bug,
not a node defect. It was fixed before the three runs, which had no slot
collisions.

## Normal behaviour

An honest certificate names the members whose votes form its aggregate, passes
every check, and its RB is adopted. The three Haskell pools kept certifying
their own EBs throughout the attack runs. net-rs's rejected blocks raised its
own tip-miss rate to 16 %, 14 % and 8 % in the three runs.

## Behaviour under the attack

| Run | Delivered blocks | Verdict on all three honest nodes | Adopted | Slot collisions |
|---|---:|---|---:|---:|
| 1 | 2 | `InvalidSignature` | 0 | 0 |
| 2 | 3 | `InvalidSignature` | 0 | 0 |
| 3 | 2 | `InvalidSignature` | 0 | 0 |
| Total | 7 | all rejected | 0 | 0 |

Legend: *delivered blocks* = distinct net-rs blocks carrying the forged
certificate that the honest nodes fetched and validated, from their
`InvalidBlock` rejections; *adopted* = forged-certificate blocks that entered
any honest node's chain; *slot collisions* = net-rs blocks forged at a slot no
later than their adopted parent's.

Every certificate rejection in the three runs was this forgery. Each honest node
fetched the block, then rejected it during ledger validation:

```
LeiosInvalidCertificate
  (LeiosCert { leiosCertSigners   = BitField { bitFieldBytes = [0xf0] }
             , leiosCertSignature = SigBLS12381 "7bd8a214…" })
  … InvalidSignature
```

The ledger rebuilt the aggregate public key of the four named seats, and the
one-key aggregate did not verify against it.

## Discussion

The test separates the claimed weight from the signatures behind it. The
forgery passed the length and weight checks by design, so the rejection can
only come from the aggregate check. The ledger does not accept a certificate on
its bitmap alone.

The same runs form variant 1 of [T14](../t14/t14-report.md), where they sit
beside three other invalid certificates. T14's wrong-context variant also ends in
`InvalidSignature`, and on this four-seat committee it shares this test's
signer-set mismatch.

The test does not reach the cryptography the threat model names. A forged
certificate that verifies would need a BLS break or genuine signatures from a
quorum of committee keys. The second case is
[T32](../red-team-threat-model-summary.md#t32-silently-accumulate-bls-keys-to-forge-certificate),
out of scope for the Red Team. The forgery is worth repeating as a regression
test whenever the committee or the certificate encoding changes.

## Results

The recorded T15 result is **negative on w38**: across three fresh
proto-devnet runs, seven blocks whose certificates claimed the full committee
with a single key reached the honest Haskell ledger, and all seven were rejected
with `InvalidSignature`, with none adopted. The node logs from these runs were
not archived, so the counts rest on the run record written at the time.

The [detailed run record](evidence/t15-run-record.md) contains the method, the
per-run table with tip-miss rates, and a full rejection trace.

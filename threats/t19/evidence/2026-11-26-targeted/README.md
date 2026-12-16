# T19 targeted local test evidence — 26 November 2026

This bundle accompanies the [T19 final report](../../t19-report.md).
It contains public signed transactions and magazines, release records,
Piranha logs, the recorded canonical Haskell block sequences, and the target
endorser block manifests and transaction closures. No signing keys are included.

`attack/` is the certificate-omission arm. `control/` is the honest
certificate arm. Each `canonical-blocks.cborseq` contains the adopted node1
chain from genesis through the tip recorded in `verify-final.json`. The
`haskell-adoption.json` file retains the matching adoption log record from
each of the three Haskell nodes. `haskell-parent-forge.json` retains the
honest producer's `TraceForgedBlock` line for the EB-announcing parent. The
target EB manifest and closure are raw
bytes from node1's Leios SQLite store. The large original databases and full
Haskell logs remain in the local run directories, outside this repository.

From this directory, verify the published files against their SHA-256 checksums:

```bash
shasum -a 256 -c SHA256SUMS
```

In a full repository checkout, the offline verifier also checks parent links,
target EB contents, certificate flags and transaction positions. Run from the
repository root:

```bash
python3 threats/t19/evidence/2026-11-26-targeted/verify_bundle.py --repo .
```

It uses the checkout's `proto-devnet/scripts/interop_audit.py` CBOR parser.
Add `--cardano-cli /path/to/leios/cardano-cli` to recompute the signed
transaction IDs. The historical check used the w43 binary recorded in
`source-revisions.json`. The `discarded/` directory holds records for the two
excluded control windows.

The control's A was generated before its certificate-bearing child, but its
transaction ID was not captured in Piranha's free pool at that decision. Its
later on-chain settlement followed an explicit rebroadcast after V applied.

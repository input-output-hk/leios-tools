# T18 magazine local evidence, 2026-11-27

This is the successful fresh four-pool proto-devnet run at Piranha slot 446.
`fixtures/A.mag` contains one private signed attacker transaction;
`fixtures/V.mag` contains one signed victim transaction submitted through Haskell.
No signing keys or full node databases are included.

`insertion.json` records Piranha changing its EB candidate from `[V]` to
`[A, V]`. `observer/canonical.cborseq.gz` contains the adopted announcing RB,
immediate certifying child RB, and one later RB from Haskell node1. The EB
manifest, bounds, transaction bodies, adoption events, and queried ledger
outputs are under `observer/`. `run/` preserves configuration, generated BT,
transaction IDs, submission result, and the selected leadership window.
Absolute `/private/tmp` paths in those records describe the original run.

Check the archived files from this directory:

```sh
shasum -a 256 -c SHA256SUMS
```

The [saved verification result](verification.json) records the adopted block
hashes, the positions of both transactions and the ledger output checks.
The [T18 report](../../t18-report.md) explains the result and its limits.

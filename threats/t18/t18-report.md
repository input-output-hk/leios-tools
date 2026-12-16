# Threat T18: Insert or replace transactions in EB, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: November 2026; final report: 27 November 2026

## Abstract

T18 tests whether an adversarial endorser-block producer can put its private
transaction immediately before a chosen victim transaction. Such control could
enable maximal extractable value (MEV) if the transactions affect an economic
opportunity.

On 27 November 2026, one local proto-devnet attempt **passed**. Piranha changed
its ordinary endorser-block (EB) candidate from the victim transaction alone to
attacker-then-victim. A Haskell ranking block (RB) certified the EB; the Haskell
observer adopted the chain and reported outputs from both transactions in its
ledger. The self-transfers establish the certified EB body order and both ledger
outputs, not economic profit.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Low**

Mitigation: **none**; status: **not needed**. Protection against insertion
belongs at the application layer.

Impact is assessed as low as this is classical MEV Self-transfers settled after
their order changed. The financial impact remains unquantified because the
experiment did not measure attacker profit or victim loss.

Effort is assessed as low because this is a simple mechanism, executable by any
block producer.

## Experimentation

### Mechanism and tooling

The runner creates one signed self-transfer for the attacker and one for the
victim, then records them in separate one-transaction magazines. It submits only
the victim transaction through Haskell. Piranha reads the attacker magazine
privately and, at its selected leader slot, inserts that transaction immediately
before the victim transaction in its endorser block (EB). Piranha's ranking
block (RB) announces the EB; a later RB must certify it for the Haskell ledger
to apply its transactions. This exercise tx insertion.

The [saved evidence](evidence/2026-11-27-magazine-local/README.md) contains the
two signed transaction magazines, Piranha's insertion record, the observer's
canonical RB segment and EB body, adoption and ledger queries, run inputs,
verifier result, and checksums. No signing keys or full node databases are kept.

### Recorded settings

- Fresh four-pool proto-devnet, standard 80% Haskell / 20% Piranha stake split,
  network magic 164, Leios w43 Haskell binaries. The private checkout was
  `1acab82cb35f9fe7dd50448ae8efee65ef56b4ed`; the public `leios-tools` checkout
  was `e5ad1fe6404278b38ab0c9bc759bfb3236e52332`, both with uncommitted changes.
- The test runner built one valid signed transaction in each magazine from
  separate funded wallets. `A.mag` was private to Piranha's behaviour. Only
  `V.mag` was submitted through Haskell node1. Piranha's own transaction rate
  and RB transaction capacity were zero; background flooding was disabled.
- Attacker transaction `A`: ledger ID
  `0b894f1f3e52716a878319e57fb984a2b01b24e8a89af4ad5898514f760aecbf`; wire ID
  `bd4526573dcc419a2f54899f706f5e3c3fd6da6a67bd3e1cd70cf4d471170542`.
- Victim transaction `V`: ledger ID
  `2a319176ae6e8e007e3d5d90c31642befb7353090bac5f70dcca11e8cbfdbd7d`; wire ID
  `5d0223e70039be9f702e5921df883bd4c1a3b6bc89e2f188e196005cfff6a3af`.

The saved [plan](evidence/2026-11-27-magazine-local/run/plan.json),
[magazine metadata](evidence/2026-11-27-magazine-local/run/magazines.json), and
[resolved behaviour](evidence/2026-11-27-magazine-local/run/t18-run.toml)
identify the exact inputs. The behaviour was limited to Piranha's leader
slot 446. Its next own leader slot was 600, leaving time for a Haskell RB to
certify the EB.

### Measurements

The producer's insertion record names the ordinary candidate, constructed EB,
attacker and victim transaction identities, announcing RB, and EB hash. The
independent Haskell observer capture contains the adopted RB bytes, parent
links, EB manifest and complete transaction bodies, chain-adoption events, and
ledger queries for both declared outputs. The offline verifier compares these
bytes with the two signed magazines and checks the EB order, child certificate
presence and structure, and the RB header flag. It does not independently verify
the certificate signature. Haskell adoption and ledger output queries
corroborate application. Checksums bind the saved bundle.

The capture includes one Haskell observer and one RB after the certifying child.
Those are the observation bounds; they are not a count of all network adopters
or a claim of durable finality.

## Normal behaviour

The ordinary EB candidate in this same production attempt contained only the
victim transaction. Without the insertion action, that candidate would not
contain the private attacker transaction. The saved record establishes the
candidate before modification; no separate unsuppressed control run was made. A
later certificate-bearing child RB is the path by which this EB's transactions
are applied.

## Behaviour during and after insertion

1. At 10:58:13 UTC, the runner submitted only victim transaction `V` from
   `V.mag` to Haskell node1 at slot 440, six slots before Piranha's target slot.
   The submission succeeded; the Haskell tip was slot 368. See
   [submission record](evidence/2026-11-27-magazine-local/run/V-submission.json).
2. At slot 446, Piranha's ordinary EB candidate contained `[V]`. The
   `insert-eb-transaction-before` behaviour read private `A.mag` and produced
   `[A, V]`. Piranha's RB
   `04abc5092548b55f80ce92b133916b2c6572eccda492bc8308aaceb098cda6d0` announced
   EB `b56c92bc8d5d81b40475ea537e40844263c3ae3e75d4b19ce9ba8177c8385e2d`. See
   [insertion record](evidence/2026-11-27-magazine-local/insertion.json).
3. Haskell node3 forged the immediate child RB at slot 467, hash
   `e830911aaa06afe1528f44a8ca5e8b41bc37e1b4e7e3ee2ea3fdcb948c90de64`, carrying
   the EB certificate. Haskell node1 adopted both RBs. Its saved EB body
   contains `A` at index 0 and `V` at index 1. A later adopted RB at slot 479
   gives one confirmation.
4. Independent Haskell ledger queries found the declared output of each
   transaction unspent at capture time. The
   [verification result](evidence/2026-11-27-magazine-local/verification.json)
   is `PASS` with `ledger_outputs_checked: true`.

## Discussion

The saved Haskell node1 capture shows adoption of Piranha's announcing RB at
slot 446, its certificate-bearing child RB at slot 467, and one later RB at
slot 479. The certified EB contains **attacker transaction A** immediately
before **victim transaction V**, and node1's ledger query found both declared
outputs. Only node1's chain was captured, with one later RB; adoption by the
other two Haskell nodes and longer-term finality were not measured.

The observed change from the ordinary candidate to the certified EB establishes
producer control over the relative position of the chosen attacker and victim
transactions. That is the ordering step relevant to MEV. Both transactions were
self-transfers. Estimating attacker gain, victim financial loss, or
application-specific price effects is outside this report's scope. It tests
insertion only; replacing a transaction was not exercised. The magazine workflow
accepts testnet inputs, but the reported observation is local.

Both checkouts contained uncommitted changes, so their revision hashes identify
the base source revisions only. The saved configurations and behaviour tree
record the run inputs.

### Checking the saved evidence

The
[archived verification result](evidence/2026-11-27-magazine-local/verification.json)
records the transaction positions, adopted block hashes and ledger checks. To
check the archived files, run the following command in the
[evidence directory](evidence/2026-11-27-magazine-local/).

```sh
shasum -a 256 -c SHA256SUMS
```

## Results

The local T18 attempt passed: Piranha changed its EB candidate from a single
victim transaction to attacker-then-victim; the Haskell observer adopted the
announcing RB and immediate certifying child, retained that order in the EB, and
reported both transaction outputs in its ledger. One later RB was captured. The
experiment establishes insertion and certified EB body order for this run. It
does not measure MEV profit or test replacement or testnet behaviour.

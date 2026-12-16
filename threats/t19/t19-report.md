# Threat T19: Omit available EB certificate and fill RB with own transactions, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: November 2026; final report: 3 December 2026

## Abstract

T19 examines whether a ranking-block (RB) producer can omit an available
endorser-block (EB) certificate to place its own transaction ahead of one
already in the EB. That ordering could create an opportunity for maximal
extractable value (MEV).

On the local proto-devnet, Piranha omitted a verified certificate and included
its chosen transaction in RB 13. All three Haskell nodes adopted that block and
applied the victim transaction in RB 14. In a separate control run, Piranha
included the certificate and the victim transaction was applied in RB 12. The
attacker transaction was rebroadcast later, which limits the comparison. The
self-transfers demonstrated control over transaction order. The experiment did
not measure attacker profit or victim loss.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Low**

Mitigation: **none**; status: **open**. Transactions alongside certificates and
counting certification in pool performance are proposals in the threat model,
not in any release.

Impact is assessed as low as this is classical MEV, inherently bound to Leios
protocol. The victim self-transfer was delayed and applied in the next ranking
block. The financial impact remains unquantified because the experiment did not
measure attacker profit or victim loss.

Effort is assessed as low because this is a simple mechanism, which every block
producer can execute.

## Experimentation

### Mechanism and recorded settings

In the tested build, a ranking block could carry an EB certificate or include
transactions directly. Including the certificate applied the transactions in the
announced EB. Omitting it left the producer free to include its own transaction
while transactions in the EB waited for another opportunity. Piranha produced
the child RB in both runs. A Haskell node produced the parent RB and announced
the target EB.
[T19 threat model](https://github.com/input-output-hk/ouroboros-leios/blob/18249e72f76b576281f42439855cbb062a682546/docs/threat-model.md#value-extraction-mev)

Each run used a fresh four-pool proto-devnet with the same leadership rules.
Piranha held 20% of the stake and the three Haskell pools held 80%. Each run
used two signed self-transfers from separately funded wallets. Throughout the
report, `A` is the chosen attacker transaction and `V` is the chosen victim
transaction.

In both runs, the honest EB contained eight transactions, with `V` last (index
7). Piranha held `A` in a one-transaction private magazine. Replay was initially
paused and ordinary outgoing transaction gossip was disabled. The background
Haskell transaction load was stopped after Piranha observed the certificate
candidate and just before `A` was released.

### Measurements

Piranha recorded whether it had a valid certificate candidate for the specific
EB. The Haskell records show which child RB the nodes adopted, whether it
carried the certificate, and where each transaction was applied. Both runs
recorded voting stake of 90 trillion against a threshold of 67.5 trillion. The
[recorded identifiers](#recorded-identifiers) give the full transaction and
block hashes for each run.

## Normal behaviour

In the control run, `V` was submitted at 09:13:53 UTC (slot 319). Haskell node3
forged RB 11 at slot 334 and announced the EB containing `V`. Piranha verified a
certificate candidate. At 09:14:22, while `V` was still unapplied, the
background load stopped and normal block production continued. Piranha generated
`A` at 09:14:23.

Piranha included the certificate in its immediate child, RB 12 at slot 365. That
applied `V` from the EB. Under the build's rules, a certificate-bearing RB
carried no direct transactions. The logs show that `A` had been generated, but
its presence in Piranha's pool at the time RB 12 was built was not recorded. The
pool later reached zero without `A` appearing in the intervening EB.

The same signed `A` was rebroadcast to Haskell at 09:16:36 UTC, after `V` had
already been applied. It appeared in RB 22 at slot 538. All three Haskell nodes
agreed through block 32, ten blocks after `A`.
[Control trace](evidence/2026-11-26-targeted/control/verify-final.json)

Two earlier control windows were excluded. At slot 326, Piranha's block-10
production gate was still closed. At slot 603, a reused magazine cursor had
prevented `A` from being generated before the certificate-bearing block.
[Discarded control records](evidence/2026-11-26-targeted/discarded/)

## Behaviour during and after certificate omission

In the omission run, `V` was submitted at 08:52:27 UTC (slot 305), after the
preceding RB. Haskell node2 forged RB 12 at slot 320 and announced the EB
containing `V`. By 08:52:56, Piranha had assembled and verified a certificate
candidate while `V` was still unapplied. The background load then stopped.
Piranha generated `A` at 08:52:57 following its release at a replay rate of two
transactions per second.

Piranha forged the immediate child, **RB 13 at slot 371**, with `A` at index 0
and no certificate. Instrumentation verified the candidate before production and
recorded the certificate bytes and the valid result for that candidate after the
block was produced.
[Instrumentation](evidence/2026-11-26-targeted/certificate-instrumentation.patch)

Haskell's **RB 14 at slot 374** included the same `V` directly at index 7. All
three Haskell nodes adopted the same parent-linked chain. Each recorded `A` and
`V` exactly once, in that order, through block 25, eleven blocks after `V`.
[Omission trace](evidence/2026-11-26-targeted/attack/verify-final.json)

## Discussion

The producer chose `A` before release, and `V` was identified before submission.
The verified candidate and the adopted child block show that the producer had
the option to certify the EB containing `V` and instead placed its own
transaction first. This occurred with 20% of the local stake. On a live network,
omission alone would not reveal whether the producer received enough votes in
time.

The control establishes what happened to `V` when Piranha included the
certificate. The logs do not establish that `A` was still in Piranha's pool when
it built RB 12, and `A` reached the chain only after rebroadcast. The control
therefore does not provide a fully matched comparison of transaction order
between the runs.

The threat model also describes defensive omission. It credits the pool for RB
production and assigns no direct performance penalty for omitting a certificate.
Lost fees affect the shared epoch reward pot. The experiment did not measure
those incentives, changes in throughput or fees, or economic payoffs. Both
transfers were eventually included. The observed ordering does not establish
permanent transaction loss or a consensus-safety failure.

### Checking the saved evidence

The [evidence bundle](evidence/2026-11-26-targeted/) contains the signed
transactions, Piranha logs, node1's canonical block bytes and target EB,
adoption records and derived traces for all three Haskell nodes, and SHA-256
checksums. The full Haskell databases and logs were retained in the local run
directories. [Evidence inventory](evidence/2026-11-26-targeted/README.md)

The offline verifier checks hashes, parent links, EB membership and transaction
positions. Run it from the repository root.

```sh
python3 threats/t19/evidence/2026-11-26-targeted/verify_bundle.py --repo .
```

The optional `--cardano-cli /path/to/the/w43/cardano-cli` argument also
recomputes the signed transaction IDs. The verifier reads the candidate's
signature-verification result from the Piranha evidence. It does not
independently verify the signature. The local release build passed, and the
`net-node` suite reported 247 tests passed and one ignored.

### Recorded identifiers

| Run      | Item                     | Full hash                                                          |
| -------- | ------------------------ | ------------------------------------------------------------------ |
| Omission | Attacker transaction     | `b18673c01fd7c748d3011c0d8c89bb7b7cac57314c5f57a4c819dc7e50cee920` |
| Omission | Victim transaction       | `ab9ac86690ecf1f19681a4e97ffaf27489eeb8c8f0da62121e50b738c9422ef0` |
| Omission | Announcing ranking block | `fb1d77740be0b8f1cc2fc2cc1138c332632999bcc3c6afaccaffd9d148f85e4d` |
| Omission | Announced endorser block | `d5382424b0a679bf6a1c30a09b6631a6ad88278b1ef67aedab66d76974ea8924` |
| Omission | Child ranking block      | `547e3a8691c72e6df0f026abd124890b1e963bca4c426cedcf455d829f4ea9ca` |
| Control  | Attacker transaction     | `36406a394a9507041649865e0801151399769c098610cce341a09070d49f74cb` |
| Control  | Victim transaction       | `bfa031e379316cfa09511417157daf65ceecf8720b2e51da66d95fde6d934e88` |
| Control  | Announcing ranking block | `f0f90b931927e816444389c49b452b66f6a58a8cd2c933d01c9d013c094ee941` |
| Control  | Announced endorser block | `3c8422e095b84c5383379c9d7507041d28486ffba51432dea23c67750aa4548f` |
| Control  | Child ranking block      | `02ee4ccfe719e6af6d3e076a0259cffa6a63479e0fd7f682c1fef4aec4cedf9f` |

In each run, the announcing ranking block is the honest parent. Piranha produced
its immediate child.

## Results

| Run                  | Victim transaction                          | Attacker transaction                   | Observed order |
| -------------------- | ------------------------------------------- | -------------------------------------- | -------------- |
| Certificate included | Applied through the certificate in block 12 | Included in block 22 after rebroadcast | Victim first   |
| Certificate omitted  | Included directly in block 14               | Included directly in block 13          | Attacker first |

Block numbers refer to ranking blocks on each run's own chain.

For the omission run, all three Haskell nodes confirmed the ordering needed for
front-running. The self-transfers provide no measure of financial gain or loss.

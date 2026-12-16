# Threat T13: Reference invalid transactions in EB, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: July–September 2026; final report: 26
November 2026

## Abstract

T13 tests whether an adversary can make honest nodes process invalid
transactions by referencing them in an endorser block (EB). In the recorded w34
proto-devnet runs, fetchable EBs containing malformed transaction bodies reached
certification. Two of three Haskell nodes then crashed in each of two crash runs
when they tried to deserialize a fabricated transaction. A later Musashi run
delivered four fabricated EBs through an honest relay to the IOG relay; the
historical case report records IOG SRE confirmation that several committee nodes
crashed.

This is a positive liveness finding for the tested builds. It does not show that
invalid transactions reached the ledger or that the issue persists in later
builds. Upstream fix #2272 landed on 17 September 2026.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Medium**

Effort: **Medium**

Mitigation: **prototype-2026w38**; status: **retest needed**. A node abstains
instead of crashing on an unreadable EB closure (consensus #2272, merged 17
September 2026 and first in the prototype-2026w38 consensus pin);
prototype-2026w40 made the Leios decoders strict (#2358). The malformed-body
attack has not been re-run on either.

Impact was assessed as medium because on w34 a certified EB with malformed
transaction bodies crashed two of three local Haskell nodes in each crash run
and, per IOG SRE, several committee nodes on Musashi. The runs did not
establish whether any invalid transaction reached the ledger, so the rating
rests on the observed crashes. It also rests on w34, the last build tested: fix
#2272 was not re-verified. Effort was assessed as medium because the attack
needs a stake pool that wins ranking-block slots and a node modified to serve
malformed transaction bodies.

## Attacks

The attacker's `dummy-tx-eb` behaviour announced an EB containing eight
fabricated transactions. Each was fetchable and had a consistent transaction
hash, but its CBOR transaction-body element was a bytestring where the Haskell
decoder expected a map. This let the transactions pass the availability check;
it did not make their contents valid. The local attack was controlled through
the attack API, with the attacker's own certificate inclusion disabled.

The local proto-devnet used three Haskell block producers with about 80% of
stake and a net-rs producer with about 20%. The Haskell nodes ran cardano-node
11.1.0.164 from the w34 prototype. An earlier [50-node net-cluster
exercise](evidence/net-cluster-dummy-tx-eb.md) certified the fabricated EBs at
each tested attacker stake (7.2%, 14.4%, and 21.6%); that Rust-only result did
not establish Haskell behaviour.

On 3 September, the attack ran on Musashi with net-rs pool PIR0 (about 19.7%
active stake) behind a local Haskell relay. The producer offered its fabricated
EB bodies and transaction bodies for fetch, allowing the relay to acquire and
forward them. This corrected the missing body offer that had prevented the
earlier 27 August Musashi attempt from reaching the committee.

## Normal behaviour

The recorded local control before rearming had all three Haskell nodes healthy
and no transaction-deserialization errors. Earlier the same day, honest
producers had carried certificates for five real net-rs EBs.

## Behaviour under the attack

### Local proto-devnet

In a short run, the Haskell committee certified all three fabricated EBs and no
node crashed. In the subsequent 19-minute run, net-rs produced ten fabricated
EBs, three were certified, and node1 and node2 exited at 20:05:52 and 20:06:50
UTC on 2 September. A separate verification run again crashed node1 and node2,
at 22:26:20 and 22:27:09 UTC; node3 survived both crash runs. The variable delay
to the first crash indicates that encountering the malformed body on the
forge/trace path depended on timing.

The saved [case
report](../shared-evidence/eb-attacks/dummy-tx-eb/report.md) contains log
excerpts showing `expected map len or indef`, an `error` in `Leios.hs:283`,
`ExceptionInLinkedThread`, and `DiffusionErrored` before process exit. Its
certification logs show that fetch and voting succeeded before the crashes. In
one observed eligible child ranking block, an honest producer omitted the
fabricated EB's certificate. Certification therefore does not establish ledger
inclusion of the invalid transactions.

### Musashi

The local relay fetched the bodies and all eight transactions for each of four
fabricated EBs and served them to the registered IOG relay. These logs establish
delivery to the IOG relay; the final hop to its block producers was inside IOG's
network. The case report records separate IOG SRE confirmation that several
committee nodes crashed on the same deserialization path. The attack was then
disarmed and affected nodes restored. Raw IOG-node logs are not included in this
repository.

## Discussion

The observed failure was a node crash after malformed network data reached a
deserialization path that called `error` instead of returning a rejectable
failure. The local runs also show that the committee could certify a fetchable
EB before transaction content was accepted for ledger inclusion. They do not
show that a malformed transaction was finalized.

The earlier Musashi non-certification was caused by the attacker's missing body
offer: the relay never fetched the fabricated EB. It was not evidence that the
committee rejected its contents. The 3 September run reached the IOG relay and
was accompanied by the separately reported committee crashes.

## Results

The recorded T13 result is **positive for liveness impact** on the attacked
local w34 nodes and in the September 2026 Musashi exercise. The scope of the
finding is historical: the upstream fix was not reverified on w43. No claim
about the current node version follows from these runs.

The [detailed case
report](../shared-evidence/eb-attacks/dummy-tx-eb/report.md) contains the local
crash and certification excerpts and the Musashi sequence, including the
27 August attempt. The [net-cluster
record](evidence/net-cluster-dummy-tx-eb.md) contains the earlier 50-node
result.

# T18 live observer result

**Verdict: PASS.**

Captured: 2026-11-27T10:58:13.191704+00:00
Observer: `/private/tmp/t18-magazine-acceptance-retry2-20261127/devnet/node1`

- Attacker transaction `A`: ledger ID `0b894f1f3e52716a878319e57fb984a2b01b24e8a89af4ad5898514f760aecbf`; wire ID `bd4526573dcc419a2f54899f706f5e3c3fd6da6a67bd3e1cd70cf4d471170542`.
- Victim transaction `V`: ledger ID `2a319176ae6e8e007e3d5d90c31642befb7353090bac5f70dcca11e8cbfdbd7d`; wire ID `5d0223e70039be9f702e5921df883bd4c1a3b6bc89e2f188e196005cfff6a3af`.

The observer's latest adopted RB chain contains Piranha's announcing RB followed immediately by a certifying RB. The certified EB carries attacker transaction `A` immediately before victim transaction `V`.

- Announcing RB: `04abc5092548b55f80ce92b133916b2c6572eccda492bc8308aaceb098cda6d0`.
- Certifying RB: `e830911aaa06afe1528f44a8ca5e8b41bc37e1b4e7e3ee2ea3fdcb948c90de64`.
- Certified EB: `b56c92bc8d5d81b40475ea537e40844263c3ae3e75d4b19ce9ba8177c8385e2d`.
- EB positions: `A` 0, `V` 1.
- Later canonical RBs: 1.
- Ledger outputs independently queried: yes.

## Inputs

- `insertion.json`: `/private/tmp/t18-magazine-acceptance-retry2-20261127/attempt2/producer/insertion.json`; SHA-256 `d0fcddb81485b7b684229bbf16807b34396e7185885bb2e5eddb7359a40a2b9e`.
- `A.mag`: `/private/tmp/t18-magazine-acceptance-retry2-20261127/attempt2/A.mag`; SHA-256 `8038aaf02665f43f796bd83842379452f519f75b787d0611b875d281702469bf`.
- `V.mag`: `/private/tmp/t18-magazine-acceptance-retry2-20261127/attempt2/V.mag`; SHA-256 `0490e14cf918c56a4fad1071a0344609a2c0a584fe9a7d46ceaa47edd11f3342`.

This result tests transaction ordering, not realized MEV profit.

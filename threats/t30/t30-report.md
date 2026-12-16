# Threat T30: Coordinate governance attacks to prevent hard fork, ver. 1.1 (final)

Red Team, IO|Labs <br> Activities: analysis only, July–August 2026; final report:
2 December 2026

## Abstract

This threat describes a situation, when an adversarial party 
interferes with hard-fork operation, potentially:

* cancelling it;

* or splitting the network (when part of the network follows the hard-fork,
and another part ignores it).

Practical experimentation is not available at the moment, since the software
which is to perform the Hard fork is not completed yet. However, theoretical 
analysis shows that this type of adversarial action can be easily mitigated
by proper voting discipline (by voting early) and by observation of the voting 
process.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **High**

Mitigation: **none**; status: **not needed**. The report recommends
organizational measures and a hard-fork rehearsal.

Impact was assessed as low because Red team does not see viable way to seriously
disrupt Hard fork, and there are cheap mitigations against possible problems.

Effort was assessed as high because the attacker need to disrupt work and transactions
of a large portion of the network, which would require stake, equipment and advanced
public relations effort.

## Hard fork cancellation

Since hard fork depends on the SPO owners' decisions, the
threat has two dimensions: organizational and technical.

Organizational part is manipulation through information campaings,
distribution of competing releases, competing proposals 
of formally correct governance actions, malicious in
their intent --- and this activity is outside of the Red team scope.

Technical part is manipulation with the governance voting process
and hardfork mechanics, and it will be discussed here.

### Discussion invariants

Before digging into details, let us summarize two rules, which we 
will be using: 

* since voting happens inside mainnet, and each vote is a transaction
of a special kind, it cannot be more secure than the mainnet/Praos consensus;

* since voting is done by the network owners, hard fork should not happen against their wish.

### Short description of the hard fork voting process

Hardfork proposal is happening in two steps: ratification
(successful vote) and enactment (when the ratified hardfork 
happens in real life).

The voting process (leading to ratification) takes 
`govActionLifetime` epochs, that is 6 epochs in Mainnet, 
or 30 days (as of 2026.11.10 Mainnet config), and each voting 
party needs to place its vote (transaction) just once 
during this time.

All the votes cast are just special cases of transactions, 
and the final voting is computed by each node separately. 
So, there are three potential places for Hardfork disruption:

* Vote transactions are not placed on the blockchain (or
altered by a malicious party).

* The Hardfork proposal depends on other proposals, and
other proposals ratification/enactment is delayed or failed.

* Final Vote computation is done in incorrect way due
to not debugged or maliciously altered software.

### Vote placing disruption

The voting result is computed according to the current network 
parameters: Hardfork should gather 2/3 votes of Constitutional 
committee, P4 share of DReps, and Q4 share of SPOs. 

Parameters P4 and Q4 are taken from the current parameter set, 
current Mainnet parameters (as of 2026.11.10) are 2/3 of 
Constitutional committee, 0.6 of DReps and 0.51 of SPOs.

Let us discuss potential voting disruptions.

#### A party cannot vote due to network disruption

Current Mainnet voting window is 30 days, and no network disruption
can last so long without manual hard forks: branches longer than 
K=2160 blocks require manual merge, and the network needs about 720 
minutes to produce that number of blocks in normal mode.

So, either disruption heals automatically, and all the posted 
transactions hopefully end up on the network, or manual intervention 
is done. This manual intervention potentially can lose votes.

On another hand, if a vote is cast early enough, it will reach 
mainnet in time (even in case of automatically healed fork).
But if a large number of voters decide to vote in the last hours 
of the window, network disruption can make the votes late and block 
the hard fork.

#### A party cannot vote due to attacks against specific nodes or the party

The threshold for SPOs to accept the proposal by regular voting is 51%
from all SPOs, and it's the same percentge as needed for Praos protocol 
security. On another hand, a negative vote cannot be made positive by 
vote blocking (missing vote is still "No", and "Abstain" is better than
"No" for the proposal). 

Therefore, although it is not a guarantee, it is reasonable to assume 
that an average SPO owner will have no interest to block SPO, DRep or 
Committee votes for the Hard fork (in case the owner really agrees 
with the fork).

Anyway, votes are regular transactions, and traditional Praos security 
and reliability issues should always be considered.

#### Risks, mitigations

There are theoretical scenarios, when a vote can be lost
before reaching mainnet due to forks or SPO malicious activity.

Proposed mitigation against risks:
* early vote encouragement/motivation for the parties.
* network dirsuptions, nodes misconfiguration, possible eclipse
attack --- maybe overreach, but could be done: manual check
whether the vote really reached the blockchain.
* special attention to cast votes in case of manual 
interventions into blockchain.

### Final vote computation

Vote computation takes place at the end of each epoch. The following problems
can arise during voting process:

* Software is not properly updated. All parties should be informed to timely
  update the software to the proper version. Maybe, telemetry tests (checking
  installed block producers software) could be proposed to mitigate it.

* Bugs in software, which prohibit them from performing proper hardfork. 
  Hard forks are very rare events, so the corresponding code may contain 
  hidden bugs and regression.

* Hard fork problem due to node diversity: block-producing nodes using alternative
  software (Amaru, Dingo, others) count votes differently.

* Some of the nodes may behave in adversarial manner.

### Hardfork enaction disruption

The final step is hard fork enactment, after ratification took place. Enactment can
be delayed or cancelled even for a ratified action. Let us provide possible scenarios:

* Hard fork depends on other proposal (it may be only another Hard fork). Hard fork
  will delay till that other proposal is enacted. If the other proposal is rejected, the 
  hard fork will also be rejected.

* If there are several proposals, enacted at the same moment, they will be ordered,
  and hard fork can be delayed while all of them are enacted. Moreover, some kinds
  of proposals (e.g. motion of no-confidence) can cancel Hard Fork.

But this all depends on network owners' intentions and not the part of Red team analysis.

## Network split

Governance action computation depends on the blockchain only, the algorithm
is determenistic enough. Security parameter K=2160 (see analysis above) ensures 
that in most cases either all forks are automatically merged before ratified governance 
action is enacted (minimal delay is 1 epoch between ratification and enactment) ---
or manual intervetion takes place.

So, no persistent fork is expected to happen at hard fork moment, given no manual
intervention happened and the nodes have compatible properly configured versions.

However, software bugs, version divirgence are possible (versions incompatibility, 
non-determenistic behaviour of cardano-node), and hard fork should be rehearsed 
before real-life hard fork moment. Red team methods and instruments can be used for that. 
It also may be recommended to check actual fork status before actual ratification
computations are started (1/3 of epoch length).

## Results and mitigation recommendations

Malicious hardfork governance disruption is theoretically possible, but
this disruption is not easier than disruption of other transactions in 
Praos network.

Possible technical risks and mitigations/severity assessment:

* General Praos security risks --- as a particular kind of transaction,
  hardfork transactions cannot be more secure than any other transactions on
  Praos network. Safety measures and guarantees here are the same as those
  for other transactions.

* Network disruptions --- voting takes 30 days, and network disruption
  much more likely affects lately placed votes. Place vote in the 
  first day; also place vote early at each voting epoch (so that possible 
  forks will be reconciled before votes counting). Additional security: 
  manual check that votes are placed on the network; manual check that
  no unresolved fork remains at ratification computation.

* Hard fork software bugs --- special debugging is necessary, hard fork herersals:
  in particular, compatibility testing (with alternative nodes, with different
  release candidate versions), local fork hard fork testing (to see how 
  hard fork happens in parallel forked versions).

* Node software incompatibility issues --- apart from unknown bugs, some versions
  of cardano-node may be knowighly incompatible. Proper information should be 
  provided before the hardfork. Additional telemetry checks (e.g. based on 
  produced blocks) could be performed before hard fork, to check network readiness 
  and warn early about remaining incompatibility.

* Fake voting proposals, incorrect releases --- organizational actions
  (outside of Red team scope)

## Deferred experimentation

When the software versions for the hard fork will be fixed, a hard fork rehearsal
is recommended (possibly with the help of Red team/Red team instruments).
Reason: to check version compatibitlity (between Cardano node releases and Amaru/Dingo).

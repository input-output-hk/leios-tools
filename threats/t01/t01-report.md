# Threat T1: Any threat to Praos, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: analysis only; final report: 7 December 2026

## Abstract

Leios inherits the security assumptions of Ouroboros Praos. On 2 December
2026, the US National Security Agency (NSA) urged operators of national
security systems to accelerate their transition to post-quantum cryptography.
The agency cited discoveries by AI researchers alongside the threat from
future quantum computers. This report examines what that warning means for
the signatures and proofs on which Cardano relies.
A broader assessment of Praos consensus is outside its scope.
[NSA announcement][nsa] · [Leios threat model][model]

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **High**

Effort: **High**

Mitigation: **none**; status: **open**. Analysis only; post-quantum migration is
proposed in CPS-0030.

These ratings cover a practical break of a cryptographic scheme used by
Cardano. A forged Ed25519 payment signature could authorize spending from
an address without the key holder's consent. A forged stake pool cold-key
signature could certify a block-signing key in that pool's name. The pool must
also prove eligibility for the slot. That proof and Cardano's block signatures
both rely on the same elliptic curve as Ed25519 (Edwards25519). If computing
discrete logarithms on that curve became practical, payment signatures, block
signatures and slot-eligibility proofs could all be compromised.
[Cardano's settlement-layer assessment][cardano] · [Consensus cryptography][consensus-crypto] · [Slot-eligibility proof][vrf]

High effort assumes a state-backed research effort to discover a new weakness
and make it practical at the parameters Cardano uses. The public disclosures
give no cost estimate for such a break. If a practical method becomes public,
others could reuse it with less effort.

## What the NSA reported

The NSA advised operators to identify the public-key algorithms they use for
key exchange and signatures. It gave priority to firmware signatures and
hardware roots of trust because these can be difficult to replace after
deployment. Its technical advisory lists the Edwards-curve Digital Signature
Algorithm (EdDSA) among the algorithms to identify when checking compliance
with US national security standards. The same day, the agencies assessing
the disclosures said they saw no immediate, widespread threat to deployed
cryptography.
[NSA technical advisory, p. 1][advisory] · [Joint US government assessment][government]

On 5 December, OpenAI and Anthropic confirmed that their researchers had
independently found mathematical weaknesses in some deployed cryptography
while evaluating unreleased AI models. They reported the findings privately
to the US government. Their public statement did not name the affected
algorithms or key sizes and said the findings did not affect NIST's
post-quantum standards. [Joint statement from the researchers][labs]

## Relevance to Praos

The concern is that AI-assisted research could find faster ways to factor
the large integers used by RSA or solve the discrete logarithm problem
underlying elliptic-curve cryptography. Cloudflare cited AI-assisted research
when it brought forward its own migration of systems using either family. The
public disclosures do not establish a practical break of RSA or of a curve
used by Cardano. [Cloudflare's migration decision][cloudflare]

The elliptic-curve question matters directly to Cardano. Ed25519, a form of
EdDSA, authenticates payments and stake pool operations. A practical forgery
could make an unauthorized payment or pool credential appear genuine.
Praos also uses verifiable random functions to prove eligibility to produce
a block and key-evolving signatures to authenticate blocks. A shortcut
specific to RSA factoring would not, by itself, establish a weakness in any
of these schemes.
[Cardano's assessment of settlement-layer cryptography][cardano]

## Results

As of 7 December 2026, the labs have confirmed weaknesses in deployed
cryptography but have not identified the affected algorithms or key sizes.
Whether those findings affect Cardano's Ed25519 signatures or Praos proofs of
block-production eligibility remains unknown. The NSA warning gives Leios a
reason to track AI-assisted cryptanalysis alongside quantum computing.
[Researchers' statement][labs] · [NSA announcement][nsa]

## Proposed mitigation

Charles Hoskinson proposed Project Gibbon to preserve independently verifiable
copies of Cardano’s chain history, including snapshots. [Gibbon announcement][gibbon]

Cardano’s settlement-layer problem statement identifies transaction signatures,
block signatures and proofs of slot eligibility as priorities for post-quantum
migration. [CPS-0030][cardano]

[nsa]: https://www.nsa.gov/Press-Room/Press-Releases-Statements/Press-Release-View/Article/4662430/nsa-advises-immediate-transition-to-post-quantum-cryptography-to-protect-nation/
[advisory]: https://www.aha.org/system/files/media/file/2026/12/national-security-agency-cybersecurity-advisory-immediate-actions-to-push-toward-post-quantum-december-2026.pdf#page=1
[government]: https://www.nsa.gov/Press-Room/Press-Releases-Statements/Press-Release-View/Article/4662453/joint-statement-from-oncd-nsa-and-cisa-on-recent-advances-in-cryptographic-and/
[labs]: https://openai.com/index/joint-statement-recent-advances-cryptography/
[cloudflare]: https://blog.cloudflare.com/project-quantum-leap/
[cardano]: https://cips.cardano.org/cps/CPS-0030
[consensus-crypto]: https://ouroboros-consensus.cardano.intersectmbo.org/haddocks/ouroboros-consensus-cardano/Ouroboros-Consensus-Shelley-Crypto.html
[vrf]: https://input-output-hk.github.io/cryptography_spec/ref-list/vrf25519.html
[gibbon]: https://www.youtube.com/watch?v=qXiUB42jSjY&t=3270s
[model]: https://github.com/input-output-hk/ouroboros-leios/blob/main/docs/threat-model.md#praos-dependency-and-vrf-based-eligibility

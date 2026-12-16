# Threat T17: Reorder transactions in EB, ver. 1.0 (final)

Red Team, IO|Labs <br> Activities: analysis only; final report: 4 December 2026

## Abstract

Reordering a fixed set of compatible, signed UTXO transactions within an
endorser block preserves their economic outputs, provided the ordering remains
valid.

## Risk assessment

The scale and the mitigation statuses are defined under [Risk
Assessments](../red-team-threat-model-summary.md#risk-assessments) in the Red
Team threat-model summary.

Impact: **Low**

Effort: **Low**

Mitigation: **none**; status: **not needed**. Reordering signed transactions
preserves their outputs.

Impact is assessed as low as reordering a fixed set of compatible, signed UTXO
transactions within an endorser block preserves their economic outputs. Effort
is assessed as low because the mechanism is executable by any block producer.

## Results

Closed by analysis: no independent value-extraction mechanism identified through
transaction reordering alone. Scenarios requiring insertion or replacement of
transactions belong under T18.

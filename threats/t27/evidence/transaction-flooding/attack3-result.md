# Flood without background load

[Block export](attack3.csv) · [T27 report](../../t27-report.md)

| range | range-description | accepted-txs | slot-count | average-txs-per-slot | average-voting%-per-range| eb-count | non-voted | non-voted-ratio |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 54679–54702 | all | 15741 | 570 | 27.6158 | 80.78% | 19 | 3 | 15.79% |
| 54679–54689 | during attack | 6211 | 223 | 27.8520 | 79.67% | 8 | 1 | 12.50% |
| 54690–54702 | after attack | 9530 | 347 | 27.4640 | 81.33% | 11 | 2 | 18.18% |

The range gives inclusive ranking-block numbers and the description identifies
the phase of the experiment. Accepted transactions (accepted-txs) include all
traffic attributed to the range by the explorer row convention. Slot count is
elapsed slots, and average-txs-per-slot divides accepted transactions by that
count. Average-voting%-per-range is the mean voting percentage for certified
endorser blocks. The eb-count column counts all endorser blocks in the range.
The non-voted column counts uncertified endorser blocks followed by a gap of at
least 14 slots before the next ranking block. The non-voted-ratio column gives
this count as a percentage of eb-count.

The table uses the [block export](attack3.csv), which records 84% for block
54700. The [explorer capture](attack3.png) shows 88%. The other eight
certified EBs agree. Using 88% gives a mean vote of 81.22% over the whole
interval and 82.00% after flooding. Both sources give 79.67% during flooding.

_Note: latest known block is 54703; ranges are capped at 54702 because the slot span of the last block is unknown._

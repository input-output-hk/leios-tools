# First flood with background load

[Block export](attack2.csv) · [T27 report](../../t27-report.md)

| range | range-description | accepted-txs | slot-count | average-txs-per-slot | average-voting%-per-range| eb-count | non-voted | non-voted-ratio |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 54551–54609 | all | 36627 | 1368 | 26.7741 | 83.87% | 49 | 5 | 10.20% |
| 54551–54582 | before attack | 16445 | 675 | 24.3630 | 84.18% | 24 | 1 | 4.17% |
| 54583–54592 | during attack | 7777 | 235 | 33.0936 | 83.00% | 9 | 2 | 22.22% |
| 54593–54609 | after attack | 12405 | 458 | 27.0852 | 83.78% | 16 | 2 | 12.50% |

The range gives inclusive ranking-block numbers and the description identifies
the phase of the experiment. Accepted transactions (accepted-txs) include all
traffic attributed to the range by the explorer row convention. Slot count is
elapsed slots, and average-txs-per-slot divides accepted transactions by that
count. Average-voting%-per-range is the mean voting percentage for certified
endorser blocks. The eb-count column counts all endorser blocks in the range.
The non-voted column counts uncertified endorser blocks followed by a gap of at
least 14 slots before the next ranking block. The non-voted-ratio column gives
this count as a percentage of eb-count.

_Note: latest known block is 54610; ranges are capped at 54609 because the slot span of the last block is unknown._

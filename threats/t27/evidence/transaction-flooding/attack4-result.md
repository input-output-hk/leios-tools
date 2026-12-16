# Second flood with background load

The post-flood interval covers the first 15 blocks after 54830. [Block export](attack4.csv) · [T27 report](../../t27-report.md)

| range       | range-description | accepted-txs | slot-count | average-txs-per-slot | average-voting%-per-range | eb-count | non-voted | non-voted-ratio |
| ----------- | ----------------- | -----------: | ---------: | -------------------: | ------------------------: | -------: | --------: | --------------: |
| 54801–54870 | all               |        47887 |       1580 |              30.3082 |                    82.97% |       65 |        14 |          21.54% |
| 54801–54815 | before attack     |         9745 |        327 |              29.8012 |                    85.09% |       14 |         1 |           7.14% |
| 54816–54830 | during attack     |        10135 |        421 |              24.0736 |                    80.20% |       15 |         4 |          26.67% |
| 54831–54845 | post-attack       |        12185 |        326 |              37.3773 |                    80.00% |       15 |         7 |          46.67% |
| 54846–54870 | after attack      |        15822 |        506 |              31.2688 |                    82.91% |       21 |         2 |           9.52% |

The range gives inclusive ranking-block numbers and the description identifies
the phase of the experiment. Accepted transactions (accepted-txs) include all
traffic attributed to the range by the explorer row convention. Slot count is
elapsed slots, and average-txs-per-slot divides accepted transactions by that
count. Average-voting%-per-range is the mean voting percentage for certified
endorser blocks. The eb-count column counts all endorser blocks in the range.
The non-voted column counts uncertified endorser blocks followed by a gap of at
least 14 slots before the next ranking block. The non-voted-ratio column gives
this count as a percentage of eb-count.

_Note: latest known block is 54871; ranges are capped at 54870 because the slot
span of the last block is unknown._

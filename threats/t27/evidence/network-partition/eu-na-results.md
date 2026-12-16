# Partial network partition between Europe and North America

The June 2026 Linear Leios run note places the cut between Europe and North
America at slot 99 and reconnection at slot 199, with one second per slot.
The saved configuration (`eu-na.yaml`) schedules the cut from 200 to 400 seconds.
No matching raw log confirms which window was used. Paths through other
regions remained available.
The vote-bundle counts below come from the run note.

| Slot interval | Additional vote bundles |
| --- | ---: |
| 120–180 | 901 |
| 180–240 | 1 |
| 240–300 | 5,407 |

Slot intervals span consecutive simulator reports. Additional vote bundles
are the difference between the two cumulative counts.

The run note records the first endorser block below the vote threshold in the
slot-240 report. Voting picked up in the next interval. No unpartitioned
control was retained for this partial cut.

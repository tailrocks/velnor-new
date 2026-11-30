_Written by an agent (goal manager)._ **Heavy-work admission: 2-slot trial, 17:29:20 to 18:29:49 UTC. Result: reverted to 1 slot.**

| Measure | Baseline, 1 slot (15:30–17:26) | Trial, 2 slots |
|---|---|---|
| Completed holds | 9 in about 2 h (about 4.5 per h) | 2 in 60 min (3313 at 14 m 11 s; rv-3313 at 10 m 54 s) |
| Swap-outs | 0 per s in every sample (14:18–15:35) | 58,204 pages total (about 0.9 GiB at 16 KiB pages); peak 880 per s at 18:04 |
| Page-outs | 0 per s | 75 total |
| CPU idle | 0 % | 0–0.2 % |
| Load (1 min) | 256–330 | 221–300 |

**Observed.**
- Slot 1 was held for the whole hour by 3033-r5, the full live sandbox lane plus its live red rounds.
- Slot 2 went idle from 18:01:58 onward. The waiters at the head of the queue run pre-trial lock code, which can only take slot 1, so no other waiter could reach slot 2.
- Swap-outs appeared during the trial, when there had been none before. They are not attributed to a single job.

**Decision.**
- Completions did not improve, and memory pressure rose, so the budget returns to 1 slot. This follows the owner rule: increase only after measured improvement with acceptable pressure.
- Revisit once every waiter runs the current lock code and no live-VM batch shares the window.

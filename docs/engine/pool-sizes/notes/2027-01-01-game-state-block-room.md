# Free room in the game-state block

Evidence for [pool-sizes.md](../pool-sizes.md), "Inside the block": whether
the block has `0x1600` bytes to spare for 2,048 object names.

## 2027-01-01: readings of `memory.state` and `sim.pools`

The block is `0x3fe000` bytes (4,186,112). `free` is that less what is taken
from the bottom (`[0x4e6084]`) and the top (`[0x4e6088]`); `least_free` is the
smallest since the map loaded.

| Recorded | Levels | Taken from the bottom | From the top | Least free |
|---|---|---|---|---|
| 2026-12-29, 23 `memory.state` answers | Lockout, High Charity, Delta Approach, Old Mombasa | 3,335,984 | 81,920 | 768,208 |
| 2026-12-15 to 2026-12-19, 162 answers in Incursion recordings | Incursion's | not read | not read | 767,616 |

The first row is the same number on four levels and after minutes of play:
nothing is taken after boot. The 12-29 block holds the original's allocations
for the pools, which a pool outside the block leaves as they are.

| | Bytes |
|---|---|
| Least free read | 767,616 |
| 2,048 names over 640 (`(2048 - 640) * 4`) | 5,632 |
| Left | 761,984 |

Not measured: a game with the 2,048 names. The commits of the recorded games
were not written down.

To repeat: start a game, load a level and call `memory.state`
(`h2 agent memory.state '{"arrays":true}'`).

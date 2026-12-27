# sim-net

Native network replication for distributed play: retail's relevance (`0xaa4d0`), priority and period (`0xabac0`), packet rate (`0x78090`, `0x78150`) views and the entities fill (`0x98150`), typed and pure, and the layer that drives them (`replicate`: entity table, a view per machine, packets, acknowledgements, events), with `NetTuning::RETAIL` read off retail's network configuration defaults (`0x678d0`). The wire carries ticks, input numbers and acknowledgements from the start; the retail profile ignores the first two.

`payload` packs and unpacks the zlib payloads of a joining player's game state, match statistics, the message of the day and the matchmaking hoppers.

[Netcode](../../../docs/live/netcode-options.md)

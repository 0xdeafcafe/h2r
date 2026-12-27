# A structure's decals measured on the disc

Date: 2026-12-27. Commit: `36a5110f45`. Read only, from the owner's image.

Method: for 17 levels, read the scenario's decals (`scnr+0x138`), each
structure's (`sbsp+0xf4`) and each cluster's run (`+0x7c`, `+0x7e`); pair the
rows of the two by palette index, yaw and pitch, and compare the positions
along the direction the bytes give.

| Claim | Result |
|---|---|
| A structure's row has its scenario row's yaw and pitch | Yes, on the rows compared |
| Its position is the scenario row's less 0.1 along the direction (yaw 127 a half turn, pitch 127 a quarter turn) | Yes, on the rows compared |
| `+0xd` is 0 | Every row |
| The clusters' runs, in order, cover the block exactly | Every structure |
| An empty run's first is -1 | Every one |

| Level | Scenario rows | Structures' rows |
|---|---|---|
| `zanzibar` | 40 | 40 |
| `headlong` | 10 | 10 |
| `cyclotron` | 6 | 6 |
| `foundation`, `burial_mounds`, `coagulation` | 0 | 0 |
| `01a` | 3 | 3 |
| `01b` (6 structures) | 474 | 1052 |
| `03a`, `04a`, `05b` | 0 | 0 |
| `03b` | 1 | 2 |
| `05a` | 10 | 20 |
| `06a` | 107 | 133 |
| `07a` | 43 | 161 |
| `08a` | 87 | 80 |
| `08b` | 57 | 83 |

The number of rows paired for the first two was not kept. The rest are over
every row of the 17 levels.

A campaign decal is in every structure it is inside of, so there are more
rows than decals; on `08a` some are in none.

To reproduce: `decal_rows::read_structure` over each structure of a map, and
`decal_rows::built` on its scenario's rows.

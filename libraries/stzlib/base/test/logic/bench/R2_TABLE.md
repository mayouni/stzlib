# R2 -- tier 1 against SWI-Prolog with tabling (stzlib-logic)

Measured 2026-12-02 on this machine, one process at a time, by `r2_run.ps1` and `r2_table.haro`. Tier 1: stz_logic as of
the commit before the one that adds this file (the R1 engine with the fix of the pending list), on haro.exe, ReleaseSafe. SWI-Prolog 11.0.1 for
x64-win64, every derived predicate declared `:- table` (variant tabling, the default). The program set and its data
are `data/`, written by `r2_programs.haro` before any timing; `data/PROGRAMS.txt` lists it.

How to read it:
- **same set**: the two sides' derived facts, sorted one a line, are equal byte for byte.
- **ms**: each side's own time to the fixed point, from two runs taken A, B, A, B. Tier 1: the engine's run. SWI-Prolog:
  the completion of every table; its answers are read after its clock stops. Two runs of one side differ by up to 1.7x
  here: other sessions share this machine. The firings below are a count, and do not move.
- **peak MB process**: the process's peak working set, the same instrument for both sides (read every 20 ms). The tier
  1 process also holds every derived fact a second time as Haro lists, to write them out; **engine-held MB** is what
  the engine itself held at its peak, counted by its allocator.
- **memory**: the run was stopped at 5 GB of working set (this machine freezes under memory pressure).

| program | family | size | facts tier 1 | facts SWI | same set | rounds | ms tier 1 (A1, A2) | ms SWI (B1, B2) | peak MB tier 1 process | peak MB SWI process | engine-held MB |
|---|---|---|---|---|---|---|---|---|---|---|---|
| tc_chain_100 | closure, chain | 100 | 4950 | 4950 | yes | 100 | 1.3, 1.0 | 1.9, 1.6 | 12.9 | 15.3 | 0.4 |
| tc_chain_400 | closure, chain | 400 | 79800 | 79800 | yes | 400 | 15.5, 26.5 | 32.6, 33.8 | 45.0 | 27.6 | 4.5 |
| tc_chain_1000 | closure, chain | 1000 | 499500 | 499500 | yes | 1000 | 123.4, 154.4 | 224.3, 225.9 | 222.4 | 99.4 | 32.9 |
| tc_tree_1023 | closure, binary tree | 1023 | 8194 | 8194 | yes | 10 | 2.0, 2.0 | 4.0, 5.4 | 8.1 | 18.1 | 0.8 |
| tc_tree_8191 | closure, binary tree | 8191 | 90114 | 90114 | yes | 13 | 20.7, 21.5 | 50.4, 40.5 | 51.8 | 31.0 | 8.0 |
| tc_tree_65535 | closure, binary tree | 65535 | 917506 | 917506 | yes | 16 | 404.3, 436.5 | 489.2, 418.5 | 409.0 | 197.0 | 69.8 |
| tc_grid_10 | closure, grid | 100 | 2925 | 2925 | yes | 19 | 0.7, 0.8 | 2.0, 1.5 | 9.5 | 16.3 | 0.2 |
| tc_grid_20 | closure, grid | 400 | 43700 | 43700 | yes | 39 | 11.5, 22.6 | 16.8, 19.4 | 30.1 | 23.3 | 3.0 |
| tc_grid_40 | closure, grid | 1600 | 670800 | 670800 | yes | 79 | 234.3, 217.3 | 376.7, 371.2 | 289.9 | 109.1 | 44.4 |
| tc_random_100 | closure, random graph (2 edges a node) | 100 | 5971 | 5971 | yes | 13 | 1.6, 2.0 | 2.5, 2.5 | 7.3 | 16.8 | 0.5 |
| tc_random_300 | closure, random graph (2 edges a node) | 300 | 64279 | 64279 | yes | 20 | 19.7, 20.0 | 38.0, 31.7 | 38.4 | 27.1 | 4.6 |
| tc_random_700 | closure, random graph (2 edges a node) | 700 | 325576 | 325576 | yes | 21 | 130.1, 192.4 | 217.7, 190.9 | 147.0 | 61.0 | 22.6 |
| sg_tree_127 | same generation, binary tree | 127 | 5461 | 5461 | yes | 8 | 1.6, 1.5 | 1.2, 1.2 | 7.4 | 16.9 | 0.6 |
| sg_tree_511 | same generation, binary tree | 511 | 87381 | 87381 | yes | 10 | 22.9, 22.5 | 25.2, 15.6 | 50.3 | 28.7 | 9.5 |
| sg_tree_1023 | same generation, binary tree | 1023 | 349525 | 349525 | yes | 11 | 135.5, 228.4 | 88.5, 58.5 | 161.1 | 64.6 | 33.7 |
| pointsto_1000 | points-to, four rules | 1000 | 36380 | 36380 | yes | 14 | 169.3, 175.0 | 39201.9, 52684.5 | 27.5 | 4184.5 | 3.1 |
| pointsto_2500 | points-to, four rules | 2500 | 224844 | - | no | 12 | 8536.2, 7357.5 | memory | 112.3 | 5123.3 | 22.8 |
| pointsto_5000 | points-to, four rules | 5000 | 910271 | - | no | 13 | 75078.0, 43860.4 | memory | 396.7 | 5123.1 | 82.0 |
| derive_random_100 | stzGraphRule's three derivations, random graph | 100 | 4889 | 4889 | yes | 15 | 14.5, 17.8 | 172.8, 147.6 | 13.9 | 17.5 | 0.6 |
| derive_random_300 | stzGraphRule's three derivations, random graph | 300 | 26563 | 26563 | yes | 14 | 239.5, 188.5 | 1007.4, 1096.0 | 22.6 | 24.0 | 2.7 |
| neg_random_1000 | stratified negation, random graph | 1000 | 1806 | 1806 | yes | 10 | 3.3, 2.0 | 34.0, 18.2 | 12.7 | 17.1 | 0.7 |
| neg_random_10000 | stratified negation, random graph | 10000 | 18094 | 18094 | yes | 10 | 27.2, 46.9 | 165.6, 121.5 | 22.7 | 30.8 | 6.4 |
| neg_random_100000 | stratified negation, random graph | 100000 | 181334 | 181334 | yes | 10 | 336.2, 378.7 | 1338.5, 1314.5 | 118.5 | 146.5 | 61.2 |


## Tier 1's rule firings (a count, from one more run of tier 1 alone)

A firing is one complete match of a rule body; facts include the given ones.

| program | facts | firings | firings a fact | rounds |
|---|---|---|---|---|
| tc_chain_100 | 5049 | 4950 | 0.98 | 100 |
| tc_chain_400 | 80199 | 79800 | 1.00 | 400 |
| tc_chain_1000 | 500499 | 499500 | 1.00 | 1000 |
| tc_tree_1023 | 9216 | 8194 | 0.89 | 10 |
| tc_tree_8191 | 98304 | 90114 | 0.92 | 13 |
| tc_tree_65535 | 983040 | 917506 | 0.93 | 16 |
| tc_grid_10 | 3105 | 4950 | 1.59 | 19 |
| tc_grid_20 | 44460 | 79800 | 1.79 | 39 |
| tc_grid_40 | 673920 | 1279200 | 1.90 | 79 |
| tc_random_100 | 6171 | 12564 | 2.04 | 13 |
| tc_random_300 | 64879 | 130702 | 2.01 | 20 |
| tc_random_700 | 326976 | 666004 | 2.04 | 21 |
| sg_tree_127 | 5587 | 5712 | 1.02 | 8 |
| sg_tree_511 | 87891 | 88400 | 1.01 | 10 |
| sg_tree_1023 | 350547 | 351568 | 1.00 | 11 |
| pointsto_1000 | 37380 | 2882399 | 77.11 | 14 |
| pointsto_2500 | 227340 | 44482451 | 195.66 | 12 |
| pointsto_5000 | 915269 | 369163730 | 403.34 | 13 |
| derive_random_100 | 5139 | 209370 | 40.74 | 15 |
| derive_random_300 | 27313 | 1995739 | 73.07 | 14 |
| neg_random_1000 | 3706 | 1806 | 0.49 | 10 |
| neg_random_10000 | 37094 | 18094 | 0.49 | 10 |
| neg_random_100000 | 371334 | 181334 | 0.49 | 10 |

## Reading the times

The ratio below is SWI-Prolog's time over tier 1's, from the slower and the faster of each side's two runs (above 1:
tier 1 faster). Where the range crosses 1, the two runs of the two sides overlap.

| family | ratio range |
|---|---|
| closure, chain (100, 400, 1000) | 1.2-1.9, 1.2-2.2, 1.5-1.8 |
| closure, binary tree (1023, 8191, 65535) | 2.0-2.7, 1.9-2.4, 1.0-1.2 |
| closure, grid (10, 20, 40) | 1.9-2.9, 0.7-1.7, 1.6-1.7 |
| closure, random graph (100, 300, 700) | 1.2-1.6, 1.6-1.9, 1.0-1.7 |
| same generation (127, 511, 1023) | 0.7-0.8, 0.7-1.1, 0.3-0.7 |
| points-to (1000; 2500 and 5000 SWI-Prolog stopped at 5 GB) | 224-311 |
| the three derivations (100, 300) | 8.3-11.9, 4.2-5.8 |
| stratified negation (1000, 10000, 100000) | 5.5-17.0, 2.6-6.1, 3.5-4.0 |

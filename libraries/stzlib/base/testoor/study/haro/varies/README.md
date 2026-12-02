# Rung 4, end to end: what each test reached that can make two runs differ

A module of four functions (`dice.haro`: `Rolled` calls Random, `Twice` calls `Rolled` twice, `Stamped` calls Clock,
`Total` adds) and two self-describing tests. To run it again, on a copy outside any git work tree:

    haro check --facts dice_narrated.haro > facts.json        on the copy BEFORE it is probed: a probed function writes
                                                               a file, which the facts would count
    testoor probe COPY --haro HARO --out graph.json
    testoor walk COPY --haro HARO --graph graph.json --json --seed 5 > run.json
    testoor varies --graph graph.json --facts facts.json --logbook run.json --out varies.json

Measured 2026-12-02 on haro 31ffd05: the dice test reached chance through `Rolled` and `Twice` and the clock through
`Stamped`; the totals test reached nothing that can vary (TESTOOR_PROTOCOL_3.md 6.19).

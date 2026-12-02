# Probes of the study "Testoor on Haro" (TESTOOR_ON_HARO.md, section 5)

Each probe reads Haro's own files, read only, and prints Testoor's protocol lines, so `testoor run` judges it with no
reader. They are study material, not tools: the rungs, once ruled, are built in Testoor's core.

- `cases_tour.py` and `make_manifest.py`: rungs 1 and 2. Haro's case files run as tours, each case a stop and each
  expected result a claim. `python make_manifest.py`, then `testoor run manifest.json --prose --seed 5`.
- `grammar_tour.py`: rung 3. Sentences and near-misses made from a forged grammar, judged by the forged court.
  `python grammar_tour.py HARO_EXE HARO_SPIKE_DIR bank 100 7`, or through `testoor run` with `{seed}` in its argv.
- `facts_sample.haro`: rung 4. `haro check --facts facts_sample.haro` marks the functions that call the clock or chance.

Measured on 2026-12-02 against haro `1eebfd9` (v0.80); the figures are in the note.

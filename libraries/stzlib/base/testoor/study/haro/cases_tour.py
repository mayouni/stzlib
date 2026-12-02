"""Probe for TESTOOR_ON_HARO.md rungs 1 and 2: a Haro case file read as a tour, unchanged.

Each case is a stop; each expectation the case states is a claim. A refusal's text is the claim's expected result.
Prints Testoor's protocol lines, so `testoor run` judges it with no reader. Covers the verbs check, diagnose and narrate,
which take one sentence; a case of another verb is a stop with no claim, which Testoor counts as not judged.

usage: python cases_tour.py HARO_EXE SPIKE_DIR CASES_JSON LANGUAGE
"""
import json
import os
import subprocess
import sys

haro, spike, cases_path, lang = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
doc = json.load(open(cases_path, encoding="utf-8"))
one_sentence = ("check", "diagnose", "narrate")
plan = 0
for c in doc["cases"]:
    if c["verb"] in one_sentence:
        plan += ("first" in c) + bool(c.get("refused")) + len(c.get("contains", [])) + len(c.get("counts", {})) \
            + (len(c["diagnose"]) if "diagnose" in c else 0)
print(f"[testoor plan {plan}]")


def say(text, ok):
    print(f"[testoor {'ok' if ok else 'fail'} {text}]")


for c in doc["cases"]:
    print(f"[testoor stop {c['id']} {c['name'][:90]}]")
    if c["verb"] not in one_sentence:
        continue
    court = c.get("court", f"{lang}_court.haro")
    r = subprocess.run([haro, court, c["verb"]] + c["args"], cwd=spike, capture_output=True, text=True,
                       encoding="utf-8", errors="replace", timeout=120)
    out = r.stdout + r.stderr
    lines = [l for l in out.split("\n") if l != ""]
    first = lines[0] if lines else ""
    if "first" in c:
        say(f"the first line holds {c['first']!r}", c["first"] in first)
    if c.get("refused"):
        say("the sentence is refused", not first.startswith("ok"))
    for frag in c.get("contains", []):
        say(f"the court says {frag[:70]!r}", frag in out)
    for k, want in c.get("counts", {}).items():
        say(f"{want} {k} counted", f"count {k} {want}" in lines)
    if "diagnose" in c:
        for k, want in c["diagnose"].items():
            frags = want if isinstance(want, list) else [want]
            say(f"the diagnostic's {k} is {want}", all(str(f) in out for f in frags))

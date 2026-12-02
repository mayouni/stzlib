"""Write the manifest that runs each of Haro's case files as one tour, through cases_tour.py."""
import glob
import json
import os

here = os.path.dirname(os.path.abspath(__file__)).replace("\\", "/")
spike = "D:/GitHub/haro/spike"
haro = "D:/GitHub/haro/vm/zig-out/bin/haro.exe"
# the language of each case file, as the forge guard names it (haro_forge.py, ledger_stage)
LANG = {"v23": "ledger", "v24": "bank", "v25": "clinic", "v26": "z", "v27": "z", "v28": "notice", "v32": "grants",
        "v33": "medium", "v35": "panel", "v40": "door"}
tours = []
for p in sorted(glob.glob(spike + "/v*/court_cases.json")):
    p = p.replace("\\", "/")
    v = p.split("/")[-2]
    tours.append({"file": v + "/court_cases.json", "cwd": here, "argv": ["python", "cases_tour.py", haro, spike, p, LANG[v]],
                  "readable": 1})
json.dump({"run": {"by": "stzlib-testoor, a probe", "root": spike, "topic": "haro court cases"}, "tours": tours},
          open(here + "/manifest.json", "w"), indent=1)
print(len(tours), "tours")

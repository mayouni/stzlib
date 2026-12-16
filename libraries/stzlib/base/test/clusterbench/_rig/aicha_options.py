"""The choices that the Aicha program shows a model for each line of a set (AICHA-WRONGFACTCOST-01).

    python -I _rig/aicha_options.py <aicha checkout> <commit> <lines file in it> <folder in it> <out .json>

Takes aicha.haro and mind/stzSoftanzuter.haro at <commit> into a new temporary folder, changes only one thing in the
copy -- before each line of `converse` is answered, it prints that line's Options as the program builds them, an act
offered when the line does not end with "?" -- and asks each row of the lines file through `converse` on a copy of
the folder, the line said before first when the row has one. The Aicha checkout is read, never written. Each row of
the out file is the row of the lines file with its options, "<kind> <value> | <what the model is shown>"; a row
with one option asks no model. The right letter of each line is written by hand from the row's expected answer.
"""
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

repo, commit, lines_file, folder, out_path = sys.argv[1:6]
haro = os.environ.get("HARO", "D:/GitHub/haro/vm/zig-out/bin/haro.exe")


def show(path):
    return subprocess.run(["git", "-C", repo, "show", commit + ":" + path], capture_output=True, check=True).stdout


tmp = pathlib.Path(tempfile.mkdtemp(prefix="aicha_options_"))
(tmp / "prog" / "mind").mkdir(parents=True)
program = show("aicha.haro").decode("utf-8")
old = "\t\ttReply = Turn(tWords)\n"
if program.count(old) != 1:
    sys.exit("the line that answers in converse is not found once; the program changed")
new = ("\t\t$bMayAct = Right(tWords, 1) != \"?\"\n\t\tvOpt = Options(tWords)\n\t\t$bMayAct = false\n\t\tvShown = []\n"
       "\t\tfor vOne in vOpt\n\t\t\tAdd(vShown, vOne[1] + \" \" + vOne[2] + \" | \" + vOne[3])\n\t\tend\n"
       "\t\tSend(\"{\" + JStr(\"line\") + \":\" + JStr(tWords) + \",\" + JStr(\"options\") + \":\" + JList(vShown) + \"}\")\n")
(tmp / "prog" / "aicha.haro").write_bytes(program.replace(old, new + old).encode("utf-8"))
(tmp / "prog" / "mind" / "stzSoftanzuter.haro").write_bytes(show("mind/stzSoftanzuter.haro"))
place = tmp / "place"
subprocess.run(["git", "-C", repo, "archive", "-o", str(tmp / "place.tar"), commit, folder], check=True)
shutil.unpack_archive(str(tmp / "place.tar"), str(tmp / "unpacked"))
env = {k: v for k, v in os.environ.items() if k not in ("STZ_MODELS_DIR", "STZ_DOOR_DIR", "STZ_ENGINE_DIR", "AICHA_SERVICE_KEY")}
rows = []
for line in show(lines_file).decode("utf-8").splitlines():
    if line.strip() and not line.startswith("#"):
        c = [x.strip() for x in line.split("|")]
        rows.append(dict(place=c[0], before=c[1], line=c[2], kind=c[3], holds=c[4], expected=c[5]))
for n, r in enumerate(rows, 1):
    if place.exists():
        shutil.rmtree(place)
    shutil.copytree(tmp / "unpacked" / folder, place, ignore=shutil.ignore_patterns("memory", "transcripts", "models"))
    said = ([r["before"]] if r["before"] else []) + [r["line"]]
    p = subprocess.run([haro, str(tmp / "prog" / "aicha.haro"), "converse", str(place)],
                       input=("\n".join(said) + "\n").encode("utf-8"), capture_output=True, env=env, timeout=180)
    got = [json.loads(x) for x in p.stdout.decode("utf-8", "replace").splitlines() if x.startswith("{") and '"options"' in x]
    if len(got) != len(said):
        sys.exit("row %d: %d option lines for %d said" % (n, len(got), len(said)))
    r["options"] = got[-1]["options"]
    rows[n - 1] = r
pathlib.Path(out_path).write_text(json.dumps(rows, indent=1, ensure_ascii=False), encoding="utf-8")
shutil.rmtree(tmp)
print(len(rows), "rows;", sum(1 for r in rows if len(r["options"]) > 1), "ask a model")

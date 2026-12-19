"""Validate Dan Connolly's #765 example and three controls using the pinned rhocheck CLI."""
import collections
import json
import pathlib
import subprocess
import sys
import tempfile

mode, binary, fixture = sys.argv[1:]
assert mode in {"upstream", "default", "preserve"}, mode
src = pathlib.Path(fixture).read_text()
inner = "new n in { ex1!(*n) }"
assert src.count(inner) == 1 and src.count("ex1 in {") == 1
cases = {
    "nested": src,
    "literal": src.replace(inner, "ex1!(1)"),
    "outer-name": src.replace("ex1 in {", "ex1, n in {").replace(inner, "ex1!(*n)"),
    "sequenced": src.replace("ex1 in {", "ex1, go in {").replace(
        inner, "go!(Nil) | for (_ <- go) { " + inner + " }"),
}
with tempfile.TemporaryDirectory(prefix="rholo765-") as directory:
    for label, term in cases.items():
        path = pathlib.Path(directory) / (label + ".rho")
        path.write_text(term)
        for iteration in range(10):
            proc = subprocess.run([binary, "--eval", str(path)], capture_output=True, text=True, check=True, timeout=20)
            lines = [row.split(": ", 1)[-1].strip() for row in proc.stdout.splitlines()
                     if not row.startswith(("STATE ", "WAITING "))]
            counts = collections.Counter(lines)
            if label == "nested" and mode != "preserve":
                assert len(lines) == 1 and lines[0] in ('"A"', '"B"'), (label, iteration, lines, proc.stderr)
            else:
                assert counts == {'"A"': 1, '"B"': 1}, (label, iteration, lines, proc.stderr)
            print(json.dumps({"mode": mode, "case": label, "iteration": iteration, "counts": counts}))
        print(f"N765 DAN PASS {mode} {label} 10/10")

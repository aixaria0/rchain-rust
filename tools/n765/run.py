"""Run from a clean checkout of dckc/js2rho/tools/rhocheck after cargo build --locked."""
import collections
import hashlib
import pathlib
import subprocess
import sys

P = pathlib.Path
here = P(__file__).resolve().parent
out = P(sys.argv[1]).resolve()
out.mkdir(exist_ok=True)
src = (here / "original.rho").read_text()
inner = "new n in { ex1!(*n) }"
inputs = {
    "nested": src,
    "literal": src.replace(inner, "ex1!(1)"),
    "outer": src.replace("ex1 in {", "ex1, n in {").replace(inner, "ex1!(*n)"),
    "signal": src.replace("ex1 in {", "ex1, go in {").replace(inner, "go!(Nil) | for (_ <- go) { " + inner + " }"),
    "signal_first": src.replace("ex1 in {", "ex1, go in {").replace("  for (@a", "  go!(Nil) | for (_ <- go) { " + inner + " } | for (@a", 1).replace(" | " + inner + "\n", "\n"),
    "delayed_signal": src.replace("ex1 in {", "ex1, go in {").replace(inner, "for (v <- go) { ex1!(*v) } | new n in { go!(*n) }"),
    "nested_literal": src.replace("ex1!(*n)", "ex1!(1)"),
    "consume": src.replace("<<-", "<-"),
}

def independent(term):
    return term.replace('stdout!("A")', '@"result:A"!(a)').replace('stdout!("B")', '@"result:B"!(a)')

def tapped(term):
    first, rest = term.split("\n", 1)
    first = first.replace("stdout(" + chr(96) + "rho:io:stdout" + chr(96) + ")", "stdout")
    return first + '\nfor (@x <= stdout) { @"tap:stdout"!(x) } |\n' + rest

def put(name, term):
    p = out / (name + ".rho")
    p.write_text(term)
    return p

def run(args):
    p = subprocess.run(args, text=True, capture_output=True, timeout=30)
    if p.returncode or p.stderr:
        print(args, p.returncode, p.stdout, p.stderr, flush=True)
        p.check_returncode()
    return p.stdout

def log(msg):
    print(msg, flush=True)
    with (out / "summary.txt").open("a") as f:
        print(msg, file=f)

def counts(lines):
    vals = [v.split(": ", 1)[-1].strip() for v in lines if not v.startswith(("STATE ", "WAITING "))]
    assert all(v in ('"A"', '"B"') for v in vals), vals
    return (vals.count('"A"'), vals.count('"B"'))

hits = {}
with (out / "cli.txt").open("w") as raw:
    for name, term in inputs.items():
        p = put(name, term)
        group = collections.Counter()
        for i in range(10):
            res = run(["target/debug/rhocheck", "--eval", p])
            print(name, i, repr(res), file=raw)
            group[counts(res.splitlines())] += 1
        hits[name] = group
        log(f"rhocheck {name} (A,B)={dict(group)}")

main = P("src/main.rs").read_text()
example = P("examples/n765_probe.rs")
example.parent.mkdir(exist_ok=True)
example.write_text((here / "probe.rs").read_text() + "\n" + main[main.index("async fn runtime()"):])
subprocess.run(["cargo", "build", "--locked", "--example", "n765_probe"], check=True)
exe = P("target/debug/examples/n765_probe")
log("probe sha256 " + hashlib.sha256(exe.read_bytes()).hexdigest())

def state(line):
    return {k:v for k,v in (field.split("=", 1) for field in line.split()[1:11])}

def sample(name, mode, paths, seeds, raw):
    group = collections.Counter()
    for seed in seeds:
        res = run([exe, str(seed)] + paths)
        print(name, mode, seed, res, sep="\n", file=raw, flush=True)
        lines = res.splitlines()
        snapshots = [state(line) for line in lines if line.startswith("STATE ")]
        assert len(snapshots) == len(paths)
        if len(paths) == 2:
            pre = snapshots[0]
            assert [pre[k] for k in ("data","waiting","peeks","indexed","a","b")] == ["0","2","2","1","0","0"], pre
        post = snapshots[-1]
        a,b = counts(lines) if mode == "native" else (int(post["a"]),int(post["b"]))
        if mode == "tap":
            taps = [line.partition("tap_values=")[2] for line in lines if line.startswith("STATE ")][-1]
            a,b = counts(taps.split(",") if taps else [])
            assert a+b == int(post["tap"])
        fields = ",".join(post[k] for k in ("data","waiting","peeks","indexed","equal","private"))
        group[f"{a},{b},{fields}"] += 1
        if mode=="split" and name!="consume" and (a or b):
            assert post["equal"] == "true", post
    log(f"{mode} {name} {dict(group)}")

log("probe fields A,B,ex1_data,waiters,peeks,join_entries,split_payload_matches,private_payload")
with (out / "store.txt").open("w") as raw:
    for name, term in inputs.items():
        sample(name, "native", [out / (name + ".rho")], [0]*5, raw)
        sample(name, "tap", [put(name+"-tap", tapped(term))], [0]*5, raw)
        sample(name, "split", [put(name+"-split", independent(term))], range(16), raw)
    # Keep one runtime across the two steps. The first snapshot verifies
    # both peeks are installed before the second evaluation can send.
    stage = independent(src.replace(inner, '@"ready"!(*ex1)'))
    release = 'for (dest <- @"ready") { new n in { dest!(*n) } }\n'
    sample("two_phase","split",[put("stage",stage),put("release",release)],range(16),raw)
log("Collection complete. Compare counts to the two-reader expectation, independently of job status.")

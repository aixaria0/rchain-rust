"""Controlled #785 arm. Add one independent mint on the isolated branch before the two stale claims."""
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import time

spec = importlib.util.spec_from_file_location("drill", Path("tools/ertp-docker-e2e.py").resolve())
drill = importlib.util.module_from_spec(spec)
spec.loader.exec_module(drill)


class Observed(drill.Devnet):
    def record(self, kind, **fields):
        row = {"at": time.time(), "kind": kind, **fields}
        with (self.out_dir / "branch.jsonl").open("a") as f:
            print(json.dumps(row), file=f)
        if kind in {"sample", "failure", "cut", "heal", "selection", "receipts"}:
            print(kind, json.dumps(fields)[:2500], flush=True)

    def deploy_auto(self, index, paths, **kw):
        if paths[0].name == "s5_victim_dep.rho":
            extra = self.deploy_auto(index, [drill.FIXTURES / "s5_victim_reg.rho"], **kw)
        else:
            extra = []
        rows = super().deploy_auto(index, paths, **kw)
        if not kw.get("wait_final", True):
            self.branches = getattr(self, "branches", []) + rows
        self.record("receipts", node=index, records=rows)
        return extra + rows

    def disconnect_node(self, index):
        super().disconnect_node(index)
        self.record("cut", node=index)

    def connect_node(self, index):
        super().connect_node(index)
        self.record("heal", node=index)

    def _missing_branch_work(self, index, agreed, work, cache, deadline):
        missing = super()._missing_branch_work(index, agreed, work, cache, deadline)
        if not hasattr(self, "points"):
            self.points = {}
        if agreed["block"] not in self.points:
            self.points[agreed["block"]] = agreed
            self.record("selection", agreed=agreed, missing=missing)
        return missing

    def observe(self):
        until = time.monotonic() + 120
        seen = set()
        points = list(self.points.values())
        for point in (points if len(points) <= 5 else points[:3] + points[-2:]):
            h = point["block"]
            for node in range(self.validators):
                values = {}
                for probe in ["dep_merge", "cap_online", "cap_exhausted", "cap_victim"]:
                    term = (drill.FIXTURES / f"s5_probe_{probe}.rho").read_text()
                    try:
                        left = until - time.monotonic()
                        if left <= 0:
                            return
                        data = drill.http_post_json(
                            self.http(node, "/api/v1/explore-deploy-by-block-hash"),
                            {"term": term, "blockHash": h, "usePreStateHash": False},
                            timeout=min(8, left))
                        values[probe] = drill.expr_strings(data["expr"])
                    except Exception as e:
                        values[probe] = repr(e)
                self.record("sample", node=node, point=point, values=values)
            for row in self.branches:
                b = row["status"]["ProcessedWithSuccess"]["block"]["blockHash"]
                for node in range(self.validators):
                    checks = {}
                    for route in ["block/" + b, "is-finalized/" + b,
                                  "deploy/" + row["signature"]]:
                        if time.monotonic() >= until:
                            return
                        try:
                            raw = drill.http_json(self.http(node, "/api/" + route), timeout=3)
                            if route.startswith("block/"):
                                raw = {"block": raw.get("blockInfo"),
                                       "matches": [x["sig"] for x in raw["deploys"]
                                                   if x["sig"] == row["signature"]]}
                            checks[route] = raw
                        except Exception as e:
                            checks[route] = repr(e)
                    self.record("inclusion", node=node, point=h, fixture=row["fixture"], checks=checks)
            todo = [h]
            while todo and len(seen) < 450 and time.monotonic() < until:
                key = todo.pop()
                if key in seen:
                    continue
                body = drill.http_json(self.http(0, "/api/block/" + key), timeout=4)
                block = body.get("blockInfo", body)
                self.record("block", block=block, sigs=[x["sig"] for x in body.get("deploys", [])])
                seen.add(key)
                if int(block["blockNumber"]) > min(r["block_number"] for r in self.branches):
                    todo.extend(block["justifications"])

    def capture_merges(self, index):
        path = self.out_dir / f"traces-{index}"
        p = subprocess.run(["docker", "cp", f"{self.node_name(index)}:/var/lib/rnode/traces",
                            str(path)], capture_output=True, timeout=35)
        if p.returncode:
            self.record("failure", observation=f"No merge traces on {index}: {p.stderr!r}")
            return
        hosts = {r["status"]["ProcessedWithSuccess"]["block"]["blockHash"]
                 for r in getattr(self, "branches", [])}
        summary = {}
        for file in sorted(path.glob("merge-*.json"), key=lambda f: int(f.stem.split("-")[-1])):
            try:
                t = json.loads(file.read_text())
            except ValueError:
                continue
            seen = sorted(hosts.intersection(t["conflict_scope"]))
            dropped = sorted(hosts.intersection(t["rejected_user_hosts"]))
            if not seen and t["predicates"]["ledger_ok"]:
                continue
            group = (t["mode"], tuple(seen), tuple(dropped), t["predicates"]["ledger_ok"])
            if group not in summary:
                summary[group] = [0, t, t]
            summary[group][0] += 1
            summary[group][2] = t
        for n, first, last in summary.values():
            self.record("merge", node=index, count=n, first=first, last=last)
        self.record("merge-totals", node=index, groups=len(summary))

    def stop(self):
        try:
            if hasattr(self, "points"):
                try:
                    self.observe()
                except Exception as e:
                    self.record("failure", observation=repr(e))
        finally:
            try:
                for i in range(self.validators):
                    p = subprocess.run(["docker", "logs", "--timestamps", "--tail", "20000",
                                        self.node_name(i)], timeout=20, text=True,
                                       errors="replace", stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
                    log = p.stdout
                    for key in drill.VALIDATOR_PRIV:
                        log = log.replace(key, "[redacted]")
                    log = re.sub(r"(?i)^.*(?:private[-_ ]?key|secret[-_ ]?key|mnemonic|password).*$",
                                 "[redacted]", log, flags=re.MULTILINE)
                    (self.out_dir / f"validator-{i}.log").write_text(log)
                    self.record("validator-log", node=i, size=len(log), rc=p.returncode)
                    self.capture_merges(i)
            finally:
                super().stop()


drill.Devnet = Observed
raise SystemExit(drill.main())

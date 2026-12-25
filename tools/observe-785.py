"""Read-only sidecar for the pinned #785 control. Propagate the original exit status."""
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import time
from threading import Event, Thread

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
        rows = super().deploy_auto(index, paths, **kw)
        if not kw.get("wait_final", True):
            self.branches = getattr(self, "branches", []) + rows
        self.record("receipts", node=index, records=rows)
        return rows

    def disconnect_node(self, index):
        super().disconnect_node(index)
        self.record("cut", node=index)

    def connect_node(self, index):
        super().connect_node(index)
        self.record("heal", node=index)

    def wait_agreed_finalized(self, indices, min_height, timeout=300):
        # In parallel with the original one-second sampler, retain any earlier
        # all-four observation that meets exactly the original selection rule.
        stop = Event()
        self.early = None

        def first_eligible():
            while not stop.is_set():
                try:
                    infos = [self._finalized_info(i) for i in indices]
                    if len(set(infos)) == 1 and infos[0][0] >= min_height:
                        height, block, root = infos[0]
                        self.early = dict(height=height, block=block, state_root=root)
                        self.record("first-eligible", minimum=min_height, infos=infos)
                        return
                except Exception as error:
                    self.record("read-error", error=repr(error))
                stop.wait(0.2)

        observer = Thread(target=first_eligible, daemon=True)
        observer.start()
        try:
            selected = super().wait_agreed_finalized(indices, min_height, timeout)
        finally:
            stop.set()
            observer.join(timeout=2)
        self.initial = selected
        self.record("selection", minimum=min_height, agreed=selected)
        return selected

    def observe(self):
        # Observe successors without ever feeding a different block back to the gate.
        until = time.monotonic() + 120
        seen = set()
        anchors = [self.initial]
        if self.early and self.early["height"] < self.initial["height"]:
            anchors.insert(0, self.early)
        for n in range(len(anchors) + 3):
            if n < len(anchors):
                point = anchors[n]
            else:
                remaining = until - time.monotonic()
                if remaining <= 0:
                    break
                point = super().wait_agreed_finalized(
                    list(range(self.validators)), point["height"] + 1, min(remaining, 55))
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

    def stop(self):
        try:
            if hasattr(self, "initial"):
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
            finally:
                super().stop()


drill.Devnet = Observed
raise SystemExit(drill.main())

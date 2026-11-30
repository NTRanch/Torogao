#!/usr/bin/env python3
"""lint_registry — the registry lint (DESIGN 2.2, C1 section 6.3).

Runs over the registry tree and refuses (exit 1, violations named) on:

  graph_not_canonical       a stored graph is not the canonical bytes
  graph_hash_mismatch       a graph's SHA-256 != REGISTRY.toml / workflow.toml
  node_banned               a class_type matches the banned-substring list
                            (shell/script/network/download class nodes)
  node_not_allowlisted      a class_type is not on the allowlist
  undeclared_model_reference  a graph binds a model file its workflow.toml
                            does not declare as a hashed artefact — the
                            registry form of "no bare filenames" (C1 5/2.2)
  iris_checkpoint_role      D-1525: the iris artefact bound in a checkpoint
                            role (ckpt_name / unet_name), by name or by hash
  iris_forbidden_role       D-1525: iris bound anywhere except a lora_name
                            (face/eye unify) binding
  qwen_canvas_missing       D-1525/DESIGN 2.5: a graph binding the Qwen
                            edit stack without requires_canvas, without a
                            LoadImage node, or without a required canvas
                            parameter — canvas-less origination
  omni_binding_refused      the omni adapter bound by any graph (it has
                            no binding in this registry, by construction)
  pack_pin_mismatch         a nodes.toml pack pin != the REGISTRY census pin
  pack_not_censused         a nodes.toml pins a pack the census does not hold

Usage: lint_registry.py [registry-dir]   (default: the registry root,
i.e. the parent of this tools/ directory)
"""
import sys
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from registry_lib import canonical_bytes, load_graph, sha256_bytes  # noqa: E402

MODEL_EXTS = (".safetensors", ".pth", ".ckpt", ".gguf", ".sft")
CHECKPOINT_KEYS = ("ckpt_name", "unet_name")


def model_refs(graph):
    """Yield (node_id, class_type, input_key, filename) for model-file
    string inputs anywhere in the graph."""
    for nid, node in graph.items():
        if not isinstance(node, dict):
            continue
        for key, val in (node.get("inputs") or {}).items():
            if isinstance(val, str) and val.lower().endswith(MODEL_EXTS):
                yield nid, node.get("class_type", "?"), key, val


class Lint:
    def __init__(self, root):
        self.root = Path(root)
        self.violations = []
        self.graphs_checked = 0
        tools = self.root / "tools"
        self.allow = tomllib.loads(
            (tools / "allowlist.toml").read_text(encoding="utf-8")
        )
        self.registry = tomllib.loads(
            (self.root / "REGISTRY.toml").read_text(encoding="utf-8")
        )
        self.allowed_types = {n["name"] for n in self.allow["node_types"]}
        self.banned = [s.lower() for s in self.allow["banned"]["substrings"]]
        self.iris_files = set(self.allow["iris"]["files"])
        self.iris_hashes = set(self.allow["iris"]["sha256"])
        self.qwen_files = set(self.allow["qwen_stack"]["files"])
        self.qwen_hashes = set(self.allow["qwen_stack"]["sha256"])
        self.omni_files = set(self.allow["omni"]["files"])
        self.omni_hashes = set(self.allow["omni"]["sha256"])

    def fail(self, kind, where, detail):
        self.violations.append(f"{kind}: {where}: {detail}")

    def check_graph(self, wf_name, rel, graph, raw, declared_files,
                    declared_hashes, meta):
        self.graphs_checked += 1
        if canonical_bytes(graph) != raw:
            self.fail("graph_not_canonical", rel,
                      "stored bytes are not the canonical serialisation")
        for nid, node in graph.items():
            if not isinstance(node, dict) or "class_type" not in node:
                continue
            ct = node["class_type"]
            if any(b in ct.lower() for b in self.banned):
                self.fail("node_banned", rel,
                          f"node {nid} class_type {ct} matches the banned list")
            elif ct not in self.allowed_types:
                self.fail("node_not_allowlisted", rel,
                          f"node {nid} class_type {ct} is not on the allowlist")
        binds_qwen = False
        for nid, ct, key, fname in model_refs(graph):
            if fname not in declared_files:
                self.fail("undeclared_model_reference", rel,
                          f"node {nid} ({ct}) binds {fname}, not declared "
                          "as a hashed artefact in workflow.toml")
            if fname in self.iris_files:
                if key in CHECKPOINT_KEYS:
                    self.fail("iris_checkpoint_role", rel,
                              f"node {nid} ({ct}) binds iris ({fname}) as "
                              f"{key} — D-1525: iris is unify-only")
                elif key != "lora_name":
                    self.fail("iris_forbidden_role", rel,
                              f"node {nid} ({ct}) binds iris ({fname}) as "
                              f"{key} — only a lora_name binding is allowed")
            if fname in self.omni_files:
                self.fail("omni_binding_refused", rel,
                          f"node {nid} ({ct}) binds the omni adapter "
                          f"({fname}) — it has no binding in this registry")
            if fname in self.qwen_files:
                binds_qwen = True
        if declared_hashes & self.iris_hashes:
            for art in meta.get("artefacts", []):
                if art.get("sha256") in self.iris_hashes and \
                        not art.get("role", "").startswith("lora"):
                    self.fail("iris_checkpoint_role", rel,
                              f"workflow.toml declares the iris artefact "
                              f"with role {art.get('role')}")
        if declared_hashes & self.omni_hashes:
            self.fail("omni_binding_refused", rel,
                      "workflow.toml declares the omni adapter as an artefact")
        if binds_qwen or (declared_hashes & self.qwen_hashes):
            has_load = any(
                isinstance(n, dict) and n.get("class_type") == "LoadImage"
                for n in graph.values()
            )
            has_canvas_param = any(
                p.get("kind") == "canvas" and p.get("required")
                for p in meta.get("parameters", [])
            )
            if not (meta.get("requires_canvas") and has_load
                    and has_canvas_param):
                self.fail("qwen_canvas_missing", rel,
                          "graph binds the Qwen edit stack without a "
                          "required canvas (requires_canvas / LoadImage / "
                          "canvas parameter) — canvas-less origination "
                          "is refused (DESIGN 2.5)")

    def run(self):
        pack_census = {p["name"]: p["manifest_sha256"]
                       for p in self.registry.get("pack", [])}
        for wf in self.registry.get("workflow", []):
            name = wf["name"]
            wdir = self.root / wf["dir"]
            meta = tomllib.loads(
                (wdir / "workflow.toml").read_text(encoding="utf-8"))
            nodes = tomllib.loads(
                (wdir / "nodes.toml").read_text(encoding="utf-8"))
            for pin in nodes.get("packs", []):
                if pin["name"] not in pack_census:
                    self.fail("pack_not_censused", name,
                              f"nodes.toml pins {pin['name']}, absent from "
                              "the REGISTRY pack census")
                elif pack_census[pin["name"]] != pin["manifest_sha256"]:
                    self.fail("pack_pin_mismatch", name,
                              f"nodes.toml pin for {pin['name']} != census pin")
            declared_files = {a["file"] for a in meta.get("artefacts", [])}
            declared_hashes = {a["sha256"] for a in meta.get("artefacts", [])}
            entries = []
            if "graph" in wf:
                entries.append((wf["graph"], wf["graph_sha256"]))
                for var in wf.get("variants", []):
                    entries.append((var["file"], var["sha256"]))
            else:
                for g in meta.get("graphs", []):
                    entries.append((g["file"], g["sha256"]))
            for rel, want_hash in entries:
                path = wdir / rel
                graph, raw = load_graph(path)
                got = sha256_bytes(raw)
                if got != want_hash:
                    self.fail("graph_hash_mismatch", f"{wf['dir']}/{rel}",
                              f"sha256 {got} != REGISTRY.toml {want_hash}")
                if "graph" in wf and rel == wf["graph"] and \
                        meta.get("graph_sha256") != want_hash:
                    self.fail("graph_hash_mismatch", f"{wf['dir']}/{rel}",
                              "workflow.toml graph_sha256 != REGISTRY.toml")
                self.check_graph(name, f"{wf['dir']}/{rel}", graph, raw,
                                 declared_files, declared_hashes, meta)
        return self.violations


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else \
        str(Path(__file__).resolve().parent.parent)
    lint = Lint(root)
    violations = lint.run()
    if violations:
        print(f"REGISTRY LINT: FAIL ({len(violations)} violation(s))")
        for v in violations:
            print(f"  {v}")
        return 1
    print(f"REGISTRY LINT: PASS ({lint.graphs_checked} graphs, "
          f"{len(lint.allowed_types)} allowlisted node types)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

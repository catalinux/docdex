"""Aggregate read-only T16 trials without treating model repetitions as independent tasks."""
import argparse
from collections import Counter
import itertools
import json
from pathlib import Path
import random

from t16_navigation import ARMS, INTENTS, PROJECTS, SEED


def metrics(rows):
    def total(field):
        values = [row[field] for row in rows]
        return None if None in values else sum(values)

    return dict(n=len(rows), passed=total("success"), files=total("file_ok"),
                symbols=total("symbol_ok"), reads=total("reads"),
                evaluated=total("evaluated_tokens"), output=total("output_tokens"),
                input_bytes=total("input_bytes"), wall_ms=total("wall_ms"),
                failures=dict(Counter(r["failure"] for r in rows if r["failure"])))


def summarize(rows, repeats):
    index = {(r["project"], r["intent"], r["rep"], r["arm"]): r for r in rows}
    keys = list(itertools.product(PROJECTS, INTENTS, range(repeats)))
    if (repeats < 3 or len(rows) != len(index)
            or set(index) != {(*key, arm) for key in keys for arm in ARMS}):
        raise ValueError("incomplete or duplicated trial matrix")
    for r in rows:
        if type(r["success"]) is not bool or r["success"] != (r["failure"] is None):
            raise ValueError("invalid trial outcome")
    changes = {key: int(index[(*key, "A4")]["success"]) - int(index[(*key, "A3")]["success"])
               for key in keys}
    rng = random.Random(SEED)
    deltas = []
    for _ in range(2000):
        total = sum(changes[p, intent, rep]
                    for p in rng.choices(list(PROJECTS), k=len(PROJECTS))
                    for intent in rng.choices(INTENTS, k=len(INTENTS))
                    for rep in range(repeats))
        deltas.append(round(100 * total / len(keys), 2))
    deltas.sort()
    result = dict(gains=list(changes.values()).count(1), regressions=list(changes.values()).count(-1),
                  success_delta_pp_ci95=[deltas[49], deltas[1949]], arms={})
    for arm in ARMS:
        group = [index[(*key, arm)] for key in keys]
        result["arms"][arm] = {
            "by_intent": {kind: metrics([r for r in group if r["intent"] == kind]) for kind in INTENTS},
            "project_passes": {p: sum(r["success"] for r in group if r["project"] == p) for p in PROJECTS},
            "different_packets_vs_A4": sum(
                index[(*k, arm)]["packet"] != index[(*k, "A4")]["packet"] for k in keys
                if "packet" in index[(*k, arm)] and "packet" in index[(*k, "A4")]),
        }
    return result


def compare(warm, cold):
    result = dict(cached_input=None, total_input_savings=None, automatic_context=False)
    for name, folder in (("warm", warm), ("cold", cold)):
        manifest = json.loads((folder / "manifest.json").read_bytes())
        if (manifest.pop("cold") is not (name == "cold")
                or manifest["projects"] != {k: v[0] for k, v in PROJECTS.items()}
                or result.setdefault("manifest", manifest) != manifest):
            raise ValueError("different builds, models, projects or trial conditions")
        rows = [json.loads(line) for line in (folder / "trials.jsonl").read_bytes().splitlines()]
        result[name] = summarize(rows, manifest["repeats"])
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("warm", type=Path)
    parser.add_argument("cold", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.warm, args.cold), indent=2))

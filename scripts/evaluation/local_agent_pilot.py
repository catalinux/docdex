"""Experimental local-model A3/A4 pilot on synthetic fixtures, not a release gate."""
import argparse
from contextlib import contextmanager, nullcontext
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import shutil
import socket
import subprocess
import tempfile
import time
from types import SimpleNamespace
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener

from agent_driver import FixtureTools, run_agent
from a3_a4_cases import PAIRS
from corpus import CASES, case_spec, digest, oracle, restore, snapshot
from daemon import serve
from run import manifest as simulator_manifest


ROOT = Path(__file__).resolve().parents[2]

# Private symbol labels for the first edit attempt. The model never receives these from grading.
TARGET_SYMBOLS = {
    "vue": "cartLimit", "rust": "RETRY_LIMIT", "gateway": "TIMEOUT_MESSAGE",
    "job": "load_job", "spacing": "$panelGap", "rates": "exchange_rate", "locale": "greeting",
    "checkout": "invoiceTotal", "worker": "load_job", "rename": "tax_region", "edited": "badgeTitle",
    "symbol-limit": "cartLimit", "trace-worker": "load_job", "bug-label": "greeting",
    "api-rate": "exchange_rate", "test-total": "invoiceTotal",
}


def select_cases(paired, names):
    pool = PAIRS if paired else CASES
    selected = [case for case in pool if not names or case[0] in names]
    if not selected or (names and set(names) != {case[0] for case in selected}):
        raise ValueError("unknown or empty case selection")
    return selected


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


@contextmanager
def local_ollama(executable):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    env = os.environ.copy()
    env.update(OLLAMA_HOST=f"127.0.0.1:{port}", OLLAMA_NO_CLOUD="1",
               OLLAMA_NOPRUNE="1", OLLAMA_KEEP_ALIVE="10m")
    process = subprocess.Popen([str(executable), "serve"], env=env,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0)
    opener = build_opener(ProxyHandler({}), NoRedirect())

    def request(path, payload=None, timeout=10):
        data = None if payload is None else json.dumps(payload, ensure_ascii=False).encode("utf-8")
        req = Request(base + path, data=data, headers={"Content-Type": "application/json"})
        with opener.open(req, timeout=timeout) as response:
            return json.load(response)

    try:
        for _ in range(120):
            if process.poll() is not None:
                raise RuntimeError("temporary local model service exited")
            try:
                tags = request("/api/tags", timeout=1)
                break
            except OSError:
                time.sleep(.25)
        else:
            raise TimeoutError("temporary local model service did not start")
        yield request, tags
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def model_adapter(request, model, seed):
    def generate(messages, timeout):
        response = request("/api/generate", {
            "model": model, "prompt": json.dumps(messages, ensure_ascii=False),
            "format": "json", "stream": False, "think": False, "keep_alive": "10m",
            "options": {"seed": seed, "temperature": 0, "num_ctx": 8192, "num_predict": 256},
        }, timeout=timeout)
        return response.get("response"), response.get("prompt_eval_count"), response.get("eval_count")
    return generate


@contextmanager
def cold_trial(executable, model, expected_digest, seed):
    # One private service per arm, with no request to the model before timing.
    with local_ollama(executable) as (request, tags):
        if not any(item.get("name") == model and item.get("digest") == expected_digest
                   for item in tags.get("models", [])):
            raise RuntimeError("local pilot model changed between trials")
        yield model_adapter(request, model, seed)


def task_text(case):
    _, _, prompt, hint, before, after, *_ = case
    text = f"Task: {prompt}\nSearch hint: {hint}."
    if before is not None:
        text += f"\nReplace {json.dumps(before, ensure_ascii=False)} with {json.dumps(after, ensure_ascii=False)} in the appropriate source."
    else:
        text += "\nIf no matching implementation exists, finish with not_found and do not edit."
    return text


def grade(case, repo, result):
    files = {path: (repo / path).read_bytes().decode("utf-8") for path in snapshot(case[0])}
    expected_answer = "done" if case[4] is not None else "not_found"
    return (result["failure"] is None and result["answer"] == expected_answer
            and digest(files) == oracle(case)[1])


def grade_navigation(case, trace):
    target, line = case[6:8]
    if target is None:
        return {"first_file_correct": None, "first_symbol_correct": None}
    path_hash = hashlib.sha256(target.encode("utf-8")).hexdigest()
    symbol_hash = hashlib.sha256(TARGET_SYMBOLS[case[0]].encode("utf-8")).hexdigest()
    model_events = [event for event in trace if event["origin"] == "model"]
    first_file = next((event for event in model_events if event["action"] in ("open", "replace")), {})
    first_edit = next((event for event in model_events if event["action"] == "replace"), {})
    start, end = first_edit.get("edit_span", (0, 0))
    return {"first_file_correct": first_file.get("path_sha256") == path_hash,
            "first_symbol_correct": (first_edit.get("path_sha256") == path_hash
                                     and first_edit.get("symbol_sha256") == symbol_hash
                                     and start <= line <= end)}


def run(args):
    binary = args.binary.resolve(strict=True)
    ollama_path = shutil.which(str(args.ollama))
    if not ollama_path or args.model.lower().endswith("-cloud"):
        raise ValueError("a local Ollama executable and non-cloud model are required")
    if args.repeats < 1 or args.timeout <= 0 or args.token_budget <= 0 or args.max_turns <= 0:
        raise ValueError("pilot limits must be positive")
    root = (ROOT / "target" / "evaluation").resolve()
    output = args.out.resolve()
    if output == root or not output.is_relative_to(root):
        raise ValueError("output must be a new directory under target/evaluation")
    paired = getattr(args, "paired_cases", False)
    selected = select_cases(paired, args.case)
    route_context = getattr(args, "route_context", False)
    prefetch_context = getattr(args, "prefetch_context", False)
    if route_context and prefetch_context:
        raise ValueError("choose one initial context policy")
    output.mkdir(parents=True, exist_ok=False)
    with local_ollama(ollama_path) as (request, tags):
        model = next((entry for entry in tags.get("models", []) if entry.get("name") == args.model), None)
        if not model or not model.get("digest"):
            raise ValueError("model is not installed locally; no download attempted")
        version = request("/api/version").get("version")
        cold = getattr(args, "cold_model", False)
        if not cold:
            warm = model_adapter(request, args.model, args.seed)
            warm([{"role": "user", "content": 'Return the JSON object {"ok":true}.'}], 300)
        source = simulator_manifest(binary, SimpleNamespace(
            query_mode="hint", generated_ranking=args.generated_ranking, timeout=args.timeout,
            budget=args.token_budget, repeats=args.repeats, seed=args.seed, context_aware=False))
        meta = {"schema": 1, "kind": "local-agent-pilot", "model": args.model,
                "model_digest": model["digest"], "ollama_version": version,
                "binary_sha256": source["binary_sha256"], "source_head": source["source"],
                "source_dirty": source["worktree_dirty"], "worktree_sha256": source["worktree_sha256"],
                "harness_sha256": source["harness"],
                "case_set": "a3_a4" if paired else "standard",
                "cases": {case[0]: case_spec(case) for case in selected},
                "arms": ["A3", "A4"], "repeats": args.repeats, "seed": args.seed,
                "token_budget": args.token_budget, "timeout_s": args.timeout, "max_turns": args.max_turns,
                "context_prefetch": prefetch_context, "context_routing": route_context,
                "generated_ranking": args.generated_ranking,
                "model_warmup": not cold, "regression_tests": "not_run", "network": "local model; cloud disabled",
                "input_token_semantics": "Ollama prompt_eval_count summed; cached tokens unknown",
                "model_options": {"seed": args.seed, "temperature": 0, "num_ctx": 8192,
                                  "num_predict": 256, "format": "json", "think": False},
                "os": platform.platform(), "cpu": platform.processor(), "python": platform.python_version()}
        (output / "manifest.json").write_text(json.dumps(meta, indent=2, sort_keys=True), encoding="utf-8")
        rng = random.Random(args.seed)
        with (output / "runs.jsonl").open("x", encoding="utf-8") as stream:
            for rep in range(1, args.repeats + 1):
                for case in selected:
                    arms = ["A3", "A4"]
                    rng.shuffle(arms)
                    for arm in arms:
                        with tempfile.TemporaryDirectory(prefix="docdex-agent-pilot-") as temp:
                            repo = Path(temp).resolve() / "repo"
                            restore(repo, case[0])
                            trial = (cold_trial(ollama_path, args.model, model["digest"], args.seed)
                                     if cold else nullcontext(warm))
                            with trial as generate, serve(binary, repo, args.generated_ranking) as client:
                                start = time.monotonic()
                                tools = FixtureTools(repo, snapshot(case[0]), client, arm)
                                route = tools.initial_action(case[2], case[3]) if arm == "A4" and route_context else None
                                result = run_agent(task_text(case), tools, generate, timeout_s=args.timeout,
                                                   token_budget=args.token_budget, max_turns=args.max_turns,
                                                   prefetch_query=case[3] if arm == "A4" and prefetch_context else None,
                                                   route_action=route, measure_navigation=route_context)
                                success = grade(case, repo, result)
                                row = {"case": case[0], "arm": arm, "run": rep, "success": success,
                                       "failure": result["failure"] or (None if success else "oracle"),
                                       "wall_ms": round((time.monotonic() - start) * 1000, 3),
                                       "build": client.build, "model_warmup": not cold,
                                       "cached_tokens": None, "cost": None,
                                       **result}
                                if not success and row["failure"] is None:
                                    row["failure"] = "oracle"
                                if route_context:
                                    initial = next((event["action"] for event in result["tool_trace"]
                                                    if event["origin"] == "route" and event["status"] == "ok"), None)
                                    row["initial_route"] = initial or ("fallback" if route else "baseline")
                                    row.update(grade_navigation(case, result["tool_trace"]))
                                stream.write(json.dumps(row, sort_keys=True) + "\n")
                                stream.flush()
                                print(rep, case[0], arm, "ok" if success else row["failure"], flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--ollama", default="ollama")
    parser.add_argument("--model", required=True)
    parser.add_argument("--cold-model", action="store_true",
                        help="Start a fresh local model service per arm and time the first model load")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--case", action="append")
    parser.add_argument("--paired-cases", action="store_true", help="Use the seven isolated T16 cases")
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--timeout", type=float, default=300)
    parser.add_argument("--token-budget", type=int, default=16000)
    parser.add_argument("--max-turns", type=int, default=12)
    parser.add_argument("--generated-ranking", choices=("off", "shadow", "on"), default="off")
    initial = parser.add_mutually_exclusive_group()
    initial.add_argument("--prefetch-context", action="store_true", help="Supply initial A4 context using the same search hint")
    initial.add_argument("--route-context", action="store_true", help="Route A4 to an explicit source location or task context and grade first navigation")
    run(parser.parse_args())

# Offline Docdex evaluation pilot

Run from the checkout root with Git, Python 3.10+ and an existing Docdex binary supporting /v1/build-info and MCP. No Python packages, model downloads, user repositories or credentials are required.

```sh
python -B -m unittest discover -s scripts/evaluation -v
python -B scripts/evaluation/run.py target/release/docdexd --out target/evaluation/pilot
python -B scripts/evaluation/run.py target/release/docdexd --out target/evaluation/natural --query-mode natural
python -B scripts/evaluation/run.py target/release/docdexd --out target/evaluation/context-aware --context-aware
python -B scripts/evaluation/report.py target/evaluation/pilot/runs.jsonl target/evaluation/pilot/replay.md
python -B scripts/evaluation/run.py target/release/docdexd --out target/evaluation/check --repeats 1 --check-baseline scripts/evaluation/baselines/hint.json
```

## Experimental local-agent pilot

The separate local-model pilot requires an already installed Ollama executable
and an already installed non-cloud model, explicitly selected by the operator:

```sh
python -B scripts/evaluation/local_agent_pilot.py target/release/docdexd --model qwen3.5:4b --out target/evaluation/agent-pilot
python -B scripts/evaluation/report_agent_pilot.py target/evaluation/agent-pilot
```

The pilot starts a temporary loopback Ollama service with cloud features and
pruning disabled, warms the model, and runs paired A3/A4 trials against separate
synthetic checkouts. It exposes bounded search, reads and exact replacements;
the expected patch and grading hashes are never sent to the model. There is no
shell, arbitrary process execution or access to the user's repositories. The
service configuration is not an operating-system network sandbox. Output is
restricted to a new directory under `target/evaluation`, and contains redacted
per-run metrics, tool counts, hashes and configuration rather than transcripts.
Tool traces record action type, status, origin and, for fixture paths, a SHA-256
identifier. Fixture path hashes are reversible by dictionary lookup and are not
an anonymization mechanism; this pilot must use synthetic fixtures only.
Pass `--prefetch-context` to supply A4 with an initial untrusted `task_context`
packet using the same hint. The prefetch is counted as a tool and MCP call and
its model input is included in provider-reported token counts. This policy is
recorded in the manifest and should be compared separately from agent-chosen use.

`--route-context` compares the normal A3 search flow with an A4 first lookup
chosen by the driver. A single valid `path:line` in the task opens a bounded
source window. A unique basename also works. Ambiguous, absent, or unusable
locations go through `docdex_task_context`. If that call fails with time left,
the agent can still use its usual tools. Both arms are asked to name the symbol
when they propose an edit. The report scores the first agent-requested file
(open or edit) and the first edit's declared symbol, path, and span against
private fixture labels. Driver lookups do not count as agent choices. The
no-answer case is scored separately through the final result.

```sh
python -B scripts/evaluation/local_agent_pilot.py target/debug/docdexd --model qwen3.5:4b --route-context --generated-ranking on --out target/evaluation/agent-routing
python -B scripts/evaluation/report_agent_pilot.py target/evaluation/agent-routing
```

### Adaptive context routing for read-only navigation

`route_initial_navigation` in `agent_driver.py` starts with repo-scoped compact
search. The adaptive arm requests `docdex_task_context` only when the second
distinct file scores at least 95% of the first file's positive score. This is a
relative threshold on one search response. Duplicate hits, a single candidate,
and missing scores do not trigger it. The model receives one initial packet.
If the context call succeeds with source evidence within 4,000 UTF-8 bytes, its
packet replaces the search results. Otherwise the agent receives compact search
results. The agent can refine its search or open a file afterward.

In the real-repository navigation comparison, both arms receive an initial
search for the task text alone and have the same model prompt and read-only
tools. The search-only arm receives that compact result in all cases. The
adaptive arm may substitute context using the rule above. Driver lookups do
not count as the model's first file choice. The evaluator grades the first
explicit file action and the first submitted file and definition separately.

For a candidate-definition comparison, the compact projection accepts the
search query and a scoped `symbols_for` lookup on the indexed snapshot. It
assigns informative query terms on visible lines of verified code to the
innermost indexed definition covering each line. It includes
`definition: {name, line}` when exactly one definition has at least two
matching terms. A single-term query can support a matching normalized symbol
name. A unique signature in a symbol-result summary can also supply its line.
Terms in a definition's visible body count even when its declaration is above
the excerpt. The original hit order, excerpts, and 4,000-byte hit-list cap still
apply. The paired benchmark counts extra symbol lookups separately from the
tokens the model evaluates.

Provider-reported `prompt_eval_count` and `eval_count` are summed after each
model response; cached input is unknown. The budget is checked after each model
call and may be exceeded by that call. The model is warm for all measured runs;
fixtures are synthetic, regression tests are not run, and A0–A2, independent
corpus, cold-model measurements and T16 ablations are not covered. Results are
diagnostic and cannot by themselves satisfy the T16 release decision.

On Windows use target/release/docdexd.exe or the path to the exact CI binary. Pick a fresh output directory for each run. The runner opens runs.jsonl exclusively. Defaults are three repetitions, seed 42, budget 2000 estimated input tokens and ten seconds per request. A one-repeat smoke run is part of the Linux and Windows fork workflow. The semantic test runner for Rust or Node does not drive this Python harness.

## CSV and TSV benchmark

```sh
python -B scripts/evaluation/benchmark_tables.py target/release/docdexd --rows 10000 100000
```

Each trial splits the records across one CSV and one TSV file in a temporary
repository and builds a fresh index. The JSON result includes index time, state
size, and median and p95 request latency after warmup. Unique-key and common-term
queries are measured separately over localhost HTTP and MCP. Each request also
checks the expected number of hits and row provenance.

## What is compared

The simulator sees a prompt and a literal edit instruction. In the default hint mode, all search routes get the same explicit retrieval hint. In natural mode they all get the same task description, with no separate hint. A1 performs literal substring matching even for complete sentences. Compare arms within each mode. A difference between modes also reflects query construction.

The simulator reads ranked files until it finds the first matching literal. It applies a virtual one-file patch and compares the entire resulting synthetic tree with the private expected digest. The negative case requires no returned files. A0 can therefore succeed by abstaining. No program in the synthetic checkout is executed. This is a retrieval diagnostic, not an estimate of autonomous coding success.

With `--context-aware`, A3 requests compact search results, and A3 and A4 count the complete returned MCP payload in the
estimated input. A4 first attempts the edit from a matching source excerpt and
its line range; the simulator checks that excerpt against the initial fixture,
then applies the virtual edit within that range. If no excerpt supplies the
edit, it reads the ranked file and charges that read. If A4 exhausts its paths
without finding the literal, it makes one compact A3 search, charges that entire
response, and reads only new paths within the shared rank and time limits. An
empty no-answer result also triggers that search; an already attempted edit is
never retried based on the private oracle. For this mode the A4
request uses a byte budget of four times the simulator's estimated-token budget,
capped at the tool's 16384-byte maximum. This remains a deterministic simulator,
not an agent experiment. Its retrieval-policy fingerprint differs from the legacy
path-only pilot, so legacy quality baselines are rejected rather than compared.

| Arm | Pilot policy |
|---|---|
| A0 | No search, no supplied file path |
| A1 | Case-insensitive substring scan in sorted path order plus file reads |
| A2 | Native client index unavailable in this standalone runner. The routing test supplies a fake native client. |
| A3 | One real docdex_search MCP call followed by the same file reader |
| A4 | One docdex_task_context call if advertised, otherwise explicitly unavailable. Uses ordered evidence paths for the same reader. |

In legacy mode only the chosen retrieval route is used. Context-aware A4 has the bounded search fallback described above; a wrong edit is still a failure. The runner randomizes arm order per case with a fixed seed. Cases and private grades live outside the indexed tree. The base is a synthetic file map, not a Git history. Rename and resume cases materialize the resulting snapshot. They do not measure watcher behavior or session memory. The initial tree hash and the digest of the base/final hash pair identify the starting delta.

A fresh temporary tree and state are used per arm, case and repetition. A separate probe checks capabilities. The single-repo daemon is started on loopback with web, memory, delegation and MCP IPC disabled. Only synthetic data is indexed. Environment isolation is not a network sandbox. The first request follows indexing, health and MCP initialization. Warm replays the same read-only request immediately. Cold does not flush the OS disk cache. Setup failures stop the run, leaving an incomplete log. Request errors remain in the denominator and make the runner exit nonzero after reporting. Wrong virtual patches remain measurable outcomes.

Each measured request runs inside a reusable worker. The parent starts the clock after worker startup and terminates the worker on deadline, including during blocked file reads. A broken pipe or unexpected worker exit records worker_crash. The next request starts a new worker. The interrupted request is never replayed. The parent keeps ownership of the temporary daemon. Forced timeout and crash rows record the attempted retrieval and initial input estimate only, with unknown worker CPU. Request time excludes worker teardown. Both failures contribute zero to adjusted ranking on graded queries and make the run exit nonzero after reporting.

## JSONL v2

The manifest declares case IDs, fixture hashes and grading status, arm availability, cache modes and repeat count. Regeneration checks the exact Cartesian product, rejects inconsistent fixture hashes and derives report size from the manifest. Legacy v1 replay requires a matching corpus checksum and uses the original five arms and two cache modes. Replay normalizes the manifest in memory for both Markdown and quality summaries. It preserves the raw file and labels the legacy query policy separately.

The evaluation_protocol_hash binds case descriptors (including initial tree and oracle hashes), arm and cache lists, simulator, query mode, scoring and retrieval rules, and rank limit. Update SCORING or RETRIEVAL in report.py when those semantics change. The archived pre-fingerprint logs use the replay rules to derive the hash. An existing fingerprint must match. Baseline references include the measured build and binary SHA-256 separately so different builds can be compared under the same protocol.

Each row identifies case, category, arm, run, cache, manifest, initial_tree, patch_hash and oracle_hash. The manifest separates checkout HEAD, dirty status and a digest of tracked and unignored checkout files, harness digest, binary SHA-256 and served build identity. The checkout digest records state at evaluation time and does not by itself prove which sources produced the binary. It includes CPU, OS, Python, seed, policy, budget and corpus checksum. No query text, absolute local paths, snippets, tokens for authentication or solution text are exported.

- Unavailable arms have success null and an explicit reason. They are excluded from paired deltas. Measured failures have success false. A budget violation is a failed case.
- ranks stores relevance grades in the returned order after path deduplication. Target files score 3, secondary files 1, all others 0. MRR uses the first positive grade. Recall and nDCG use at most ten files. Ungraded questions have null ranking metrics. Each aggregate shows the mean among graded responses with scores and the mean across all graded requests with missing scores counted as zero. A completed search with zero hits has a score of zero. Wrong edits do not erase valid retrieval scores.
- calls counts logical searches and file reads. mcp_calls excludes setup. input_estimate and output_estimate use rounded-up UTF-8 bytes / 4 on simulator-visible JSON. In context-aware mode this includes the full decoded tool payload, but excludes the JSON-RPC envelope. input_tokens, cached_tokens, output_tokens and cost are null because no inference provider ran.
- wall_ms includes retrieval, local reads and virtual edit validation. runner_cpu_ms excludes daemon CPU. rss_bytes samples the daemon working set after a request on Windows or Linux, not peak memory. state_bytes samples the isolated state directory. index_ms and state_bytes describe the same setup for both cache rows.
- Differences are right arm minus left arm. Average paired repetitions per case first, then resample the 12 cases 2,000 times with replacement. These descriptive intervals do not account for variation between projects. Do not apply a rollout threshold to this one-corpus simulator.

For a new baseline, keep the same binary identity or explicitly label the comparison, record the manifest and preserve both raw logs. Regenerate reports with the same report version. A real A2 client, an implemented A4, held-out tasks and actual model usage are required for later roadmap decisions.

## Optional quality gate

Runs write quality.json beside the report. The optional --check-baseline argument compares measured success and failure-adjusted MRR, recall and nDCG to the corresponding reference floors for each listed arm and cache mode. Missing reference groups in the current run, incompatible configuration or any regression beyond floating point tolerance fail after reporting. Repetitions and platform may differ. Only compare like-for-like query modes, budget, timeout, model and corpus. Timings are diagnostic.

Push CI runs smoke tests. In a manual dispatch, select check_evaluation_baseline to enforce both hint and natural references on Linux and Windows. The references cover A3 only until A4 is measurable. Keep approved references separate from the output directory. Review per-case differences before replacing a reference. A failed gate does not update it.

## C4

Use a disposable checkout of Docdex at `4d00743df22cea4461c76e51b3266c90397e1d6c` for all three runs. Keep reports outside that checkout. Run this harness from the working repository. Set `CORPUS` to the disposable checkout and `ORIGINAL` and `FORK` to the two daemon executables. Use a fresh output directory each time.

The recorded Windows checkout used `core.autocrlf=true` at checkout time. Eight files had LF endings in the historical sample. To reproduce their bytes, run this Python snippet **only in the disposable checkout**, before indexing. It overwrites those files with their Git blobs.

```python
from pathlib import Path
import subprocess

assert subprocess.check_output(["git", "rev-parse", "HEAD"]).strip() == b"4d00743df22cea4461c76e51b3266c90397e1d6c"
for path in ("tests/impact_query_controls.rs", "src/conversations/session/reader.rs",
             "scripts/evaluation/test_agent_driver.py", "scripts/evaluation/local_agent_pilot.py",
             "src/impact/parser.rs", "src/knowledge/session_graph.rs", "src/cli/mod.rs",
             "src/index/references/file.rs"):
    Path(path).write_bytes(subprocess.check_output(["git", "show", "HEAD:" + path]))
```

```sh
replay=docs/roadmap/evidence/sprint0/on.json
python -B scripts/evaluation/checkout.py --repo "$CORPUS" --per-kind 30 --replay "$replay" --binary "$ORIGINAL" --mode original --out target/c4/original.json
python -B scripts/evaluation/checkout.py --repo "$CORPUS" --per-kind 30 --replay "$replay" --binary "$FORK" --mode off --baseline target/c4/original.json --out target/c4/off.json
python -B scripts/evaluation/checkout.py --repo "$CORPUS" --per-kind 30 --replay "$replay" --binary "$FORK" --mode on --baseline target/c4/off.json --identifier-study --out target/c4/on.json
```

Each process builds a temporary index with web and memory disabled. `--replay` requires matching cutoff and ordered (ID, kind) pairs for the historical prefix even when the checkout moved. `--baseline` also checks the current absolute checkout path and full case set. IDs bind the query, class, relative target path and target bytes. Compare the three `rank` columns by ID and the on report's `fusion_rank`, `symbols_rank` and `combined_rank` with the [paired CSV](../../docs/roadmap/evidence/c4.csv). Zero represents a miss at ten. The first 60 rows reproduce the case selection from Sprint 0. The remaining 60 come from the same generator and repository.

The offline trial accepts one to eight ASCII identifier tokens. For multiword queries it also searches the lowercase concatenation. Reciprocal rank fusion sums `1 / (60 + rank)` once per path per list, preserving first encounter on ties. The symbol variant promotes exact matches after splitting case and underscores, within the original ten hits. The combined variant promotes matches across the fused union before truncating to ten. Both share symbol lookups for at most 20 candidates per query. No ranking step reads the expected path or case class. Set `DOCDEX_TEST_BINARY` to the fork executable for the separate alias regression in `test_checkout.py`.

Recorded Windows dev builds for the [C4 report](../../docs/roadmap/05-retrieval-engine.md#c4) used the following inputs. The original mode leaves the ranking setting unset and accepts HTTP 404 from `/v1/build-info`. In that case the report leaves build metadata null and records the binary hash.

| Build | Source revision | Executable SHA-256 |
|---|---|---|
| Original v0.2.103 | `9d7d88caef9da271c3a696288d8190ab9f78786a` | `34af0dc99b8ea595be840411ad016f77a25d60f2e33a377cb2b2159eb9959515` |
| Fork off and on | `5ff1114e530a5f347197c9b84c4a5274eb66fe6b` | `52db56fe09214de295eb96bb917f04cd89da960b66e405d48110a909f564e554` |

### Paired C4 timing and manual queries

Use the same pinned corpus, line endings and fork binary as above. Run the following from the working repository with no concurrent benchmarks.

```sh
python -B scripts/evaluation/compare_identifiers.py --repo "$CORPUS" --binary "$FORK" --repeats 3 --out target/c4/paired.json
```

The runner checks the checkout revision, the 120 ordered generated IDs, the indexed targets and the ten-hit limit. It adds [24 fixed queries](../../docs/roadmap/evidence/c4-queries.json) kept outside the indexed checkout. The 16 English requests paraphrase earlier Docdex changes, including PDF cancellation (`73cca74`), telemetry retention (`3234ab8`), LFS handling (`ede0e49` and `208df97`) and Git diff scope (`16ba05e`). Each has one manually selected implementation file. The four partial traces omit the directory or the entire path. Four unrelated tasks check for false positives. These are authored probes. They cannot establish accuracy on actual user traffic, and other relevant files can exist.

Every repeat shuffles cases and then variants per case with a seeded generator. Every variant starts with its own single-query MCP batch. `on` stops there. `symbols` verifies the original list, `fusion` only adds compact retrieval, and `combined` verifies the fused list. `bounded` checks at most four eligible source files in fused order, stops on the first exact normalized definition and moves only that file ahead of the original results. It retains the original order when verification finds nothing. The same identifier gate applies to all four experiments, so punctuation, partial trace syntax and long questions can bypass the extra work.

Latency includes the initial lookup and additional MCP requests, excluding indexing and grading. Requests share a daemon and its caches. The report uses nearest-rank percentiles. Counts in `summary` are summed over repeats, with no-answer cases excluded from Top 1 and Top 10. A false positive is any nonempty result on a negative control. Compare rows by `id` and `run` before attributing changes to a variant. For manual cases the ID is `checkout.digest([kind, query, target])`. Reports omit raw queries, paths and source text.

### Native C4 ranking

Use a binary built with the experimental `focused` mode and the pinned checkout described above. For each run, `--native-ranking` passes the named mode into the isolated daemon. Each case issues one MCP search with a ten-hit limit and no client-side reranking. Run separately on the same machine for latency comparisons.

```sh
python -B scripts/evaluation/compare_identifiers.py --repo "$CORPUS" --binary "$FORK" --native-ranking on --out target/c4/base.json
python -B scripts/evaluation/compare_identifiers.py --repo "$CORPUS" --binary "$FORK" --native-ranking focused --out target/c4/focused.json
python -B scripts/evaluation/run.py "$FORK" --query-mode natural --generated-ranking on --out target/c4/shop-on --repeats 1
python -B scripts/evaluation/run.py "$FORK" --query-mode natural --generated-ranking focused --out target/c4/shop-focused --repeats 1 --check-baseline target/c4/shop-on/quality.json
```

Check the case digest, binary hash, cutoff and repeat count before pairing rows by `(id, run)`. Count lost Top 10 targets separately from newly recovered ones. For negative controls compare `hits` with zero. The shop fixture uses synthetic tasks and a simulated edit oracle. Set `DOCDEX_TEST_BINARY` to the same executable for the MCP regression tests, including a separate shipping example.

### Checking native ranking parity across builds

Use the current harness for both binaries. Run on the same host and checkout without concurrent compilation. Both binaries must support the same ranking mode. Use fresh output filenames.

```sh
python -B scripts/evaluation/compare_identifiers.py --repo "$CORPUS" --binary "$BEFORE" --native-ranking focused --out target/c4/before-perf.json
python -B scripts/evaluation/compare_identifiers.py --repo "$CORPUS" --binary "$AFTER" --native-ranking focused --check-pages target/c4/before-perf.json --out target/c4/after-perf.json
```

`--check-pages` checks the case digest, pinned revision, limit, repetition count, mode and per-case ranks. Native runs also hash each ordered list of (document ID, relative path, score) after the timer stops. The check rejects missing pages, duplicates and changes anywhere in the returned list, including tied results and rows within one file. It requires a reference with `page_digest` values. It does not enforce a timing threshold or compare snippets. Review p50 and p95 alongside the paired results.

### Release comparison on Docdex and Tokio

Use Python 3.12+ and the disposable `CORPUS` with the exact revision and line endings described [above](#c4). Set `TOKIO_CRATE` to the cached Cargo archive `tokio-1.50.0.crate` under `$CARGO_HOME/registry/cache/<registry>/`. The runner checks its SHA-256 against the pinned value from Cargo.lock before unpacking it in a temporary directory. It never builds Tokio. Keep the output directory outside both corpora and stop other test or build jobs before measuring.

```sh
cargo build --offline --locked --release --bin docdexd
python -B scripts/evaluation/validate_c4.py --repo "$CORPUS" --binary target/release/docdexd --tokio-crate "$TOKIO_CRATE" --out target/c4/release-check
```

On Windows use the executable with the `.exe` extension. Only the build command selects the release profile. The runner records the binary hash and build identity. It checks the Docdex sample digest from the dev comparison and the independent [Tokio cases](../../docs/roadmap/evidence/c4-tokio.json). Each positive case has one implementation file as its target. The `single` requests use generic editing verbs and one relevant term. The `exact` controls cover two symbols and two paths. The English questions were authored for this evaluation before retrieval. Treat them as regression cases after reviewing results.

The runner visits Docdex and then Tokio. Each project runs `on` then `focused` with separately built temporary indexes, matching indexed paths, disabled web and memory, the same seeded order and three repetitions. Each time measures one ten-hit MCP batch request including local transport, excluding indexing. No warmup is discarded. Rerun with a fresh output directory to gauge timing variation.

`c4-release.json` counts targets once and computes nearest-rank p50 and p95 over all timed calls. It reports both Top 10 losses and gains. Changes refer to one-based positions in the input order (Docdex manual cases then generated cases, or Tokio JSON order). A zero rank is a miss. For negative controls the reported value is the hit count. Missing, duplicate or unstable observations invalidate the comparison. A valid comparison can show worse retrieval. Review the changes before deciding whether to enable the mode. Four local per-mode reports retain the individual timings and page digests for [parity checks](#checking-native-ranking-parity-across-builds).

Add `--check-followup` to the release command to check known regressions and replay 50 extra Docdex requests and the [16 extra Tokio cases](../../docs/roadmap/evidence/c4-followup.json) after the original requests in each mode. The original cases and timing groups stay unchanged.

The Docdex follow-up takes the next 30 descriptions from the deterministic generator after the original 120 generated cases. It appends [eight short phrases, eight natural questions and four negative controls](../../docs/roadmap/evidence/c4-unseen.json). The runner verifies the combined digest and rejects duplicate queries, overlap with the original questions and missing targets. The manual cases are authored probes. Treat this set as regression coverage after the first evaluation.

The check requires the following results in `focused` mode.

- The CSV reader description must rank `src/index/table.rs` in the first four results. The partial trace for the same file is a separate case.
- The original host resolution question must rank `src/net/lookup_host.rs` in the first six results.
- The question about distinguishing a panic from cancellation must return `src/runtime/task/error.rs` first. The exact `TcpListener` query must return `src/net/tcp/listener.rs` first. The natural question about accepting connections has the same target and is scored separately.
- All 222 positive requests must return their target in the top ten. This includes each of the 46 extra Docdex targets and the 12 extra Tokio targets. The runner checks each case individually so a gain on one request cannot hide a miss on another.
- All 16 negative controls across both projects must return zero hits.

The runner writes individual extra rows to `docdex-followup.json` for Docdex and `followup.json` for Tokio. In `c4-release.json`, each project has separate `followup` metrics. Docdex reports `focused_csv_rank` and Tokio reports `focused_host_rank`, `focused_join_error_rank` and `focused_tcp_listener_rank`.

With `--check-followup` the runner also replays all 194 Docdex cases once through `docdex_search` in focused mode after the timed batch requests. This route applies an additional relevance check to the excerpts. Every one of the 186 targets must survive in the first ten hits and all eight negative controls must stay empty. The `focused_direct` field records the counts and a digest of ranked pages. These calls use `repo_only=true` and are excluded from batch latency statistics.

### Concurrent C4 replay

Use the release binary and pinned Docdex checkout above. Supply a private UTF-8 JSONL file or pipe it through `--queries -`. Keep the input outside the checkout and out of version control. Review it for sensitive text and assign targets before running retrieval. Provide at least eight distinct queries. For example, these records illustrate the three ways to label a query.

```jsonl
{"query":"parse a source file for imports","expected":"src/impact/parser.rs","kind":"description"}
{"query":"nonexistent_fixture_symbol_38492","expected":null}
{"query":"index update"}
```

An indexed file identifies a positive target. Its optional kind is `identifier`, `terms` or `description` (default). Use explicit `null` only when any result is a false positive. Omit `expected` for searches without a relevance judgment. These still contribute to timing and stability checks. The report contains aggregates and digests. Reproducing the exact history requires the same private input in the same order.

```sh
python -B scripts/evaluation/c4_concurrency.py --repo "$CORPUS" --binary target/release/docdexd --queries "$PRIVATE_JSONL" --repeats 3 --out target/c4/concurrency.json
```

The runner starts an isolated local daemon for `off` and then `focused`. It replays history and the 194 public Docdex controls separately through `docdex_search` with `repo_only=true` and limit 10. An untimed serial pass per group and mode establishes reference pages. The runner counts each target once and rejects any change in ordered document IDs, paths, scores, line bounds or snippets across repetitions and concurrency levels. Review gains and losses against `off` separately. A stable page can still miss a target.

Each round shuffles queries with the same seed across modes and rotates the order of the 1, 4 and 8 client runs. Each client owns its MCP connection state. A barrier releases one wave at a time. Full waves count as overlapping if all client call intervals intersect. At least one such wave per round and level is required. This measures concurrent in-flight requests at the client. It cannot establish how many threads executed inside the daemon.

Nearest-rank p50 and p95 pool individual MCP call times including local transport and decoding, excluding the barrier and result checks. Throughput includes coordination and checks. Partial final waves contribute to both metrics. Keep other builds and tests idle. Treat this as a warm burst workload with sequential mode runs. It does not model sustained arrival rates or establish the significance of small timing differences.

The [recorded report](../../docs/roadmap/evidence/c4-concurrency.json) adds sampling metadata and two checks run separately with the same helpers.

* For Tokio, extract the verified archive as in `validate_c4.py`. Use a fresh daemon per mode, concatenate `tokio_samples(paths)` and `tokio_samples(paths, followup=True)`, and call `replay(connect_workers(first, 8), samples, 3)`. Check the binary, file list and sample digests against [the earlier run](../../docs/roadmap/evidence/c4-direct.json).
* For the second history run, start `focused` then `off` with separate indexes. Keep both running. Allow up to 40 hits for untimed diagnostics, retaining limit 10 for all measured calls. Recheck serial quality, then probe misses with direct limit 40 and batch limit 10. Run `measure` with round indices 3, 4 and 5, rotating widths as in `replay`. Measure both modes at each width, starting with `focused` and reversing the pair after each width. Report this series separately.

For a replay with manually reviewed negative controls, use
[`--require-confirmed-negatives`](c4_negatives.md). This keeps the original sample digest.

#### Investigating the twelve historical misses

For the published follow-up, run `python -B scripts/evaluation/validate_c4.py --history-report docs/roadmap/evidence/c4-history.json` or pass `-` to read JSON from stdin. This offline check compares two `focused` builds. It checks the reference binary, workload and corpus digests, direct history coverage, direct and batch controls, and timed call counts against the recorded protocol. It requires the public baseline `c4-concurrency.json`. The follow-up reports all 114 judged history targets in the first ten, recovering nine descriptions and three multi-term targets. There are no remaining direct misses in that aggregate. It cannot identify individual queries, establish why a target recovered, or verify historical batch ranks. Use the private replay below for new misses.

The offline result includes `history_p95_ms` for 1, 4 and 8 clients. Compare
`measurements` (blocks of synchronized waves) and `paired_waves` independently.
`opposite_directions` flags a rise in one and a fall in the other. An unchanged
value is neutral. This diagnostic alone cannot establish a speedup.

Append `--diagnose-misses` to the concurrent replay command above. Compare the workload, binary and indexed path digests with the [recorded run](../../docs/roadmap/evidence/c4-concurrency.json) before comparing counts. Both daemons must advertise a limit of at least 40. Measured calls still request ten results. After all timing, the runner rechecks each missed direct page against its serial reference, then probes direct search at 40 and single-query batches at 10 and 40. No private text, target paths, snippets or per-query IDs go into the report.

Read `modes.focused.history.misses.groups` starting with a positive `off10`. The [previous investigation](../../docs/roadmap/05-retrieval-engine.md#c4-trafic-mcp-si-concurenta) found one lost description at rank 5 in `off`. Confirm that target privately before adjusting retrieval. It was absent from direct 40 and batch 10. Batch 40 is a new probe. The public aggregates cannot reconstruct that case.

| Signal | Evidence and next check |
|---|---|
| `route_difference` | Batch 10 contains the target. For the four previous cases at ranks 2–5, inspect the individual route's extra `filter_local_content` checks for term overlap and code markers. A route difference alone cannot identify the rejecting condition. |
| `below_top10` | Direct 40 returns the target after position 10. Compare ranking and candidate windows for the three previous ranks 12, 18 and 33. |
| `limit_sensitive` | The wider direct request brings the target into its first ten. Inspect how the limit changes candidate selection. |
| `wide_batch_only` | Only batch 40 finds the target. Compare the wider candidate window and the individual filter together. |
| `not_observed` | Neither route returns the target through 40. Check the label and inspect candidate generation before drawing a conclusion about ranking. |

Zero means absent from that page. Groups retain joint ranks and count each miss once. `in_direct40` and `in_batch10` can overlap. The five previously unresolved misses include the lost description. Compare new and cleared false positives separately for explicit negative controls. Unjudged history never supplies negatives. Use `p95_by_round_ms` to check variability. Client times include transport and cannot separate server queueing from execution.

### Sustained C4 replay

Use the two local release executables identified in [c4-history.json](../../docs/roadmap/evidence/c4-history.json).
Run the workloads separately on an idle host. Supply a clean Docdex checkout at
`4d00743df22cea4461c76e51b3266c90397e1d6c`, the private JSONL described above
(`--queries -` reads stdin), and the checksum-pinned Tokio 1.50.0 archive.

```sh
python -B scripts/evaluation/c4_sustained.py --before BEFORE --after AFTER --repo CHECKOUT --queries PRIVATE.jsonl --seconds 60 --out docdex.json
python -B scripts/evaluation/c4_sustained.py --before BEFORE --after AFTER --tokio-crate tokio-1.50.0.crate --seconds 60 --out tokio.json
```

Both daemons run in `focused` mode with separate indexes. A serial pass warms
each build and records its own top ten for every query. Every subsequent
`docdex_search` call must match the corresponding ordered page, including scores,
line ranges and snippets. Relevance is scored against the original file labels.
Unjudged requests count toward timing and stability only.

Each client sends its next request after checking the preceding page. Only the
start of a block is synchronized. Run 1, 4 and 8 clients in ascending order
(before then after, seed 60), then descending (after then before, seed 61).
Finish the current shuffled pass after reaching the minimum duration. Faster
builds may complete more passes. The Docdex mix interleaves 310 historical
requests and 194 controls. Tokio uses 44 controls on its own index.

Pool individual RPC durations by group across both blocks for nearest-rank
percentiles. Block throughput includes client work and the final drain.
`mean_in_flight` divides total RPC time by elapsed time. The three p95 values
per block group calls by start time across the entire mix. This closed-loop
test measures warm client latency at fixed concurrency. It cannot predict
queue growth at a fixed arrival rate or isolate server execution time.

[c4-sustained.json](../../docs/roadmap/evidence/c4-sustained.json) contains the
two aggregate reports under `docdex` and `tokio`. Keep private inputs outside Git.
Run `python -B -m unittest discover -s scripts/evaluation -p test_c4_sustained.py`
to check scheduling, coverage and consistency with the prior evidence offline.

For the eight-client DAG write comparison use the **after** executable from
`c4-sustained.json` as BEFORE and the new release as AFTER. Append
`--clients 8 --rounds 4` to the Tokio command and `--clients 8 --rounds 2` to
the Docdex command. Use separate output paths. Each even pair of rounds
reverses build order. The first seed is 60 and each round increments it by one.
Compare pooled p95 and divide total calls by total block seconds for throughput.
Inspect individual pairs for reversals. In addition to target ranks,
`quality.<group>.changed_pages` counts differences between the builds' serial
reference pages, including changes to unjudged or negative results. Expect zero
for an optimization that only affects logging.

#### First searches in a fresh process

Replace `--seconds 60` in the two commands above with `--cold`. For the
eight-client comparison against the **after** binary in
[`c4-lexical-load.json`](../../docs/roadmap/evidence/c4-lexical-load.json),
use `--clients 8 --rounds 64` on Tokio and `--clients 8 --rounds 24` on Docdex.
The runner copies each index after the indexer exits, before serving any
serial references. It closes both reference servers before measurement.
Each block starts a new daemon in a fresh directory with an independent
copy of the same snapshot as its paired block. No DAG database, WAL or
other writes from a previous server are reused. The first pair uses the
snapshot from BEFORE and the next uses the one from AFTER, alternating
throughout. Verify that both builds support the same index format and
allow room for four copies of the index in the temporary directory.

Each block runs one shuffled pass with no repeated query after trimming.
Indexing, copying, startup, indexed path checks and client connections are
outside the timer. The OS file cache can stay warm. Work shared inside a
request is allowed.

For a separate measurement with an idle interval after connecting clients,
add `--settle-ms 1000` and use 32 rounds on Tokio and 24 on Docdex. No search
runs during this pause. Keep these results separate from the immediate replay
because initial requests may overlap other startup work.
For [confirmation](../../docs/roadmap/evidence/c4-cold-confirmation.json)
against the previous experimental binary, use 32 immediate Tokio rounds
and 24 Docdex rounds with the idle interval. Keep all blocks.

Both binaries run with `DOCDEX_SEARCH_TIMINGS=1`. The `refill` distribution
includes only calls that recorded `lexical_refill`, converted from microseconds
to milliseconds. These durations are part of the end-to-end times and include
waiting. For those same calls, `refill_lexical` spans both passes and
`refill_mcp` spans the full client request. Compare the latter two if
verification or snippets move between passes. These are nested intervals,
so adding the three durations would count work twice.
The runner rejects missing lexical timings and changes in which
queries trigger a refill. Each report includes SHA-256 digests of the ordered
samples per group (`group_digests`) and their ordered refill subsets
(`refill_digests`). Compare these across reports before comparing performance.
The digests cover labels and targets as well as query text. Keep all private
inputs outside Git. Compare pooled percentiles and total calls per
elapsed block second within the same run. Short blocks include the final
drain and can have an empty time third.

#### C4 tail latency

The [tail report](../../docs/roadmap/evidence/c4-tail.json) uses the cold
protocol above with eight clients. Compare the candidate with the after
binary from `c4-cold-load.json` for `immediate` and `ready`, keeping the
same pair counts and idle intervals. For `review`, compare directly with
the before binary from `c4-cold-confirmation.json` on Tokio with 64 pairs
and no idle interval. The separate `confirmation` repeats the idle Tokio
comparison against the previous commit for 96 pairs. Keep the original
32 pairs and their outliers. Compare pooled p99 within each series. A
44-request block has a p99 equal to its maximum, so a count of block wins
alone does not establish an improvement in the pooled percentile.

The [C4 validation report](../../docs/roadmap/evidence/c4-final.json)
uses the same two releases as the `ready` Tokio comparison in the tail
report. Run the Tokio command above without a client filter for each
series, writing separate files. The `pilot` uses `--seconds 12 --rounds 4`,
`sustained` uses `--seconds 60 --rounds 2` and `ready` replaces the duration
with `--cold --settle-ms 1000 --rounds 12`. For `confirmation` repeat the
cold run with `--clients 8 --rounds 32` and the same idle interval. Compare
each series separately, keeping all outliers.
The `history` entry comes from the [private audit](c4_negatives.md#review-the-historical-sample)
with the candidate binary. Only aggregate counts and fingerprints belong in Git.

The [empty-page recovery report](../../docs/roadmap/evidence/c4-recovery.json)
uses the candidate from `c4-final.json` as its baseline. Repeat the Tokio
`sustained` and `ready` runs above plus `sustained_reverse`, `paired` and
`paired_reverse` below.
The `pilot` object records the first implementation before reusing
rejected candidates. It also includes `confirmation` and `reverse`.
For `paired`, use
`--same-index --seconds 3 --rounds 16` without a client filter. This
copies the baseline index before either warm server opens it. Each
server owns its state. Alternate build order and concurrency levels as
in the sustained run. For `confirmation`, repeat `ready` with
`--clients 4 --rounds 24`. For `reverse` and `sustained_reverse`,
repeat `paired` and `sustained` respectively with the two executable
arguments exchanged. For `paired_reverse`, repeat `reverse` with
`--clients 4 --rounds 32`. The candidate starts first in these three
reversed runs and its results are under `before`. The two short
reversed runs share the candidate index.
For all final warm runs and the two reversed pilot runs, sample the serving process
with `GetProcessTimes` immediately before and after each `run_block`.
Store the sum of the kernel and user deltas divided by 10,000 as
`server_cpu_ms`. Divide total server CPU time by total completed
requests for each build and concurrency level. Keep pooled percentiles
separate. For the paired comparison, orient each pair by binary digest
and calculate 100 × (candidate / baseline − 1) before taking the median.

For Docdex, replay the 310 pinned
requests and 194 controls in `focused` mode with eight workers, limit ten
and a private copy of the same index for each build. Compare the ordered
page fingerprints returned by `c4_concurrency.search`.

Keep the six previously empty cases separate from the historical labels.
Check the source files identified in the [original review](../../docs/roadmap/05-retrieval-engine.md#c4-la-1-4-si-8-clienti)
against the first hit of each case. Require verified content and compare
the entire excerpt with its one-based inclusive line range in the pinned
checkout. Report only totals. All other pages must match exactly.

### T11 watcher-free report validation

Run the [reconciliation test](../../docs/roadmap/16-consolidation-plan.md#t11-reconciliere-fara-watcher) in WSL and native Linux at the same revision. Use a fresh directory per platform and keep the revision with the evidence. The test detects WSL from the kernel release. A native Linux CI artifact for the same SHA can supply the Linux report.

```sh
run_dir=$(mktemp -d)
export DOCDEX_T11_REPORT="$run_dir/t11-reconciliation.json"
CARGO_TARGET_DIR="$run_dir/target" cargo test --locked --lib same_timestamp_and_size_are_verified_without_watcher
test -s "$DOCDEX_T11_REPORT"
```

CI checks each native report before upload. To check a single platform locally, run
`python -B scripts/evaluation/validate_t11.py --single --linux "$LINUX_REPORT"`
or use the corresponding `--windows` or `--wsl` option. This check alone cannot establish T11 parity.

After both tests pass, supply their original JSON files. Add `--windows "$WINDOWS_REPORT"` to check all three together.

```sh
python -B scripts/evaluation/validate_t11.py --wsl "$WSL_REPORT" --linux "$LINUX_REPORT"
```

The validator checks platform labels, fixture metadata, all five phases, exact source digests, document counts, result lists and independent generation IDs. Deletion must persist across reopen with the same generation. The report format omits the Git SHA and intermediate Rust assertions. Retain the successful test logs and revision alongside the JSON.

#### Reproduce the missing WSL leg for S1

[Run 52129515545](https://github.com/catalinux/docdex/actions/runs/52129515545)
produced the [Linux](../../docs/roadmap/evidence/t11-a8abf4c/linux.json) and
[Windows](../../docs/roadmap/evidence/t11-a8abf4c/windows.json) reports at
`a8abf4c5ec251605f1a9942271d5e750f42e6fd8`. The two JSON files are the original
`t11-reconciliation.json` entries from artifacts 17984325981 and 17984686757,
respectively. The regression test checks their hashes and independent generations.

In a working WSL distribution with the Rust toolchain installed, run the following
in Bash from a checkout containing those two reports. The test compiles a clean
copy of the pinned revision in the WSL filesystem. The validator uses the current
checkout. Keep the printed directory for the raw report and build log.

```bash
(
  set -euo pipefail
  grep -qi microsoft /proc/sys/kernel/osrelease || { echo "WSL kernel required" >&2; exit 1; }
  revision=a8abf4c5ec251605f1a9942271d5e750f42e6fd8
  evidence=docs/roadmap/evidence/t11-a8abf4c
  run_dir=$(mktemp -d /tmp/docdex-t11.XXXXXXXX)
  echo "$run_dir"
  mkdir "$run_dir/source"
  git archive "$revision" | tar -x -C "$run_dir/source"
  export DOCDEX_T11_REPORT="$run_dir/wsl.json" CARGO_TARGET_DIR="$run_dir/target"
  (cd "$run_dir/source" && cargo test --locked --lib same_timestamp_and_size_are_verified_without_watcher) \
    2>&1 | tee "$run_dir/test.log"
  python3 -B scripts/evaluation/validate_t11.py --wsl "$DOCDEX_T11_REPORT" \
    --linux "$evidence/linux.json" --windows "$evidence/windows.json"
  echo "$revision" > "$run_dir/revision.txt"
)
```

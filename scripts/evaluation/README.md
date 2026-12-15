# Offline Docdex evaluation pilot

Run from the checkout root with Git, Python 3.10+ and an existing Docdex binary supporting /v1/build-info and MCP. No Python packages, model downloads, user repositories or credentials are required.

```sh
python -B -m unittest discover -s scripts/evaluation -v
python -B scripts/evaluation/run.py target/release/docdexd --out target/evaluation/pilot
python -B scripts/evaluation/run.py target/release/docdexd --out target/evaluation/natural --query-mode natural
python -B scripts/evaluation/report.py target/evaluation/pilot/runs.jsonl target/evaluation/pilot/replay.md
python -B scripts/evaluation/run.py target/release/docdexd --out target/evaluation/check --repeats 1 --check-baseline scripts/evaluation/baselines/hint.json
```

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

| Arm | Pilot policy |
|---|---|
| A0 | No search, no supplied file path |
| A1 | Case-insensitive substring scan in sorted path order plus file reads |
| A2 | Native client index unavailable in this standalone runner. The routing test supplies a fake native client. |
| A3 | One real docdex_search MCP call followed by the same file reader |
| A4 | One docdex_task_context call if advertised, otherwise explicitly unavailable. Uses ordered evidence paths for the same reader. |

Only the chosen retrieval route is used. There is no fallback search after failure. The runner randomizes arm order per case with a fixed seed. Cases and private grades live outside the indexed tree. The base is a synthetic file map, not a Git history. Rename and resume cases materialize the resulting snapshot. They do not measure watcher behavior or session memory. The initial tree hash and the digest of the base/final hash pair identify the starting delta.

A fresh temporary tree and state are used per arm, case and repetition. A separate probe checks capabilities. The single-repo daemon is started on loopback with web, memory, delegation and MCP IPC disabled. Only synthetic data is indexed. Environment isolation is not a network sandbox. The first request follows indexing, health and MCP initialization. Warm replays the same read-only request immediately. Cold does not flush the OS disk cache. Setup failures stop the run, leaving an incomplete log. Request errors remain in the denominator and make the runner exit nonzero after reporting. Wrong virtual patches remain measurable outcomes.

Each measured request runs inside a reusable worker. The parent starts the clock after worker startup and terminates the worker on deadline, including during blocked file reads. A broken pipe or unexpected worker exit records worker_crash. The next request starts a new worker. The interrupted request is never replayed. The parent keeps ownership of the temporary daemon. Forced timeout and crash rows record the attempted retrieval and initial input estimate only, with unknown worker CPU. Request time excludes worker teardown. Both failures contribute zero to adjusted ranking on graded queries and make the run exit nonzero after reporting.

## JSONL v2

The manifest declares case IDs, fixture hashes and grading status, arm availability, cache modes and repeat count. Regeneration checks the exact Cartesian product, rejects inconsistent fixture hashes and derives report size from the manifest. Legacy v1 replay requires a matching corpus checksum and uses the original five arms and two cache modes. Replay normalizes the manifest in memory for both Markdown and quality summaries. It preserves the raw file and labels the legacy query policy separately.

The evaluation_protocol_hash binds case descriptors (including initial tree and oracle hashes), arm and cache lists, simulator, query mode, scoring and retrieval rules, and rank limit. Update SCORING or RETRIEVAL in report.py when those semantics change. The archived pre-fingerprint logs use the replay rules to derive the hash. An existing fingerprint must match. Baseline references include the measured build and binary SHA-256 separately so different builds can be compared under the same protocol.

Each row identifies case, category, arm, run, cache, manifest, initial_tree, patch_hash and oracle_hash. The manifest separates checkout HEAD, harness digest, binary SHA-256 and served build identity. It includes CPU, OS, Python, seed, policy, budget and corpus checksum. No query text, absolute local paths, snippets, tokens for authentication or solution text are exported.

- Unavailable arms have success null and an explicit reason. They are excluded from paired deltas. Measured failures have success false. A budget violation is a failed case.
- ranks stores relevance grades in the returned order after path deduplication. Target files score 3, secondary files 1, all others 0. MRR uses the first positive grade. Recall and nDCG use at most ten files. Ungraded questions have null ranking metrics. Each aggregate shows the mean among graded responses with scores and the mean across all graded requests with missing scores counted as zero. A completed search with zero hits has a score of zero. Wrong edits do not erase valid retrieval scores.
- calls counts logical searches and file reads. mcp_calls excludes setup. input_estimate and output_estimate use rounded-up UTF-8 bytes / 4 on simulator-visible JSON. This excludes MCP wire metadata. input_tokens, cached_tokens, output_tokens and cost are null because no inference provider ran.
- wall_ms includes retrieval, local reads and virtual edit validation. runner_cpu_ms excludes daemon CPU. rss_bytes samples the daemon working set after a request on Windows or Linux, not peak memory. state_bytes samples the isolated state directory. index_ms and state_bytes describe the same setup for both cache rows.
- Differences are right arm minus left arm. Average paired repetitions per case first, then resample the 12 cases 2,000 times with replacement. These descriptive intervals do not account for variation between projects. Do not apply a rollout threshold to this one-corpus simulator.

For a new baseline, keep the same binary identity or explicitly label the comparison, record the manifest and preserve both raw logs. Regenerate reports with the same report version. A real A2 client, an implemented A4, held-out tasks and actual model usage are required for later roadmap decisions.

## Optional quality gate

Runs write quality.json beside the report. The optional --check-baseline argument compares measured success and failure-adjusted MRR, recall and nDCG to the corresponding reference floors for each listed arm and cache mode. Missing reference groups in the current run, incompatible configuration or any regression beyond floating point tolerance fail after reporting. Repetitions and platform may differ. Only compare like-for-like query modes, budget, timeout, model and corpus. Timings are diagnostic.

Push CI runs smoke tests. In a manual dispatch, select check_evaluation_baseline to enforce both hint and natural references on Linux and Windows. The references cover A3 only until A4 is measurable. Keep approved references separate from the output directory. Review per-case differences before replacing a reference. A failed gate does not update it.

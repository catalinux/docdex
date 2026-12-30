# T16 A3/A4 pilot

The pilot uses the seven paired fixtures in a3_a4_cases.py and keeps the
model and grades local. It requires a model already installed in Ollama. The
runner never downloads a model and disables cloud access.

Run a real warm-model pilot from the repository root with a release executable.

    python -B scripts/evaluation/local_agent_pilot.py target/release/docdexd.exe --model qwen3.5:4b --out target/evaluation/t16-qwen35 --repeats 3 --paired-cases --route-context --timeout 180 --seed 42
    python -B scripts/evaluation/report_agent_pilot.py target/evaluation/t16-qwen35 --aggregate-only

The summary checks that every case, repetition and arm is present. It reports
paired success gains and regressions, evaluated prompt-token savings, failures
and tool-call counts. Failed runs remain in the denominator, and the paired
regressions remain visible. The aggregate report keeps rollout_gate set to
not_assessed. A pilot result is descriptive evidence only. Do not treat one
synthetic corpus or one local model as a rollout gate.

## Cold model trials

Add `--cold-model` to start a fresh private Ollama service for each arm of
each pair. The timer includes model loading on the first generation, but
excludes starting the service and indexing the fixture. The OS file cache is
uncontrolled. Keep warm and cold trials in separate output directories.

    python -B scripts/evaluation/local_agent_pilot.py target/debug/docdexd.exe --model qwen3.5:4b --out target/evaluation/t16-cold --repeats 1 --paired-cases --route-context --cold-model --timeout 120 --seed 42
    python -B scripts/evaluation/report_agent_pilot.py target/evaluation/t16-cold --aggregate-only

The Ollama runner leaves cached tokens unknown, even on a cold start.
Subsequent turns in a trial may reuse input. For independently measured
rows, the reporter accepts `input_token_semantics = "evaluated_plus_cached"`
in the manifest only when every row supplies nonnegative integer counts for
both evaluated input (`input_tokens`) and additional reused input
(`cached_tokens`). Never use that mode if the first count already includes
cached tokens. Total input savings use both counts once, including failed
trials. The reporter never enables automatic context.

## Independent read-only navigation

Run from the root with Python 3.12+, a local Ollama installation, and the
Cargo registry cache directory containing both archives pinned in
[t16_navigation.py](t16_navigation.py). Only verified public packages are
extracted. The runner never builds the packages or runs their scripts.

```sh
python -B scripts/evaluation/t16_navigation.py --binary "$BINARY" --cache "$CACHE" --model qwen3.5:4b --out target/evaluation/warm
python -B scripts/evaluation/t16_navigation.py --binary "$BINARY" --cache "$CACHE" --model qwen3.5:4b --out target/evaluation/cold --cold
python -B scripts/evaluation/report_t16_navigation.py target/evaluation/warm target/evaluation/cold
```

Each archive supplies one Rust implementation and one Markdown usage task for
the same API. The model sees the API name in both prompts. The oracle checks
file and function together for Rust and expects the example file with no
symbol for Markdown. Track file accuracy separately. Each trial starts with
one retrieval call, allows one more bounded read of a listed path and has
a 90 s deadline. A fresh private Ollama service per cold trial charges model
loading to the trial. Indexes are read-only during trials. Neither the OS file
cache nor the machine load is controlled.

A3 projects compact search results. A4 projects verified task context. Each
of four further variants removes one client-side component from A4. The
filter selects Rust or Markdown by intent. The soft packet budget is 2,000
UTF-8 bytes with a 6,000 byte ceiling for the unbudgeted comparison. The
other two variants remove symbol names or graph edges. Server-side checks
and caps always apply. A variant may produce the same packet as A4. The
report counts differing packets, includes failed trials and resamples first
projects and then tasks, keeping repetitions together. With only two projects
the bootstrap interval is descriptive. Navigation cannot establish editing
success, and unknown cache usage precludes a total input savings claim.

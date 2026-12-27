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

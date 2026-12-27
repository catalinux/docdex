# C4 negative controls

The standard replay keeps the historical sample shape and treats expected-null
as an existing negative-control marker. Its workload digest stays compatible
with the pinned C4 baseline.

For a new private JSONL replay, review each negative against the pinned corpus.
The strict mode requires at least one negative control. Mark every confirmed
negative with both `"expected": null` and `"confirmed_negative": true`. Omit
`expected` for unjudged searches, including queries that returned no hits.

    python -B scripts/evaluation/c4_concurrency.py --binary target/release/docdexd.exe --repo "$CORPUS" --queries "$PRIVATE_JSONL" --out target/c4/strict.json --require-confirmed-negatives

The report records `require_confirmed_negatives: true`. Check the counts in
`modes.focused.history.quality.absent` and compare the new and cleared false
positives with the baseline. The report omits private queries and target paths.

For sustained comparisons pass the same flag to `c4_sustained.py` with
`--repo` and `--queries`. The loader checks the labels before starting the
daemons. Compare `quality.history.before.absent` and
`quality.history.after.absent`, then inspect `new_false_positives` and
`cleared_false_positives` under `quality.history`. The flag is not applicable
to the pinned Tokio workload. Leave it off to reproduce the original replay.

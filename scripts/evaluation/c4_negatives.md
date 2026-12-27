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

## Review the historical sample

Run this locally with the original 310-row input, before changing any labels.

    python -B scripts/evaluation/c4_negative_audit.py --repo "$CORPUS" --queries "$PRIVATE_JSONL"

The audit checks the original workload digest, reads the committed files at
the pinned revision using Git and considers only unjudged single identifiers
with an underscore or a lower-to-upper case transition. It searches paths and
contents first ignoring ASCII case, then ignoring punctuation and whitespace
as well. The public JSON contains counts and the existing corpus and workload
identities. Add `--review-lines` in a private terminal to see the JSONL line
numbers that have no match after normalization. No query text is printed.

A missing spelling can still describe a real symbol. Check the original
intent, aliases and related implementations independently of search results.
Only mark a row in a separate replay if every result would be wrong. Leave
ambiguous requests unjudged and exclude synthetic probes from real negatives.

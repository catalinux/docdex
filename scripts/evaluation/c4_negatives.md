# C4 negative controls

The standard replay keeps the historical sample shape and treats expected-null
as an existing negative-control marker. Its workload digest stays compatible
with the pinned C4 baseline.

For a new private JSONL replay, require an explicit confirmation marker:

    python -B scripts/evaluation/c4_concurrency.py --binary target/release/docdexd.exe --repo . --queries negatives.jsonl --out target/c4/strict.json --require-confirmed-negatives

Every expected-null row must then include confirmed_negative: true. Query text
and paths remain local to the input and are omitted from generated reports.

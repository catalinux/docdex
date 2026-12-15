"""Measure indexing and warm search for synthetic CSV and TSV tables."""

import argparse
import csv
import json
from pathlib import Path
from statistics import median, quantiles
import tempfile
from time import perf_counter
from urllib.parse import urlencode

from daemon import serve


def write_tables(repo, rows):
    for (name, delimiter, start, end) in (
        ("catalog.csv", ",", 0, rows // 2),
        ("catalog.tsv", "\t", rows // 2, rows),
    ):
        with (repo / name).open("w", encoding="utf-8", newline="") as stream:
            writer = csv.writer(stream, delimiter=delimiter, lineterminator="\n")
            writer.writerow(("identifier", "year", "note"))
            for index in range(start, end):
                writer.writerow((f"archivekey{index:08d}", 1800 + index % 200, f"catalogentry section {index % 64:02d}"))


def run_trial(binary, rows, samples):
    with tempfile.TemporaryDirectory() as temp:
        state_root = Path(temp).resolve()
        repo = state_root / "repo"
        repo.mkdir()
        write_tables(repo, rows)
        with serve(binary, repo, "on", state_root=state_root) as client:
            def http(query):
                return client.request("/search?" + urlencode({"q": query, "limit": 5}), 30)["hits"]

            def mcp(query):
                return client.tool("docdex_search", {"query": query, "limit": 5, "compact": True}, 30)["hits"]

            def check_search(search, query, expected):
                hits = search(query)
                if len(hits) != expected or any(
                    hit["provenance"]["anchor_kind"] != "table_row" for hit in hits
                ):
                    raise RuntimeError(f"Unexpected result count or provenance for {query}")
                return hits

            searches = {"http": http, "mcp": mcp}
            # Hit a different part of each file on successive requests.
            exact = [f"archivekey{(i * (rows - 1) // (samples - 1)):08d}" for i in range(samples)]
            results = {}
            for name, search in searches.items():
                for workload, queries, expected in (
                    ("unique", exact, 1),
                    ("shared", ["catalogentry"] * samples, 5),
                ):
                    for query in queries[:3]:
                        check_search(search, query, expected)
                    elapsed = []
                    for query in queries:
                        start = perf_counter()
                        hits = check_search(search, query, expected)
                        elapsed.append((perf_counter() - start) * 1000)
                        if workload == "unique" and hits[0]["provenance"]["fields"]["identifier"] != query:
                            raise RuntimeError(f"Wrong row returned for {query}")
                    results[f"{name}_{workload}"] = {
                        "median_ms": round(median(elapsed), 2),
                        "p95_ms": round(quantiles(elapsed, n=100, method="inclusive")[94], 2),
                    }
            return {
                "rows": rows,
                "build": client.build,
                "index_ms": client.index_ms,
                "state_bytes": client.state_bytes,
                "samples_per_workload": samples,
                "search": results,
            }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--rows", nargs="+", type=int, default=[10_000, 100_000])
    parser.add_argument("--samples", type=int, default=30)
    args = parser.parse_args()
    if args.samples < 2 or any(rows < 5 for rows in args.rows):
        parser.error("Provide at least five rows and two samples.")
    binary = args.binary.resolve(strict=True)
    for rows in args.rows:
        print(json.dumps(run_trial(binary, rows, args.samples), sort_keys=True), flush=True)


if __name__ == "__main__":
    main()

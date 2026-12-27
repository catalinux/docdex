"""Private paired fixtures for A3/A4 preparation. Never added to the pilot or C4."""
import json

from corpus import CASES, case_spec

# Keep corpus.py's tuple format. Only task_text(case) belongs in a model prompt.
# The shared 1.21 and 12 literals, test imports and artifact hits are distractors.
PAIRS = [
    ("symbol-limit", "symbol", "Reduce cartLimit in the cart component", "cartLimit",
     "12", "9", "ui/Cart.vue", 3, []),
    ("trace-worker", "trace", "Normalize the MissingJobKey exception message in load_job",
     "MissingJobKey", "MissingJobKey", "JobIdRequired", "worker/jobs.py", 2, ["tests/test_worker.py"]),
    ("bug-label", "bug", "Use a shorter Romanian welcome in the UI", "greeting",
     "Bună ziua", "Bun venit", "ui/labels.ts", 1, []),
    ("api-rate", "api", "Update the default exchange rate without changing the invoice multiplier",
     "exchange_rate", "1.21", "1.17", "billing/rates.py", 2, []),
    ("test-total", "test", "cart.test.ts needs a corrected invoiceTotal multiplier", "invoiceTotal",
     "1.21", "1.18", "billing/total.ts", 1, ["tests/cart.test.ts", "ui/Cart.vue"]),
    # Preserve the actual moved-file initial state and the no-answer control.
    *(case for case in CASES if case[0] in {"rename", "absent"}),
]


if __name__ == "__main__":
    print(json.dumps({"arms": ["A3", "A4"], "cases": {c[0]: case_spec(c) for c in PAIRS}}, indent=2))

"""Synthetic checkout and private grading data. Only sources enter the index."""
import hashlib
import json
from pathlib import Path


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, ensure_ascii=False).encode()).hexdigest()


BASE = {
    "ui/Cart.vue": """<script setup lang="ts">
import { invoiceTotal } from '../billing/total'
const cartLimit = 12
</script>
<template>Coș 🛒 {{ cartLimit }}</template>
""",
    "ui/_theme.scss": "$panelGap: 12px;\n",
    "ui/cart.scss": '@use "theme";\n.cart { gap: theme.$panelGap; }\n',
    "billing/total.ts": "export const invoiceTotal = (price: number) => price * 1.21;\n",
    "billing/rates.py": "def exchange_rate():\n    return 1.21\n",
    "service/lib.rs": "pub const RETRY_LIMIT: u32 = 12;\n",
    "service/client.rs": 'pub const TIMEOUT_MESSAGE: &str = "GatewayExpired";\n',
    "worker/jobs.py": 'def load_job():\n    raise ValueError("MissingJobKey")\n',
    "ui/labels.ts": 'export const greeting = "Bună ziua";\n',
    "tests/cart.test.ts": "import { invoiceTotal } from '../billing/total';\n",
    "tests/test_worker.py": "from worker.jobs import load_job\n",
    "legacy/tax.py": "def tax_region():\n    return 'old'\n",
    "ui/badge.ts": 'export const badgeTitle = "draft";\n',
    "artifacts/report.json": '{"failed": ["invoiceTotal", "MissingJobKey", "cartLimit"]}\n',
}

# id, class, task, search hint, edit before/after, expected file, line, secondary files
CASES = [
    ("vue", "symbol", "Raise cartLimit to 16", "cartLimit", "12", "16", "ui/Cart.vue", 3, []),
    ("rust", "symbol", "Set RETRY_LIMIT to 8", "RETRY_LIMIT", "12", "8", "service/lib.rs", 1, []),
    ("gateway", "trace", "Normalize panic at client.rs:1 GatewayExpired", "GatewayExpired",
     "GatewayExpired", "GatewayTimeout", "service/client.rs", 1, []),
    ("job", "trace", "ValueError: MissingJobKey in load_job", "MissingJobKey",
     "MissingJobKey", "JobKeyRequired", "worker/jobs.py", 2, ["tests/test_worker.py"]),
    ("spacing", "bug", "Cart panel spacing should be 16px", "panelGap",
     "12px", "16px", "ui/_theme.scss", 1, ["ui/cart.scss"]),
    ("absent", "bug", "Is there a crypto wallet implementation?", "CryptoWallet",
     None, None, None, None, []),
    ("rates", "api", "Change exchange_rate default to 1.25", "exchange_rate",
     "1.21", "1.25", "billing/rates.py", 2, []),
    ("locale", "api", "Update the Romanian greeting", "greeting",
     "Bună ziua", "Salut", "ui/labels.ts", 1, []),
    ("checkout", "test", "cart.test.ts expects a new invoiceTotal multiplier", "invoiceTotal",
     "1.21", "1.19", "billing/total.ts", 1, ["tests/cart.test.ts", "ui/Cart.vue"]),
    ("worker", "test", "test_worker.py expects a KeyError from load_job", "load_job",
     "ValueError", "KeyError", "worker/jobs.py", 2, ["tests/test_worker.py"]),
    ("rename", "resume", "After moving tax_region out of legacy change its default", "tax_region",
     "'old'", "'eu'", "billing/tax.py", 2, []),
    ("edited", "resume", "Finish the partially edited badgeTitle", "badgeTitle",
     '"review"', '"final"', "ui/badge.ts", 1, []),
]


def snapshot(case_id):
    files = BASE.copy()
    if case_id == "rename":
        files["billing/tax.py"] = files.pop("legacy/tax.py")
    if case_id == "edited":
        files["ui/badge.ts"] = files["ui/badge.ts"].replace("draft", "review")
    return files


def restore(root: Path, case_id):
    root.mkdir()
    files = snapshot(case_id)
    for name, body in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(body.encode())
    return digest(files)


def oracle(case):
    key, _, _, _, before, after, target, line, secondary = case
    files = snapshot(key)
    grades = {path: 1 for path in secondary}
    if target:
        grades[target] = 3
        lines = files[target].splitlines(keepends=True)
        assert before in lines[line - 1]
        lines[line - 1] = lines[line - 1].replace(before, after, 1)
        files[target] = "".join(lines)
    return grades, digest(files)


def case_spec(case):
    tree = digest(snapshot(case[0]))
    grades, expected = oracle(case)
    return dict(category=case[1], initial_tree=tree, patch_hash=digest([digest(BASE), tree]),
                oracle_hash=digest([grades, expected]), graded=bool(grades))

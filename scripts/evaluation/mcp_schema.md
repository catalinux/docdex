# Comparing MCP input catalogs (T54)

Use Python 3.10+ from the repository root. Keep the two captures separate and
record both Git revisions or binary hashes. Use the same capture method, server
settings and client profile on both sides. Compare **old → new**.

## T05 exports

With the export hook present on both revisions, run the following in each
checkout. Use a fresh absolute output directory per revision. In PowerShell 7
the first capture looks like this.

```powershell
$env:DOCDEX_TEST_CATALOG_DIR = "$PWD/target/catalog-old"
try {
    cargo test --locked --lib mcp_server::tests::serialized_tools_match_policy_with_and_without_client_capabilities -- --exact
} finally {
    Remove-Item Env:DOCDEX_TEST_CATALOG_DIR
}
```

Check that exactly one test passed. The hook exports the actual serialized
`tools/list` after the policy checks, without initialization credentials.
Repeat with `catalog-new`. Compare each matching pair separately, for example

```sh
python -B scripts/evaluation/mcp_schema.py target/catalog-old/legacy.json target/catalog-new/legacy.json
```

Repeat for `default.json` and `elicitation.json`. A profile name, requested
protocol version or capabilities mismatch invalidates the comparison.

## Comparing existing binaries

For revisions predating the hook, capture both trusted local executables via
the existing disposable evaluation daemon. This uses the legacy client
(`2025-03-26`, empty capabilities), an ephemeral loopback port and fresh
temporary state per capture. The destination file must be new.

```sh
python -B scripts/evaluation/mcp_schema.py --capture-legacy /path/to/old/docdexd old.json
python -B scripts/evaluation/mcp_schema.py --capture-legacy /path/to/new/docdexd new.json
python -B scripts/evaluation/mcp_schema.py old.json new.json
```

The comparator matches tools by name. Exit 0 means no detected regression
within the supported checks. Exit 1 means at least one confirmed break. Exit 2
means inconclusive or invalid input. Check all issues even on exit 1.

Each break includes the affected schema path (property path for a required
field) and a synthetic JSON-RPC request. Its complete arguments passed the old
schema and failed the new one. The comparator never executes the request.
Runtime deserialization, policy and side effects are outside this check.

The supported subset covers primitive types and unions, scalar enums, nested
objects, required fields and homogeneous arrays. New optional properties and
tools are additive. Bounds, uniqueness and boolean additional-property rules
constrain witness validation. Changes to these constraints, missing tools,
unsupported constructs such as `pattern`, `$ref` or `oneOf`, and failed witness
synthesis produce explicit `unanalyzable` issues. Even an unchanged unsupported
schema is inconclusive. The check covers the listed changes only.

## Offline checks

```sh
python -B -m unittest discover -s scripts/evaluation -p test_mcp_schema.py -v
python -B -m unittest discover -s scripts/evaluation -p test_a3_a4_cases.py -v
python -B scripts/evaluation/a3_a4_cases.py
```

The last two commands check and describe seven paired synthetic fixtures.
Only the sources restored by `corpus.restore` belong in each independent
checkout. Keep the oracle and manifest outside both. These commands do not
run a model, C4 traffic or the T16 pilot.

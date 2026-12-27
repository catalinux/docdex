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

## Recurring check against a pinned reference

The S1 reference is the set of three T05 exports from
`3fecffd2ef67c582dd1771851434137d7ad9f6a3` with the test-only export hook
from `e3a596649ca3c6ecd15299243aaac81bc38c817f`. Each has 113 tools. Keep
these files in a read-only artifact directory, separate from the new T05
exports. The hashes below identify the original files byte for byte.

Set `DOCDEX_REFERENCE_DIR` to that directory and `DOCDEX_CANDIDATE_DIR` to
the fresh T05 output for the revision being checked. Run from the checkout
root in PowerShell 7 with Python 3.10+ on PATH.

```powershell
$ErrorActionPreference = 'Stop'
$reference = (Resolve-Path -LiteralPath $env:DOCDEX_REFERENCE_DIR).ProviderPath
$candidate = (Resolve-Path -LiteralPath $env:DOCDEX_CANDIDATE_DIR).ProviderPath
if ($reference -eq $candidate) { throw 'Use independent reference and candidate directories' }
$pins = [ordered]@{
    default     = 'A82F0E60AA113C86DE1BA0374E7A6F78DA1B0003ECC99F24E9A48C50E521FA61'
    legacy      = '7BDB141D1C1FC8C8FA03EF007C4DE0D8C788A1FE92F1F08EED5E0259C3A94F5D'
    elicitation = '937E4EDAAF4C05CBF9403E6A894F37078E1778735DA7BFD927B80DB4A6A982A2'
}
foreach ($profileName in $pins.Keys) {
    $old = Join-Path $reference "$profileName.json"
    $new = Join-Path $candidate "$profileName.json"
    if ((Get-FileHash -LiteralPath $old -Algorithm SHA256).Hash -ne $pins[$profileName]) {
        throw "Unexpected reference for $profileName"
    }
    python -B scripts/evaluation/mcp_schema.py $old $new
    if ($LASTEXITCODE -ne 0) { throw "Review $profileName (exit $LASTEXITCODE)" }
}
```

Keep the candidate revision and all three results with the run. Review any
nonzero exit before updating a reference. When deliberately adopting a new
baseline, retain the previous exports and update the revision and hashes
together. The historical 107-tool binary capture covers legacy only.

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
tools are additive. A name already in `required` counts as an existing field
even when its previous value was unconstrained. Bounds, uniqueness, boolean
additional-property rules and the exact `docdex_session_sync` identifier
pattern `^[a-zA-Z0-9._:/@-]+$` constrain witness validation.
Changes to these constraints, missing tools, other patterns, unsupported
constructs such as `$ref` or `oneOf`, and failed witness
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

# SCSS grammar for Docdex

This crate vendors `tree-sitter-scss-modern` **0.4.0** from
<https://crates.io/crates/tree-sitter-scss-modern/0.4.0>, upstream
<https://github.com/alfpricot/tree-sitter-scss-modern>.
The upstream MIT license and attribution are in LICENSE and NOTICE. LICENSE-CSS
preserves the license of the inherited tree-sitter-css grammar.

The upstream grammar and scanner are unchanged. The parser and node types were
regenerated with **tree-sitter-cli 0.25.10**, **tree-sitter-css 0.25.0**, and
**language ABI 14**, for Docdex's existing Tree-sitter 0.22.6 runtime. The Rust
binding and Cargo/build manifests are minimal local adapters. Normal Cargo builds
compile the checked-in C files and require neither Node nor the generator.

To regenerate, copy grammar.js to an isolated scratch directory. In that directory
create package.json containing
`{"private":true,"type":"module","dependencies":{"tree-sitter-css":"0.25.0"}}`,
then run:

```text
npm install --ignore-scripts --no-audit --no-fund
npx --yes --package tree-sitter-cli@0.25.10 tree-sitter generate --abi 14 grammar.js
```

Copy generated src/parser.c, src/node-types.json and src/tree_sitter/ back here.
Keep the upstream scanner.c alongside them. Changes to the grammar, scanner or
generation recipe must update Docdex's SCSS parser/extractor version metadata.

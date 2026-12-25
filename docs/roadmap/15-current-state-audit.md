# 15 · Audit Sprint 0

**25 decembrie 2026 · Docdex 0.2.103 · ramura catalinux · `4d00743df22cea4461c76e51b3266c90397e1d6c`**

**Actualizare Sprint 1.** [T47](06-evidence-memory.md) a trecut testele de stocare si integrare dupa audit. T06 extinde verificarea la [cache, harta si referinte](../../src/repo_manager/scoped.rs), [chat si exporturi HTTP](../../src/api/v1/chat_tests.rs) si [revocare MCP](../../src/api/mcp_http.rs). Rezultatele si totalurile de mai jos descriu exclusiv revizia `4d00743`. [Backlog-ul curent](13-implementation-backlog.md) include ambele remedieri.

La data auditului, primul lucru de reparat era selectia memoriei curente (T47). Pachetul de context exista deja. Decizia ramasa este daca merita activat implicit (T16). Pentru 1.0 raman deschise inclusiv migrarea, recuperarea si verificarea pe platforme. Vezi [ordinea de lucru](16-consolidation-plan.md) si [decizia de lansare](17-release-readiness.md).

## Ce am verificat

Am comparat cele 52 de livrabile si criteriile din [13](13-implementation-backlog.md) cu sursele, testele, configuratia CI si rapoartele locale. Baza este checkout-ul curat de mai sus, doua commituri peste referinta locala `origin/catalinux`. Am verificat legaturile si dependintele prin cautare, simboluri, impact si DAG. Indexul de lucru raporta `eab7076`. Pentru diferente am folosit direct Git si fisierele din HEAD. Graful incomplet, inclusiv pentru Markdown, nu dovedeste absenta unei dependinte. Masuratoarea de mai jos foloseste indexuri temporare.

**Finalizat** inseamna livrabil implementat cu probe pentru scopul indicat. **Partial** inseamna ca lipseste o parte sau o validare ceruta. **Neinceput** inseamna ca nu am identificat livrabilul specific in sursele verificate. **Amanat** este recomandarea de a tine separat suportul conditional si cercetarea. O incadrare locala nu certifica CI la distanta sau instalarea utilizatorului. Numarul de taskuri nu masoara efortul ramas.

**Total · 13 finalizate, 17 partiale, 12 neincepute si 10 amanate.**

## Inventar si urmatoarea verificare

### E0 · Baseline si corectitudine

| ID | Stare | Ce exista si unde | Ce mai trebuie sau ce pastram ca regresie |
|---|---|---|---|
| T01 | Finalizat | [Corpus](../../scripts/evaluation/corpus.py) offline cu 12 cazuri si oracol separat | Pastreaza manifestul identic dupa doua restaurari. Corpusul de agenti reali tine de T16. |
| T02 | Finalizat | [Runner](../../scripts/evaluation/run.py), [teste](../../scripts/evaluation/test_eval.py) si [CI offline](../../.github/workflows/vue-windows.yml) | Pastreaza timeout-urile in numitor, costul necunoscut si bratele indisponibile explicit. |
| T03 | Finalizat | [Pilot v2](03-pilot-baseline.md) regenerat din JSONL, intervale si [raport](../../scripts/evaluation/report.py) | Pastreaza distincte intrarile si cache-ul rece/cald. A2 si A4 lipseau din pilotul original. |
| T04 | Finalizat | [Parser Git](../../src/diff.rs) si [integrare](../../tests/diff_collect.rs), F1 | Pastreaza cazurile a/x.ts, rename, delete, spatii, UTF-8 si continut +++ in cele trei moduri. |
| T05 | Finalizat | [Test catalog serializat](../../src/mcp_server/tests.rs#L483) fata de [politica](../../src/mcp_tool_policy.rs), F6 | Ruleaza cu si fara capabilitati la orice extindere MCP. |
| T06 | Partial | [Chat criptat](../../src/api/v1/chat_tests.rs#L446) separa cai identice si principalii A/B, inclusiv revocare JSON si stream | Completeaza matricea pentru cache, harta, referinte si export la fiecare operatie compusa. |
| T07 | Finalizat | [Manifest](07-egress-manifest.md) si [preview, transport simulat si refuz](../../src/egress.rs#L461) pentru rutele enumerate | Pastreaza zero transmisii la refuz, offline si secret sintetic. Browserul si executabilele externe necesita verificare separata in T44. |
| T47 | Partial | [Cautare vectoriala](../../src/memory/db.rs#L147) cu [penalizare](../../src/memory/ops.rs#L179) si compactare. F2 reprodus mai jos | Acopera fereastra plina, completarea limitata si rezultatul partial explicit prin regresie permanenta. |

### E1 · Context v0

| ID | Stare | Ce exista si unde | Ce mai trebuie sau ce pastram ca regresie |
|---|---|---|---|
| T08 | Finalizat | [Clasare](../../src/index/mod.rs) configurabila off/shadow/on si [teste HTTP/MCP](../../scripts/evaluation/test_surfaces.py) | Pastreaza accesul explicit la raport si preferinta pentru sursa la cautarea codului. |
| T09 | Finalizat | [Provenienta si semnale de rang](../../src/index/mod.rs) verificate pe [suprafetele publice](../../scripts/evaluation/test_surfaces.py) | Pastreaza explicatiile aditive si compatibilitatea cu clientul vechi. |
| T10 | Finalizat | [Generatii](../../src/index/generation.rs), identitate repo/worktree, stare partiala si verificarea snapshot-ului | Pastreaza testele de rebuild, intrerupere si absenta Git. Izolarea modificarilor locale tine de T18. |
| T11 | Partial | [Verificare prin continut](../../src/index/content.rs#L417) inclusiv aceeasi marime si data fara watcher, F4 | Demonstreaza si stergerea dupa reconciliere pe Windows, WSL si Linux, cu jurnal pentru fiecare. |
| T12 | Finalizat | [Intentie si aliasuri](../../src/index/mod.rs#L1952), [MRR pe clase](05-retrieval-engine.md) | Pastreaza [aliasurile izolate intre repo-uri](../../src/index/intent.rs#L118) si caile exacte. Tinta pentru descrieri ramane deschisa. |
| T13 | Finalizat | [Buget](../../src/orchestrator/budget.rs) si [integrare chat](../../src/api/v1/chat_tests.rs), PR #3 integrat in `618540f` | Pastreaza 256/2k/8k, doi tokenizatori, Unicode si buget imposibil. [Nota de inchidere](t13-closeout.md) precede integrarea. |
| T14 | Finalizat | [Serviciu local](../../src/orchestrator/task_context.rs) si [MCP](../../src/mcp_server/task_context.rs) cu cautare, sursa, simboluri si muchii limitate | Pastreaza [referintele, izolarea si omisiunile](../../scripts/evaluation/test_surfaces.py#L146), [refuzul generatiei incomplete](../../scripts/evaluation/test_surfaces.py#L370) si [excluderea surselor modificate](../../src/orchestrator/task_context.rs#L784). |
| T15 | Finalizat | [Instructiuni locale la cerere](../../src/orchestrator/task_context.rs) si [fixture imbricat adversarial](../../scripts/evaluation/test_surfaces.py) | Pastreaza provenienta, limitele si lipsa privilegiilor. Revalideaza dupa schimbarile T14. |
| T16 | Partial | [Simulator](context-aware-simulator.md), [pilot local](../../scripts/evaluation/local_agent_pilot.py) si [comparatie](../../scripts/evaluation/report_agent_pilot.py) | Lipsesc A3/A4 complet, ablatiile si decizia pe criteriile din [03](03-evaluation-framework.md). |

### E2 · Index si identitate

| ID | Stare | Ce exista si unde | Ce mai trebuie sau ce pastram ca regresie |
|---|---|---|---|
| T17 | Partial | [Layout](../../src/state_layout.rs), [SQLite](../../src/sqlite.rs) si [migrare simboluri](../../tests/symbols_schema_migration.rs) | Jurnal reversibil comun, intrerupere dupa fiecare pas si restaurare 0.2.103 cu verificarea continutului. |
| T18 | Partial | [Identificator de worktree](../../src/index/generation.rs#L164) | Separa baza de modificarile locale. Testeaza doua worktree-uri la acelasi HEAD, schimbari opuse, switch si cleanup. |
| T19 | Neinceput | [ID curent dependent de pozitie](../../src/symbols.rs#L2139) | Adauga identitate logica stabila la mutari si linii inserate. Respinge potriviri ambigue si overload-uri. |
| T20 | Partial | [Schema v2](../../src/impact.rs) si [stocare](../../src/impact/store.rs) | Introdu v3 tipizat cu provenienta, migrare v1/v2 si paritate pe cicluri, noduri izolate si limite. |
| T21 | Neinceput | [Simboluri Vue](../../tests/vue_script_symbols.rs) si [parser de impact](../../src/impact/parser.rs#L39) separat, F3 | Adauga muchii din Vue spre TS, Vue si SCSS cu linii si diagnostic pentru expresii nerezolvate. |
| T22 | Neinceput | [Resolver de surse](../../src/libs_source_resolver.rs) si reguli de import existente | Construieste graful de build cu aliasuri si pachete omonime izolate pe workspace. |
| T23 | Partial | [Cache de graf](../../src/impact/store.rs#L569), [adiacenta reconstruita la traversare](../../src/impact/traversal.rs#L184), F5 | O constructie per snapshot, paritate pe graf rar/dens si masurarea RAM. |
| T24 | Amanat | [SCIP propus](07-semantic-graph.md) | Dupa T18/T20, numai pentru limbaje asumate. Masoara precizia si respinge alte revizii sau radacini. |
| T25 | Amanat | [LSP propus](07-semantic-graph.md) | Dupa T24, simuleaza timeout, raspuns expirat si oprire repetata fara proces orfan. |

### E3 · Memorie verificabila

| ID | Stare | Ce exista si unde | Ce mai trebuie sau ce pastram ca regresie |
|---|---|---|---|
| T26 | Partial | [Graf temporal](../../src/knowledge/types.rs), [intervale si invalidare](../../src/knowledge/db.rs) | Unifica evenimentele cu memoria repo. Distinge data faptului de momentul aflarii la corectie retroactiva. |
| T27 | Neinceput | [Metadate memorie](../../src/memory/db.rs) | Leaga faptele de identitate, revizie si digest, cu index invers. La mutare ambigua cere reverificare. |
| T28 | Neinceput | [Recall de sesiune](../../src/conversations/recall.rs) si [memorie repo](../../src/memory/ops.rs) | Valideaza dovezile la citire chiar fara watcher. Faptul expirat ramane doar in istoric, profilul functioneaza independent. |
| T29 | Partial | [Supersesiune si compactare](../../src/memory/db.rs), invalidare in [KG](../../src/knowledge/db.rs) | Verifica atomicitatea scrierii faptului, vectorului si inlocuirii. Testeaza replay, conflict concurent si rollback. |
| T30 | Partial | [Straturi de memorie](../../src/memory_layers.rs) si eliminare de dovezi din [KG](../../src/knowledge/db.rs) | Verifica retragerea deciziei in toate proiectiile, cache-uri si exporturile ulterioare. |

### E4 · Impact si context v1

| ID | Stare | Ce exista si unde | Ce mai trebuie sau ce pastram ca regresie |
|---|---|---|---|
| T31 | Partial | [Diff](../../src/diff.rs) si [expandare pe graf](../../src/impact/traversal.rs) | Dupa T21/T22, masoara recall de cel putin 90% pe exemple etichetate cu stergeri, cicluri si trunchiere declarata. |
| T32 | Neinceput | [Diff structural Git](../../src/diff.rs) ca intrare | Leaga modificarile comune in timp de simboluri. Verifica merge, rename, revert si absenta datelor viitoare. |
| T33 | Neinceput | [Runner de teste](../../src/cli/commands/run_tests.rs) | Leaga teste de cod si explica selectia. La graf partial, configuratie globala sau date lipsa cere suita completa. |
| T34 | Neinceput | [Protocol C](03-evaluation-framework.md) | Compara selectia cu ownership si suita completa, publica economia si fiecare omisiune. |
| T35 | Neinceput | [Context v0](../../src/orchestrator/task_context.rs) | Dupa T16/T28/T31/T33, compara v1 pe corpus separat si aplica pragul de valoare. |

### E5 · Continuitate si integrare

| ID | Stare | Ce exista si unde | Ce mai trebuie sau ce pastram ca regresie |
|---|---|---|---|
| T36 | Partial | [Graf de sesiune](../../src/mcp_server/session_graph.rs), [replay CLI](../../tests/cli_session_replay.rs) | Leaga eroare, cauza, patch si test. Separa erori cu mesaje similare si solutii expirate. |
| T37 | Partial | [Sync, snapshot si explain](../../src/mcp_server/session_graph.rs) din arhiva cu scope explicit, [validare](session-graph-pr1-validation.md) | Capsula portabila cu referinte verificate de doi clienti la aceeasi revizie, fara aprobari, secrete sau profil implicit. |
| T38 | Neinceput | [Harta proiectului](../../src/project_map/mod.rs) | Delta intre manifeste de context, reconstructie identica si invalidare la revocare. |
| T39 | Partial | [Capabilitati](../../src/capabilities.rs) si [docdex_task_context](../../src/mcp_server/task_context.rs) | Delimiteaza fatada optionala din [02](02-target-architecture.md). Testeaza negociere, client minim/vechi, erori si anulare pe HTTP, IPC si stdio. |
| T40 | Amanat | [Observatii runtime propuse](08-change-intelligence.md) | Dupa T07/T33, compara semnalele dinamice cu graful static. Un trace expirat nu restrange suita. |
| T41 | Amanat | [Contracte intre limbaje propuse](07-semantic-graph.md) | Dupa T21/T24, activeaza doar adaptoare cu fixture pozitiv, negativ si cost masurat. |
| T42 | Amanat | [Reguli propuse](08-change-intelligence.md) | Dupa T30/T31, motive deterministe si exceptii cu expirare. Regulile deduse raman consultative. |

### E6 · Stabilizare si lansare

| ID | Stare | Ce exista si unde | Ce mai trebuie sau ce pastram ca regresie |
|---|---|---|---|
| T43 | Partial | [Control resurse](../../src/resources.rs), [watcher](../../src/watcher.rs), [benchmark](../../benches/indexing_bench.rs) | Publica percentile, RAM, recuperare si limite pe fiecare profil din [11](11-performance.md). |
| T44 | Partial | Probe de izolare T06 si [manifest T07](07-egress-manifest.md) | Verificare integrata a operatiilor, starii locale, logurilor si pachetului instalat pe matricea declarata. |
| T45 | Neinceput | [Plan de migrare](12-migration-strategy.md) si CI curent | Construieste candidatul 1.0 identificabil si demonstreaza instalare, upgrade si downgrade pe toate platformele asumate. |
| T46 | Neinceput | [Recomandare Sprint 0](17-release-readiness.md) | Decizie formala a responsabililor dupa T45, cu dovezi, limitari si revenire. |

### E7 · Cercetare optionala

| ID | Stare | Ce exista si unde | Ce mai trebuie sau ce pastram ca regresie |
|---|---|---|---|
| T48 | Amanat | [Experiment B propus](14-context-intelligence.md#t48) | Dupa T16, masoara castigul peste lexical si structural pe holdout, cu limite CPU/RAM. |
| T49 | Amanat | [Selectie ghidata de teste](10-learning-system.md) | Dupa T34/T35, cere cost mai mic la acelasi recall pe date separate. |
| T50 | Amanat | [Calibrare](10-learning-system.md) | Dupa T35/T36, compara cu reguli fixe si elimina modelul fara beneficiu repetabil. |
| T51 | Amanat | [Risc predictiv](10-learning-system.md) | Dupa T32/T34/T42, evalueaza precizia si driftul pe alta perioada. Fara blocare CI. |
| T52 | Amanat | [Legaturi intre repo-uri](13-implementation-backlog.md) | Dupa T44 si numai cu acord bilateral. Revocarea elimina imediat referinta inclusiv din cache. |

## Masuratoare pe proiectul Docdex

Am construit local `docdexd` pe Windows cu Cargo offline, lockfile fixat, profil dev fara simboluri de debug si fara compilare incrementala. Build `50b1deb6-a09e-426e-ae58-ba1b89ee9926`, SHA-256 al executabilului `DCF5FED552CD63F99D56223BD0D809F4ED96676F74E29617354CC9BBF2B91D7D`. Acelasi binar si aceleasi 60 de cazuri in [off](evidence/sprint0/off.json) si [on](evidence/sprint0/on.json), cu directoare de stare izolate.

| Cazuri | Top 1 off → on | Top 10 off → on | MRR@10 off → on | Tinta propusa in [14](14-context-intelligence.md) |
|---|---:|---:|---:|---|
| Cai exacte | 6 → 15 / 15 | 15 → 15 / 15 | 0,6667 → 1 | Pastreaza toate caile |
| Stack trace cu cale | 6 → 15 / 15 | 10 → 15 / 15 | 0,4706 → 1 | Pastreaza toate urmele |
| Simboluri | 13 → 13 / 15 | 14 → 14 / 15 | 0,9000 → 0,9000 | Top 1 ≥ 95% |
| Descrieri | 5 → 6 / 15 | 12 → 12 / 15 | 0,5429 → 0,5762 | Top 1 ≥ 70% |
| **Total** | **30 → 49 / 60** | **51 → 56 / 60** | **0,6450 → 0,8690** | **≥ 90% / ≥ 97% / ≥ 0,92** |

19 ranguri mai bune, 41 identice si zero mai slabe la limita 10. Semnalul de clasare apare in 0/60, respectiv 60/60 raspunsuri. Cu optiunea activa, Top 1 este 81,7% si Top 10 este 93,3%. Pentru pragurile propuse pe un esantion de aceasta marime ar trebui inca 5 raspunsuri corecte pe primul loc si 3 in primele zece. Dintre cele 11 ratari Top 1, 9 sunt descrieri si 2 simboluri. Patru lipsesc complet din primele zece.

[Generatorul](../../scripts/evaluation/checkout.py) alege cate un simbol unic din 60 de fisiere distincte urmarite in Git si indexate. Imparte cazurile in patru clase. Descrierea desparte identificatorul in cuvinte, iar stack trace-ul include calea. Se masoara rangul fisierului prin MCP batch search. Esantionul favorizeaza localizarea si nu masoara succesul unui agent, costul sau latenta. [Masuratoarea istorica](05-retrieval-engine.md) pe doua proiecte avea 90/120 Top 1, 103/120 Top 10 si MRR 0,7892. Corpusurile difera. Singura comparatie pereche de aici este off/on pe acelasi checkout. Comparatia cu distributia originala ramane deschisa.

### Reproducere pe Windows

Dintr-un checkout curat la revizia auditata, cu dependintele deja disponibile, ruleaza in PowerShell. Foloseste aceeasi cale absoluta pentru ambele brate. Amprenta include calea si ID-urile cazurilor. La alta locatie regenereaza ambele rapoarte si compara ID-urile. Un build nou poate avea alt identificator.

```powershell
$env:CARGO_TARGET_DIR = "target/sprint3-pdf-build"
$env:CARGO_PROFILE_DEV_DEBUG = "0"
$env:CARGO_INCREMENTAL = "0"
cargo build --offline --locked --bin docdexd
$bin = "target/sprint3-pdf-build/debug/docdexd.exe"
$out = "target/evaluation/sprint0-4d00743-$(New-Guid)"
New-Item -ItemType Directory -Force $out | Out-Null
$env:DOCDEX_TEST_BINARY = (Resolve-Path $bin).Path
python -B -m unittest discover -s scripts/evaluation -v
python -B scripts/evaluation/checkout.py --repo . --binary $bin --per-kind 15 --mode off --out "$out/off.json"
python -B scripts/evaluation/checkout.py --repo . --binary $bin --per-kind 15 --mode on --baseline "$out/off.json" --out "$out/on.json"
```

## F2 · Reproducere T47

Proba locala temporara foloseste implementarea Rust `MemoryStore` din acelasi build si doua baze temporare independente. Pentru fiecare `k` din {1, 5} am scris `k` randuri „old” cu vectorul [1, 0, 0, 0], la momentele 1…k, apoi „current” la 10 cu [1, 0.01, 0, 0] si `supersedes` continand toate ID-urile vechi. Cautarea foloseste vectorul exact al celor vechi.

| k | `recall_candidates` cu limita k | Cu limita k+1 | `compact_superseded(true)` |
|---|---|---|---|
| 1 | 1 vechi, 0 actuale | actual primul, apoi 1 vechi | 1 din 2 inlocuit, 0 sterse |
| 5 | 5 vechi, 0 actuale | actual primul, apoi 5 vechi | 5 din 6 inlocuite, 0 sterse |

Fisierul principal al bazei a ramas identic octet cu octet si rezultatele au ramas identice dupa simulare. `MATCH` limiteaza candidatii inainte de penalizarea cu factorul 0,1. Un rand eliminat atunci nu mai poate urca in rezultate. Verifica apelantii [MCP](../../src/mcp_server/repo_memory.rs#L109), [search](../../src/search/mod.rs#L1432) si [waterfall](../../src/orchestrator/waterfall.rs#L871) separat. Proba demonstreaza cauza in stocare. Marirea cu un singur loc nu rezolva un numar arbitrar de versiuni. Nu am modificat datele utilizatorului prin aceasta proba.

## Livrabile suplimentare de pastrat la consolidare

Schimbari aparute dupa auditul din 12 decembrie. Nu le numaram din nou in T01–T52.

| Suprafata | Implementare identificata | Verificare de pastrat |
|---|---|---|
| Tabele si documente | [CSV/TSV](../../src/index/table.rs), [legaturi cu arhiva locala](../../src/index/documents.rs) | Pastreaza coordonatele sursei, randurile lungi si limitele la cautarea dupa mai multe coloane. |
| PDF si Git LFS | [Text pe pagini si OCR local la cerere](../../src/index/pdf_text.rs), [rezultate LFS](../../tests/lfs_outcomes.rs) | Reia cele doua teste PDF omise. Distinge un pointer LFS de documentul extras. |
| CSS, SCSS si Vue | [Simboluri CSS](../../tests/css_symbols.rs), [AST SCSS](../../tests/scss_ast.rs), [navigare MCP](../../src/mcp_server/code_tools.rs) | Pastreaza legatura clasa–selector separat de importurile intre fisiere cerute la T21. |
| Diagnostic de indexare | [Statistici pe extensie](../../src/index/extension_stats.rs) si [teste la publicare](../../tests/system_index_stats.rs) | Verifica acoperirea si motivele excluderii la schimbarea generatiei. |
| Transport si sesiuni | [Recuperarea sesiunii MCP](../../src/mcp_proxy.rs), [replay si dovezi](../../src/knowledge/session_graph_tests.rs) | La expirare pastreaza regula de a nu repeta automat apelul. La replay verifica stergerile si evenimentele intarziate. |

## Validare si limite

- F1 si F6 au regresii automate. F2 se reproduce. F3 ramane deschis pentru importurile din Vue, F4 are verificare de continut cu matrice incompleta, F5 are citire reutilizata dar adiacenta reconstruita.
- [Pachetul MCP](../mcp/tool_limits.md) foloseste cautare locala, verifica generatia si digestul si limiteaza sursele. Exista tratament pentru CSV/TSV, fisiere mari si instructiuni locale. Bugetul de caractere al pachetului si bugetul de tokeni din chat sunt diferite. Pentru repo criptat contextul este refuzat. [Graful de sesiune](session-graph-pr1-validation.md) exista independent de capsula T37.
- In Sprint 0 au trecut build-ul Windows si **102 din 104** teste din `python -B -m unittest discover -s scripts/evaluation -v`. Doua teste PDF au fost omise pentru dependinte indisponibile in interpretul folosit (PyMuPDF si Tesseract pentru OCR). Au rulat si cele doua masuratori si proba T47.
- In validarea locala anterioara commitului au trecut 962 teste Rust de biblioteca (3 ignorate) si 4 de integrare din `impact_graph_indexing` si `diff_collect`. Nu le-am rerulat integral in acest audit. Verificarea anterioara A4 pe fixture-uri a dat 22/24 cu ranking oprit si 24/24 activ, cu cazul job ratat la rece si la cald in primul brat.
- Nu am validat distributia instalata, CI la distanta, toate platformele, traficul tuturor adaptoarelor, migrarea reala sau recuperarea la scara. Nu exista suficiente probe pentru a declara implinite T16, T34 si T43–T46.

[Master plan](README.md) · [Backlog si criterii](13-implementation-backlog.md) · [Consolidare](16-consolidation-plan.md)

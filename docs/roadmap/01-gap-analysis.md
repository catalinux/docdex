# 01 · Matrice cercetare → implementare

> Matricea initiala la `8233ba4` ramane aici pentru trasabilitate. Coloana Stare descrie situatia de atunci. Pentru implementarea curenta si diferentele ramase foloseste [inventarul din 25 decembrie](15-current-state-audit.md).

Ordinea reproduce catalogul din raportul primit. E = mecanism existent de reutilizat, P = acoperire partiala, N = contract echivalent negasit pe fluxurile inspectate, X = experiment sau extensie conditionala. N nu afirma absenta oricarei implementari in toate branch-urile. Reperele de cod si limitarile se gasesc in [audit](00-current-state-audit.md).

| Nr. | Oportunitate | Stare | Diferenta concreta | Task |
|---|---|---|---|---|
| 1 | Task Context v0 | P | Waterfall compune surse pentru search si chat. Lipseste contractul de task. | T14 |
| 2 | Retrieval explanations | E | HitProvenance si RetrievalExplanation exista. Extinde la selectia intregului pachet. | T09 |
| 3 | Generated filter | P | vendor exclus implicit la index/mod.rs:168,2881. Artefactele JSON pot totusi intra in rezultate. | T08 |
| 4 | Token packer | P | Bugete locale in chat si memorie. Masoara serializarea finala. | T13 |
| 5 | Exact intent | P | Cautarea lexicala exista. Separa clasele in evaluare. | T12 |
| 6 | Freshness | P | Marker ready si stamps. Expune generatii coerente. | T10 |
| 7 | Context dedup | P | Compunere pe sectiuni. Unifica intervalele intre surse. | T13 |
| 8 | AGENTS minimal | P | tests/cli_agents_apply.rs acopera aplicarea, nu selectia limitata pe task. | T15 |
| 9 | Telemetry | E | metrics si DAG. Coreleaza cu rezultat de task si cost net. | T03 |
| 10 | Content hashes | P | Stamp pe metadata si fallback pe continut. Digest persistent pentru dovezi. | T11 |
| 11 | Worktree overlay | N | Fingerprint repo distinct de baza comuna versionata. | T18 |
| 12 | Stable symbols | P | ID actual contine coordonate. Adauga lineage separat. | T19 |
| 13 | Typed graph | P | Schema v2 are deja kind si migrare. Extinde provenienta. | T20 |
| 14 | SCIP | N | Import semantic versionat negasit in calea symbols. | T24 |
| 15 | LSP | N | Nu am identificat lifecycle de language server in daemon. | T25 |
| 16 | Build graph | P | Resolverele de import si libs nu descriu singure targeturile de build. | T22 |
| 17 | Test graph | N | Exista comenzi de testare. Asociere persistenta cu modificarea negasita. | T33 |
| 18 | Bitemporal memory | P | KG are valid_from_ms, valid_to_ms si invalidated_at_ms. Completeaza perspectiva de inregistrare pentru fapte repo. | T26 |
| 19 | Evidence invalidation | P | Supersesiune explicita. Verifica si continutul referit. | T27, T28 |
| 20 | Contradiction ledger | P | Penalizare si compactare existente. Introdu conflict explicit si replay. | T29, T47 |
| 21 | Repository ACL | E | authorize_repo_access si politici pe tool. Extinde la rezultate compuse. | T05, T06 |
| 22 | Egress manifest | P | Web, delegare si telemetry separate. Previzualizare comuna negasita. | T07 |
| 23 | Context compiler v1 | N | Necesita reunire pe snapshot si evaluare de task. | T35 |
| 24 | Change impact | P | collect_impact_context exista. Corecteaza Git si rezolva simboluri vechi/noi. | T04, T31 |
| 25 | Affected tests | N | Lipseste selector validat fata de ownership. | T33, T34 |
| 26 | Failure memory | P | Conversatii si diary. Leaga incercarea de varianta exacta a codului. | T36 |
| 27 | Debug evidence | P | Import si retrieval de sesiuni. Adauga dovada testului reusit. | T36 |
| 28 | Semantic Git | N | Diff curent nu reprezinta evolutia unei definitii. | T32 |
| 29 | Co-change | N | Extinde istoric fara contaminare cu viitorul. | T32 |
| 30 | Architecture invariants | N | Reguli de proiect declarative peste graf. | T42 |
| 31 | Session capsule | P | Wakeup existent. Adauga referinte verificabile si import minim. | T37 |
| 32 | Context delta | N | Harta cache nu reprezinta un protocol de delta. | T38 |
| 33 | Repo vocabulary | N | Testeaza aliasuri derivate local. | T12 |
| 34 | Query-class fusion | P | RRF in script separat si handler rerank. Valideaza routing. | T12, T48 |
| 35 | Runtime trace | P | Import traces optionale in impact.rs:97. Diferentiaza de executia unui test. | T40 |
| 36 | Cross-language contracts | N | Dovedeste lantul schema-client-handler pe fixture. | T41 |
| 37 | Evidence ADR | P | Diary si KG retin informatii. Adauga ciclu de decizie. | T30 |
| 38 | Predictive risk | X | Cere baza de cazuri istorice etichetate. | T51 |
| 39 | Cross-repo private graph | X | Necesita autorizare in ambele proiecte. | T52 |
| 40 | Executable architecture | X | Prima iteratie ruleaza numai reguli declarate. | T42 |
| 41 | Local reranker | X | Handlerul rerank nu demonstreaza beneficiul unui model. | T48 |
| 42 | Qwen embedding | X | Provideri configurabili. Compara incremental cu lexical. | T48 |
| 43 | PPR | X | Traversare disponibila. Masoara separat propagarea scorului. | T48 |
| 44 | Test-driven retrieval | X | Cere teste legate de modificari. | T49 |
| 45 | Abstention | X | Incepe cu reguli pe dovezi insuficiente. | T35, T50 |
| 46 | Outcome ranking | X | Foloseste rezultate validate si separate temporal. | T50 |
| 47 | Causal slices | X | Compara cu graf static si runtime. | T40, T49 |
| 48 | Local distillation | X | Pilot numai cu date permise si control de stergere. | T50 |

## Cele 20 de issue-uri din raport

Numerele R sunt pozitiile din documentul primit. Nu reprezinta issue-uri publicate pe GitHub. Criteriul verificabil pentru fiecare se gaseste in coloana Acceptare din backlog.

| ID raport | Livrabil | Acoperire |
|---|---|---|
| R1 | Runner comparativ | T01, T02, T03 |
| R2 | Task context v0 | T14, T16 |
| R3 | Token packer | T13 |
| R4 | Provenienta | T09 |
| R5 | Generated files | T08 |
| R6 | Freshness | T10 |
| R7 | Content hash | T11 |
| R8 | Memorie bitemporala | T17, T26 |
| R9 | Dovezi | T27, T28 |
| R10 | Conflicte | T29, T47 |
| R11 | ID stabil | T19 |
| R12 | Graf tipizat | T20, T23 |
| R13 | Worktrees | T18 |
| R14 | SCIP | T24 |
| R15 | LSP | T25 |
| R16 | Impact | T04, T31 |
| R17 | Teste afectate | T33, T34 |
| R18 | Git semantic | T32 |
| R19 | Capsula | T37 |
| R20 | Egress | T07 |

## Ajustari de ordine

Politica de iesire si izolarea preced contextul compus. Pilotul poate folosi intervale fizice la un snapshot fix. Legaturile persistente asteapta identitatea logica. Identitatea stabila precede memoria bazata pe simboluri, dar schema temporala poate fi proiectata independent. Impactul pe diff exista deja, deci incepem prin a-i verifica parserul. Un adaptor semantic lent sau indisponibil nu trebuie sa blocheze pilotul.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

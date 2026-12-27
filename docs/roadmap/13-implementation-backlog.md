# 13 · Backlog de implementare

**Sprint 1 · 27 decembrie 2026** · [Audit si dovezi pentru T01–T52](15-current-state-audit.md) · [Plan de consolidare](16-consolidation-plan.md) · [Pregatirea lansarii](17-release-readiness.md)

**56 de taskuri.** 16 finalizate, 15 partiale, 15 neincepute si 10 amanate. Dintre cele 15 neincepute, trei provin din [comparatia cu proiectele GitHub](#estimarea-extensiilor). La schimbarea unui statut actualizeaza dovada, totalurile din README si planul de consolidare. Pastreaza rezultatele istorice ale auditului.

Pentru T01–T52 pastram ID-urile, dependintele si estimarile initiale. Am precizat criteriile de acceptare dupa comparatia cu proiectele GitHub. Zilele includ cod, teste, review si documentatie pentru un inginer familiarizat cu proiectul. Caile Rust sunt relative la src.

**Prioritate curenta.** [C4](05-retrieval-engine.md#c4-trafic-mcp-si-concurenta) acopera 222/222 tinte de regresie si 114/114 tinte istorice in Top 10. Mai trebuie controale negative reale si repetarea masuratorilor de latenta. T54 a trecut pe toate cele trei profiluri. T53 foloseste un reper separat de C4. T17 si proba WSL pentru T11 avanseaza in paralel. T16 urmeaza dupa T11 si revalidarea T15. [Comparatia pe doua proiecte](14-context-intelligence.md#inainte-de-t13) ramane deschisa. T48–T52 raman amanate. Vezi [prioritatile](16-consolidation-plan.md#prioritati).

P0 acopera etapele 0 si 1. P1 acopera etapele 2–5. T43–T46 sunt obligatorii pentru lansare. T24–T25 si T40–T42 se activeaza doar pentru suportul declarat. Un experiment poate fi inchis cu rezultat negativ si fallback documentat. T48–T52 si T56 sunt P2. T53–T56 intra in bugetul etapelor, fara conditii noi pentru lansarea 1.0.

**Definitia comuna de finalizare.** Inainte de implementare verifica starea repo, cautarea, simbolurile, impactul si limitele grafului. Pentru fiecare task pastreaza in issue manifestul, testul pozitiv si negativ, rezultatul inainte/dupa, impactul asupra compatibilitatii, rollback-ul si linkul catre PR. Actualizeaza documentatia si capabilitatile odata cu comportamentul. Modificarile de persistenta necesita test de intrerupere si izolare. Nicio bifa fara dovada.

## E0 · Baseline si corectitudine · 21–35 zile

| ID | Stare | Dupa | Zile | Livrabil si zona | Implementare | Acceptare si regresie |
|---|---|---|---|---|---|---|
| T01 | Finalizat | - | 2-3 | **Fixati corpusul** · benches + tests | Inregistreaza commit, patch initial, build_id, OS, CPU, model, seed, buget, permisiuni si oracol ascuns. Include Vue/SCSS, Rust si Python. | Doua restaurari produc acelasi manifest. Solutia si testele ascunse nu intra in index. |
| T02 | Finalizat | T01 | 3-5 | **Runner comparativ** · scripts + CI | Implementeaza cele cinci configuratii din 03 cu acelasi runner, timeout, stare izolata si schema JSONL. | CI ruleaza offline cu agent simulat. Costul indisponibil ramane null. Un timeout ramane in numitor. |
| T03 | Finalizat | T02 | 2-3 | **Baseline publicabil** · metrics + benches | Captureaza apeluri, tokeni, ranguri, rezultat patch si consum local. Separa cache rece si cald. | Raport pereche regenerabil din JSONL redactat. Publica local valorile de baza si intervalele. |
| T04 | Finalizat | T01 | 2-4 | **Corecteaza caile Git** · diff.rs + waterfall | Parseaza starea pe sectiune, un singur prefix si ambele cai. Pastreaza stergeri si rename fara hunks. | Fixture cu a/x.ts, delete, rename, spatii, UTF-8 si continut +++ verifica radacinile in toate cele trei moduri. |
| T05 | Finalizat | T01 | 2-3 | **Verifica politica MCP** · mcp_tool_policy + mcp_server | Compara lista serializata efectiv cu politica. Acopera capabilitati conditionale si nume necunoscute. | Nume duplicat sau operatie fara politica esueaza in CI. Clientul vechi pastreaza tool-urile. |
| T54 | Finalizat | T05 | 3-5 | **P0 · Compatibilitatea schemelor MCP** · mcp_server + CI | Compara schemele de intrare publicate in doua revizii pentru acelasi profil de client. Semnaleaza campuri obligatorii noi, tipuri restranse si valori eliminate din enum. Refoloseste [catalogul T05](../../src/mcp_server/tests.rs#L483) si modelul de [comparatie CKB](https://github.com/SimplyLiz/ckb/blob/main/internal/query/breaking.go#L70). | Pentru fiecare incompatibilitate confirmata arata calea campului si o cerere acceptata anterior, respinsa acum. Campurile optionale noi si reordonarea proprietatilor trec. Marcheaza schemele neanalizabile. [Comparatorul si procedura](../../scripts/evaluation/mcp_schema.md) au trecut pe cele trei profiluri T05 fata de `3fecffd`. |
| T06 | Finalizat | T05 | 2-4 | **Izoleaza noile operatii** · auth + repo_manager | Deriva scope din repo autorizat. Verifica fiecare sursa compusa, inclusiv cache, map, refs si export. | Doua repo-uri cu aceeasi cale relativa si principalii A/B nu se intersecteaza. Refuzul nu dezvaluie continut. |
| T07 | Finalizat | T06 | 3-5 | **Manifest pentru trafic extern** · orchestrator/web + llm + mswarm_telemetry | Inventariaza destinatii, campuri, scop si politici active. Introdu preview cu valori mascate si estimari. Blocheaza implicit iesirea pentru noile fluxuri. | Transport simulat compara campurile previzualizate cu cele trimise. Offline, refuz sau secret sintetic implica zero transmisii. |
| T47 | Finalizat | T01 | 2-3 | **Fereastra de recall** · memory/db + ops | Reproduce F2. Compara filtrare curenta cu largirea limitata inainte de penalizare. Pastreaza istoricul explicit. | k=1 si k=5 cu fereastra plina de versiuni vechi. Verifica checksum dupa compactare dry-run si marcajul de rezultat partial. |

## E1 · Context v0 · 25–44 zile

| ID | Stare | Dupa | Zile | Livrabil si zona | Implementare | Acceptare si regresie |
|---|---|---|---|---|---|---|
| T08 | Finalizat | T03 | 2-4 | **Clasifica rezultate generate** · index/ignore_rules + index/mod | Pastreaza regulile explicite, retrogradeaza artefacte, minified si duplicate prin reguli explicabile cu exceptii. | Interogarea affected tests favorizeaza codul pe fixture. Calea exacta a raportului ramane accesibila daca este indexata. |
| T09 | Finalizat | T03 | 2-3 | **Explica selectia** · index/mod + capabilities | Extinde HitProvenance si RetrievalExplanation cu rang, semnale si motivul includerii sau omiterii. | Snapshot MCP si HTTP pentru fiecare tip de hit. Clientul vechi poate ignora extensiile. |
| T10 | Finalizat | T03, T04 | 3-5 | **Generatii si stare index** · index/mod + watcher | Leaga manifestul de repo, worktree, revision, dirty, parser si versiuni ale straturilor. Publica ultimul set coerent. | Citire in timpul rebuild, crash si repo fara Git returneaza un snapshot valid sau partial explicit. |
| T11 | Partial | T10 | 3-5 | **Reconciliaza prin continut** · watcher + index/mod | Pastreaza calea rapida. Adauga digest si verificare periodica limitata, plus verificare la utilizarea unei dovezi. | Cu watcher oprit, aceeasi marime si data, detecteaza schimbarea si stergerea dupa reconciliere pe Windows, WSL si Linux. [Validatorul](../../scripts/evaluation/validate_t11.py) a trecut pe [Windows si Linux](16-consolidation-plan.md#t11-reconciliere-fara-watcher). Lipseste proba WSL. |
| T12 | Finalizat | T08, T09 | 2-4 | **Intentie si vocabular** · search + orchestrator | Separa cale, simbol, eroare si descriere libera. Extrage aliasuri locale din manifest si testeaza fuziunea rangurilor pe clase. | Raporteaza MRR pe clase, nicio pierdere pentru calea exacta. Aliasurile nu trec intre repo-uri. |
| T53 | Neinceput | T05, T10, T12 | 4-7 | **P0 · De la numele MCP la cod** · search + symbols | Pentru MCP Rust, leaga numele si aliasul de declaratie, ramura de rutare si definitie pe acelasi snapshot. Foloseste locatiile verificate la cautare, dupa exemplul [GitNexus](https://github.com/abhigyanpatwari/GitNexus/blob/main/gitnexus/src/mcp/tools.ts#L711). | Tinta propusa pentru [proba MCP](05-retrieval-engine.md#c4-si-numele-publice-mcp) este minimum 17/19 fisiere pe primul loc la cereri explicite de implementare. Verifica separat operatii noi. Zero asocieri certe pe controale ambigue. La dovezi insuficiente pastreaza cautarea curenta. |
| T13 | Finalizat | T09 | 3-5 | **Impachetare sub buget** · orchestrator/budget + api/v1/chat | Rezerva envelope, uneste intervalele suprapuse, ordoneaza stabil si masoara JSON final. Nu taia cod multibyte. | Teste 256/2k/8k, doi tokenizatori si buget imposibil. Zero depasiri pentru contor exact. |
| T14 | Finalizat | T06, T07, T10, T12, T13 | 3-5 | **Task context v0** · orchestrator/waterfall + mcp_server | Combina cautare, open, simboluri si impact limitat. Include doar fapte verificabile disponibile. Anunta capabilitatea optional. | Integrare fara LLM sau web. Referintele se rezolva in acelasi snapshot, lipsurile sunt declarate. |
| T15 | Finalizat | T14 | 1-2 | **Instructiuni locale** · context + tree | Incarca la cerere doar instructiunile aplicabile caii cu provenienta, limita si eticheta de continut neprivilegiat. | Fixture cu instructiuni imbricate si text adversarial nu schimba politica si nu declanseaza operatii. |
| T16 | Partial | T11, T15 | 2-4 | **Decide pilotul** · runner + traces | Ruleaza experimentul A cu si fara filtre, buget, simboluri si graf. Separa cererile de implementare de cele de documentatie. Raporteaza pe clase fisierul, simbolul, citirile si esecurile. | Decizie consemnata de extindere, simplificare sau oprire dupa pragurile din 03. |

## E2 · Index si identitate · 31–53 zile

| ID | Stare | Dupa | Zile | Livrabil si zona | Implementare | Acceptare si regresie |
|---|---|---|---|---|---|---|
| T17 | Partial | T06, T10 | 3-5 | **Migrari reversibile** · state_layout + sqlite | Defineste jurnal de migrare, versiuni, verificare spatiu si copie consistenta pentru fiecare store. Fa repetabila reluarea. | Oprire dupa fiecare pas si revenire pe fixture 0.2.103 pastreaza continutul si izolarea. [Procedura si limitele restaurarii](../ops/offline-state-migration.md) au fost verificate pe Windows si Linux. [CI la `bc7352e`](https://github.com/catalinux/docdex/actions/runs/52134978769) a confirmat pe ambele sisteme reluarea dupa fiecare etapa si restaurarea a doua worktree-uri. Ramane proba de upgrade si revenire cu pachetele instalate. |
| T18 | Partial | T11, T17 | 5-8 | **Overlay per worktree** · repo_manager + index | Partajeaza doar baza imutabila autorizata. Aplica modificari locale si tombstones intr-un namespace separat. | Doua checkout-uri cu acelasi HEAD si schimbari opuse, switch si cleanup nu amesteca rezultate. |
| T19 | Neinceput | T11, T17 | 4-7 | **Identitate logica** · symbols.rs + symbols/vue | Pastraza symbol_id fizic. Adauga lineage_id cu semnatura normalizata, context, potrivire unica si alias istoric. | Mutare, rename sigur si insertie de linii pastreaza legatura. Clone si overload ambiguu nu sunt unite. |
| T20 | Partial | T17, T19 | 3-5 | **Graf tipizat v3** · impact + index/impact | Adauga noduri, tip de relatie, locator, generator, generatie si incredere. Distinge definitia, referinta, implementarea si apelul. Proiecteaza raspunsul vechi. | Migrare JSON v1 si v2, roundtrip, cicluri, fisiere fara muchii si limite reproduc determinist rezultatul vechi. |
| T21 | Neinceput | T20 | 3-5 | **Dependinte Vue** · symbols/vue + impact/parser | Reutilizeaza delimitarea SFC si resolverele JS/TS/SCSS. Include script setup, src, alias, import dinamic si stiluri. | Fixture Vue spre TS, Vue si SCSS verifica sensuri, linii si diagnostic explicit la expresii nerezolvate. |
| T22 | Neinceput | T20 | 3-5 | **Graf de build** · impact + libs_source_resolver | Leaga package/workspace manifests, tsconfig paths si Cargo targets. Separa apartenenta de import. | Monorepo cu alias si doua pachete omonime nu traverseaza workspace-ul gresit. |
| T23 | Partial | T03, T20 | 2-4 | **Index de adiacenta** · impact/store + traversal | Profileaza costul, apoi reutilizeaza listele ordonate pe snapshot daca merita. Evictie la schimbare si hibernare. | Compara cu traversarea originala pe grafuri rare si dense. Contorul arata o constructie per snapshot, fara crestere RAM necontrolata. |
| T24 | Amanat | T18, T20 | 4-7 | **Import SCIP** · symbols + index | Importa offline documente si referinte TS, Python, C# cu versiune, radacina si digest validate. | Masoara precizie si recall pe fixtures etichetate. Respinge locatii externe sau revizii diferite. |
| T25 | Amanat | T24 | 4-7 | **Adaptor LSP optional** · daemon + symbols | Contract pentru [definitii, referinte si implementari](07-semantic-graph.md#navigare-intre-simboluri), proces explicit permis, anulare, deadline si inchidere. Piloteaza TS si Rust. | Dezambiguizeaza metode omonime. Server fals lent, raspuns vechi si stop repetat lasa fallback sintactic si niciun proces orfan. |

## E3 · Memorie verificabila · 15–26 zile

| ID | Stare | Dupa | Zile | Livrabil si zona | Implementare | Acceptare si regresie |
|---|---|---|---|---|---|---|
| T26 | Partial | T17 | 4-7 | **Evenimente temporale** · memory/db + knowledge/db | Modeleaza perioada de validitate si timpul de inregistrare. Backfill cu timp necunoscut explicit, fara a reinventa KG. | Interogari curente si istorice disting faptul corectat retroactiv de ce se stia la data veche. [POST /v1/memory/temporal](../http_api.md#repo-memory) foloseste `memories_at` si `query_facts_at`. Corectia retroactiva prin HTTP a trecut pe Linux si Windows. Verifica separat scrierile cu perioada de valabilitate si raspunsurile din graf. |
| T27 | Neinceput | T18, T19, T26, T47 | 3-5 | **Leaga dovezile** · memory/ops + symbols | Salveaza digest, locator, lineage si generatie. Index invers pentru a gasi faptele afectate, inclusiv la stergere. | Schimbarea unui simbol marcheaza doar dependentele relevante. Mutarea ambigua cere verificare. |
| T28 | Neinceput | T27 | 3-5 | **Invalidare la citire** · memory + conversations/recall | Verifica sursa la recall si wakeup. Marcheaza datele lipsa, vechi sau contradictorii si separa istoricul. | Editare in afara watcher-ului nu reinjecteaza faptul ca actual. Cu memoria oprita profilul ramane utilizabil. |
| T29 | Partial | T26, T28 | 3-5 | **Conflicte si supersesiune** · memory/db + knowledge | Inregistreaza tranzactional decizia, autorul si motivul. Defineste reguli explicite pentru retractare si compactare. | Replay, scriere repetata, conflict concurent si rollback dau aceeasi vedere curenta fara pierdere tacita. |
| T30 | Partial | T29 | 2-4 | **Decizii si control utilizator** · memory_layers + cli | Expune inspectie, corectie, export si stergere in scope. Leaga decizii ADR de surse si respecta expirarea. | Stergerea elimina si proiectiile, cache si exportul viitor. Deciziile retrase apar doar in istoric permis. |

## E4 · Impact si context v1 · 24–40 zile

| ID | Stare | Dupa | Zile | Livrabil si zona | Implementare | Acceptare si regresie |
|---|---|---|---|---|---|---|
| T31 | Partial | T04, T21, T22 | 4-6 | **Impact pe modificari** · diff + impact/traversal | Uneste radacini inainte/dupa, simboluri si muchii pe tip. Explica [traseul orientat intre simboluri](08-change-intelligence.md#trasee-si-teste), cu sursa fiecarui pas si limitele traversarii. | Recall cel putin 90% pe fixture anotat, inclusiv cicluri, apeluri dinamice, fisiere sterse si cutoff declarat. |
| T55 | Neinceput | T31 | 4-6 | **P1 · Documentatie afectata** · impact + index | Leaga sectiuni Markdown de cai si simboluri rezolvate unic, dupa exemplul [Codebase Memory MCP](https://github.com/DeusData/codebase-memory-mcp/blob/main/src/pipeline/doc_links.c). La mutare sau stergere foloseste diff-ul T31 pentru a indica sectiunea si linia de revizuit. | Distinge linkul rupt de mentiunea posibil invechita. Verifica mutari, stergeri, linkuri actualizate si omonime. Raporteaza avertismentele corecte, false si omise. |
| T32 | Neinceput | T19, T22 | 3-6 | **Istoric Git semantic** · diff + symbols | Construieste offline index de commituri pe simbol si co-modificari normalizate, excluzand schimbari masive. | Merge, rename si revert fara dublare. Interogarea la t nu vede commituri ulterioare. |
| T33 | Neinceput | T31 | 4-7 | **Graf pentru teste** · impact + cli | Mapeaza ownership, importuri, nume si dovezi de executie. Marcheaza tipul si vechimea fiecarei legaturi. | Arata lantul schimbare → dependenti → test sau marcheaza motivul indirect. Fara date, cu graf partial sau configuratie globala recomanda suita completa. |
| T34 | Neinceput | T32, T33 | 3-5 | **Valideaza selectia** · runner + CI | Ruleaza in paralel logic cu suita completa si compara cu regula de pachet pe istoric separat temporal. | Experimentul C masoara [proportia esecurilor istorice detectate](08-change-intelligence.md#gate-de-produs) (tinta ≥95%), economia si omisiunile pe tip de legatura. Sub prag sau fara esecuri cunoscute ramane recomandarea conservatoare. |
| T35 | Neinceput | T16, T28, T31, T33 | 4-6 | **Context compiler v1** · orchestrator + mcp_server | Adauga impact, teste si context temporal, selectie dupa acoperire si redundanta, raspuns partial la dovezi slabe. Ofera semnatura si intervalul, apoi corpul selectat la cerere. | A/B pe corpus separat, inclusiv costul citirilor ulterioare. Activeaza numai daca trece criteriul de valoare si siguranta din 03. |
| T36 | Partial | T29, T34 | 2-4 | **Memorie de debugging** · conversations + knowledge | Leaga eroarea normalizata de incercari, cauza, patch si test reusit. Separa cauza confirmata de ipoteza. | Doua erori similare cu cauze diferite nu sunt fuzionate. O solutie expirata apare ca istoric. |

## E5 · Continuitate si integrare · 17–30 zile

| ID | Stare | Dupa | Zile | Livrabil si zona | Implementare | Acceptare si regresie |
|---|---|---|---|---|---|---|
| T37 | Partial | T07, T18, T28 | 3-5 | **Capsula de sesiune** · conversations/recall + mcp | Exporta starea minima, dovezi, decizii, rezultate si necunoscute. Reautorizeaza importul si fiecare pas din [sumar → cronologie → detalii](09-session-continuity.md#protocol). | Doi clienti rezolva aceleasi referinte la aceeasi revizie. O revocare intre pasi blocheaza detaliile. Fara secrete, profil implicit sau aprobari transferate. |
| T38 | Neinceput | T35, T37 | 2-4 | **Delta de context** · project_map + conversations | Compara manifeste si trimite adaugiri, eliminari si inlocuiri. Solicita baza intreaga la mismatch. | Aplicarea delta reproduce manifestul complet. Verifica redenumirea si retragerea dovezii vechi. Revocarea accesului invalideaza cache. |
| T39 | Partial | T05, T30, T31, T37 | 3-5 | **Fatada MCP optionala** · mcp_server + capabilities + npm | Negociaza cele sase operatii din 02, cu validare per mod si politica separata pentru scriere. | Paritate HTTP/IPC/stdio, client vechi, client minim si capabilitate dezactivata. Snapshot pentru erori si anulare. |
| T40 | Amanat | T07, T33 | 3-5 | **Observatii runtime** · impact + tests | Importa numai la cerere rapoarte locale de coverage/test cu build_id. Separa muchiile observate de cele deduse. | Trace expirat nu restrange testele. Compara incremental recall si cost cu graful static. |
| T41 | Amanat | T21, T24 | 4-7 | **Contracte intre limbaje** · impact + symbols | Leaga client TS → metoda si ruta OpenAPI → handler, apoi schema SQL si config. Delimiteaza suportul PHP, C#, Angular si Vue. | Fixture pozitiva si negativa per adaptor, inclusiv rute omonime si metode distincte, cu necunoscute si cost publicate. Restul raman experimentale. |
| T42 | Amanat | T30, T31 | 2-4 | **Reguli de arhitectura** · impact + cli | Evalueaza reguli declarate pentru importuri interzise si exceptii cu expirare. Propunerile deduse cer confirmare. | Raport determinist cu traseu, exceptie si expirare. Regula dedusa nu blocheaza CI. |

## E6 · Stabilizare si lansare · 11–19 zile

| ID | Stare | Dupa | Zile | Livrabil si zona | Implementare | Acceptare si regresie |
|---|---|---|---|---|---|---|
| T43 | Partial | T18, T23, T35 | 3-5 | **Capacitate si recuperare** · daemon + resources + watcher | Masoara nivelurile din 11. Verifica idle, hibernare, limite de descriptori, rebuild intrerupt si curatarea cache. | Publica p50/p95/p99 si RAM, fara regresie fata de limitele aprobate pentru nivelurile declarate. |
| T44 | Partial | T07, T29, T37, T39 | 3-5 | **Revizie de confidentialitate** · auth + state + npm | Repeta scenariile de scope, offline, credentiale absente, export, retentie si revocare pe fiecare transport. | Zero date inter-repo sau transmisii nepermise pe matrice. Niciun secret sintetic in loguri. |
| T45 | Neinceput | T34, T36, T38, T39, T43, T44 | 3-6 | **Candidat 1.0** · CI + npm + server | Verifica instalare curata, upgrade si downgrade izolat. Congeleaza contractele, documenteaza suportul si limitele. | Build identificabil, checksum, matrice Windows/Linux/macOS si rollback repetat. Publicarea ramane decizie separata. |
| T46 | Neinceput | T45 | 2-3 | **Decizie 1.0** · docs + CI | Centralizeaza dovezi, exceptii, compatibilitate si defecte ramase. Revizuieste manualele generate prin sursa lor doar la release. | Checklist din 12 semnat sau decizie de amanare cu motiv, responsabil si criteriu de reluare. |

## E7 · Cercetare si explorare vizuala · 22–42 zile

| ID | Stare | Dupa | Zile | Livrabil si zona | Implementare | Acceptare si regresie |
|---|---|---|---|---|---|---|
| T48 | Amanat | T16 | 3-6 | **Ablatie locala** · scripts/c2llm_retrieval + runner | [Pilot dupa T16](14-context-intelligence.md#t48). Compara lexical, simboluri, graf, embedding, fuziune RRF, reranker si PPR pe clase. Izoleaza RRF pe descrieri si PPR dupa fisierele active. Verifica licenta si costul pe CPU inainte de adoptie. | Pastreaza doar variantele care trec B inclusiv bugetul de latenta si RAM. |
| T49 | Amanat | T34, T35 | 3-6 | **Selectie ghidata de teste** · runner + impact | Compara exemple derivate din teste si trasee cauzale cu dependintele directe. Nu folosi patch-ul de referinta la selectie. | Pe holdout scade costul pentru acelasi recall sau abandoneaza extensia. |
| T50 | Amanat | T35, T36 | 3-6 | **Calibrare si invatare** · metrics + ranking | Testeaza offline abstinere, semnale de rezultat si distilare locala pe date autorizate. Separa temporal antrenarea. | Compara calibrarea si success rate cu reguli fixe. Fara imbunatatire reproductibila sterge modelul experimental. |
| T51 | Amanat | T32, T34, T42 | 4-8 | **Risc predictiv** · Git + runner | Compara risc istoric calibrat cu regula simpla de ownership. Mentine sugestiile separate de reguli aprobate. | Raporteaza precizie pe praguri, calibrare si drift pe interval separat. Nu bloca CI. |
| T52 | Amanat | T44 | 3-6 | **Legaturi cross-repo** · auth + impact | Doar dupa opt-in bilateral proiecteaza referinte la contracte publicate, fara index comun implicit. | Revocarea oricarei parti elimina imediat referinta inclusiv din cache. Opreste daca nu exista caz autorizat. |
| T56 | Neinceput | T31 | 6-10 | **P2 · Explorarea vizuala a arhitecturii** · graf local | Afiseaza la cerere vecinii si traseele T31 cu sursa fiecarei legaturi, dupa exemplul [CBM Lens](https://github.com/DeusData/codebase-memory-mcp/blob/main/README.md#L197). Refoloseste graful si regulile de acces existente. | Pe acelasi snapshot, aceleasi radacini si limite, nodurile si legaturile corespund rezultatului T31. Afiseaza ciclurile si trunchierea. La revocare elimina datele din vizualizare. |

## Estimarea extensiilor

Cele **17–28 zile-inginer** pentru T53–T56 sunt deja incluse in E0, E1, E4 si E7. Estimarea acopera prima versiune locala, testele, review-ul si documentatia. Refolosim catalogul, indexul si graful existente la inceputul fiecarui task.

| Task | Implementare | Verificare si livrare | Limita primei versiuni |
|---|---:|---:|---|
| **T54** | 2–3 zile | 1–2 zile | Compara schemele MCP de intrare din catalogul T05. Raporteaza constructiile nesuportate. |
| **T53** | 3–5 zile | 1–2 zile | Rezolva static operatiile MCP din Rust. Verifica aliasurile si cazurile ambigue fara sa introduca un nou index persistent. |
| **T55** | 2–3 zile | 2–3 zile | Verifica linkuri Markdown si mentiuni unice pe ambele versiuni din T31. Revizuirea textului ramane manuala. |
| **T56** | 4–7 zile | 2–3 zile | Vizualizare locala doar pentru citire, cu navigare si surse. Reestimeaza daca graful T31 cere un serviciu nou pentru afisare. |

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

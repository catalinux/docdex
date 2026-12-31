# 18 · Plan saptamanal pentru Docdex 1.0

**Start luni, 28 decembrie 2026. Tinta pentru decizia T46 este 28 februarie 2027.** Rezervam saptamana 1–7 martie pentru remedieri si repetarea verificarilor. Publicarea cere o decizie separata.

Planul foloseste cel mult trei sesiuni Codex simultane, cu cate un responsabil pentru fiecare schimbare si un singur integrator. Calendarul initial acopera 27 de taskuri din nucleu, T54, T53, T55 si investigatia C4. Pastram T54 in saptamana livrarii. [Backlog-ul](13-implementation-backlog.md) stabileste dependintele si criteriile de acceptare. T24–T25, T40–T42, T48–T52 si T56 raman in afara calendarului.

## Starea primei saptamani

Cele trei sesiuni au pornit de la `3fecffd`. Rezultatele de mai jos includ verificarile pe `catalinux`. Estimarile din calendar folosesc ponderile initiale.

**Verificare comuna pe Windows la `eaac73f`.** Au trecut 1.000 de teste Rust de biblioteca, 9 teste de integrare din cinci suite si 162 de teste Python pe binarul compilat din aceeasi revizie. Cele trei teste Rust marcate `ignored` sunt probe de performanta. Au trecut si formatarea Rust, verificarea raportului T11 si comparatiile T54. [CI](../../.github/workflows/vue-windows.yml) include acum testele de migrare pe Windows si Linux. Rularea locala acopera Windows.

**[GitHub Actions la `a8abf4c`](https://github.com/catalinux/docdex/actions/runs/52129515545) a trecut toate cele trei joburi.** Pe Linux au trecut 1.055 de teste Rust, iar pe Windows 1.004. Fiecare platforma a ignorat trei probe de performanta. La evaluarea Python au trecut 160 de teste si au fost omise doua pe fiecare platforma. Pasul optional `Natural language retrieval quality` nu a fost activat la push. Build-ul Windows a produs [artefactul executabil](https://github.com/catalinux/docdex/actions/runs/52129515545/artifacts/17984692884). Aceste rezultate acopera revizia publicata. Modificarile ulterioare necesita o rulare noua.

**Verificare locala pe Windows la `b025a9a`.** Pe codul integrat au trecut 1.000 de teste Rust de biblioteca, 12 teste din sase suite de integrare si 166 de teste Python. Cele trei probe Rust de performanta au ramas ignorate. Am reverificat raportul Windows T11 si compatibilitatea profilurilor MCP default, legacy si elicitation.

**[GitHub Actions la `bc7352e`](https://github.com/catalinux/docdex/actions/runs/52134978769) a trecut toate cele trei joburi.** Pe Linux au trecut 1.058 de teste Rust, iar pe Windows 1.007. Fiecare sistem a omis trei probe Rust de performanta. La evaluarea Python au trecut 164 din 166 de teste pe fiecare sistem, cu doua omise. Restaurarea a doua worktree-uri si corectia retroactiva prin HTTP au trecut pe ambele sisteme. Evaluarile offline si de context au trecut. Rularea la push omite proba optionala `Natural language retrieval quality`. [Executabilul Windows](https://github.com/catalinux/docdex/actions/runs/52134978769/artifacts/17986544766) corespunde reviziei publicate.

**Verificari locale dupa push, la `1e5f173`.** Pe Windows au trecut sase teste Rust de integrare pentru restaurare, [izolarea proiectelor](../../tests/memory_multi_repo_isolation.rs) si [istoricul temporal](../../tests/memory_temporal_http.rs). `POST /v1/memory/store` accepta optional intervalul de valabilitate. Serverul stabileste timpul de inregistrare. Am verificat si filtrarea faptelor din graf dupa relatie si momentul inregistrarii. Cele sapte teste T11 includ [manifestul rapoartelor native](evidence/t11-bc7352e/manifest.json).

**[GitHub Actions la `9384b10`](https://github.com/catalinux/docdex/actions/runs/52138666007) a trecut toate cele trei joburi.** Pe Linux au trecut 1.059 de teste Rust, iar pe Windows 1.008. Pe fiecare sistem au trecut 166 de teste Python si au fost omise doua. Cele trei probe Rust de performanta si evaluarea optionala `Natural language retrieval quality` nu au rulat. Am reverificat pe [executabilul Windows](https://github.com/catalinux/docdex/actions/runs/52138666007/artifacts/17988282446) cele sase probe T15 si [restaurarea T17 cu date scrise de versiunea originala](12-migration-strategy.md#t17--restaurare-verificata-pe-windows).

| Sesiune | Dovezi disponibile | Ce ramane pentru inchidere |
|---|---|---|
| A · C4 si T11 | [C4](05-retrieval-engine.md#c4-si-recuperarea-paginilor-goale) recupereaza 6/6 tinte analizate pe primul loc si pastreaza celelalte 542 de pagini, inclusiv 114/114 tinte istorice in Top 10. [T11 finalizat](16-consolidation-plan.md#t11-reconciliere-fara-watcher) la `f2fb0cf` pe Windows, Linux si WSL 2. | Pastreaza `off` implicit. Repeta masurarea pe o masina dedicata cu [negative confirmate](../../scripts/evaluation/c4_negatives.md). [Auditul celor 196 de cereri fara verdict](evidence/c4-negative-audit.json) pastreaza toate etichetele. |
| B · T17 si T26 | Finalizate. [T17](12-migration-strategy.md#t17--restaurare-verificata-pe-windows) a pastrat datele si separarea proiectelor dupa reinstalarea 0.2.103. [T26](../http_api.md#repo-memory) a trecut pe Linux si Windows pentru corectii retroactive, limitele de valabilitate, izolarea si istoricul grafului. | La T45 repeta proba pe pachetele candidatului. T27 mai depinde de T18 si T19. |
| C · T54 | Finalizat prin `3250429` si `30cf172`. [Cele trei profiluri](../../scripts/evaluation/mcp_schema.md) exportate pe `catalinux` sunt compatibile cu referinta `3fecffd` (113 instrumente fiecare). Comparatia legacy fata de `173f64e` trece de la 107 la 113 fara incompatibilitati detectate. | Repeta verificarea la schimbarea catalogului. Cele sapte cazuri A3/A4 sunt pregatite pentru T16. Cele sase probe T15 au trecut pe Windows. Vezi rezultatele din S2. |

## Progres in saptamana 2

T16, T18 si T19 au pornit in paralel de la `b6b564e`, pe worktree-uri separate. Toate trei raman partiale.

**Verificare locala Windows la `c20ee98`.** Au trecut 1.011 teste Rust de biblioteca si 192 de teste Python. Cele trei probe Rust de performanta au ramas ignorate. Rust a folosit sursele integrate. Testele Python care cer un executabil au folosit binarul Windows de la `b6b564e`. Testul pentru numele de director cu backslash literal ruleaza doar pe Unix.

**T16 · pastram contextul la cerere.** [Pilotul local](../../scripts/evaluation/t16_pilot.md) a folosit sapte cazuri sintetice, trei repetari cu ordine randomizata si acelasi model local `qwen3.5:4b` la cald. [Raportul agregat](evidence/t16-pilot.json) include toate cele 42 de rulari, inclusiv esecurile. Cele trei castiguri A4 provin din acelasi caz. Nu s-au observat regresii pereche.

| Masura | A3 | A4 |
|---|---:|---:|
| Probe reusite | 18/21 | 21/21 |
| Primul fisier corect | 15/18 | 18/18 |
| Primul simbol corect | 12/18 | 18/18 |
| Tokeni de prompt evaluati | 105.388 | 50.504 |
| Apeluri de instrumente, inclusiv MCP | 47 | 43 |
| Apeluri MCP | 21 | 25 |
| Timp cumulat | 126,0 s | 64,3 s |

Diferenta de 52,1% priveste doar tokenii de prompt evaluati. Ollama nu a raportat intrarea reutilizata din cache. Cele trei repetari nu cresc numarul de cazuri independente. Pentru decizie mai trebuie masurata intrarea totala, repetate probele la rece si pe proiecte diferite, verificate regresiile si izolate contributiile filtrelor, bugetului, simbolurilor si grafului.

**T18 · izolarea modificarilor.** [Overlay-ul in memorie](../../src/repo_manager/overlay.rs) pastreaza separat amprentele fisierelor modificate si stergerile. Baza imutabila verifica revizia si lista explicita de radacini autorizate de apelant. Doua worktree-uri Git la acelasi HEAD pot partaja baza. O revizie gresita sau un worktree neautorizat sunt refuzate. Mai trebuie conectat la index si verificat prin cautari dupa schimbarea reviziei si inchiderea unui worktree.

**T19 · identitatea simbolurilor.** [Comparatia explicita](../../src/symbols.rs) cere o semnatura normalizata unica pe fiecare parte si acelasi context nenul furnizat de apelant. Testul cu parserul Rust pastreaza identitatea logica dupa mutare, redenumire si inserare de linii, cu identificatori fizici distincti. Raman extragerea contextului, integrarea in index, validarea pe Vue si istoricul aliasurilor.

**C4 · controale negative.** [Auditul corpusului fix](evidence/c4-negative-audit.json) a identificat 20 de cereri cu un singur identificator printre cele 196 fara verdict. Trei nu au potrivire literala si doua nu au potrivire nici dupa normalizare. Ambele au implementari relevante. In [comparatia pe acelasi index](05-retrieval-engine.md#c4-la-1-4-si-8-clienti), 189 de cereri primesc rezultate in ambele moduri, sase raman goale si una primeste rezultate numai in `focused`. Etichetele raman intacte.

**C4 · latenta.** [Masurarea pe Tokio](evidence/c4-final.json) la 1, 4 si 8 clienti include 31.020 de apeluri sub sarcina sustinuta. P99 agregat a scazut la toate cele trei niveluri, dar masina a ajuns la 100% CPU si rezultatele variaza intre runde. Dupa repaus la opt clienti, p99 a crescut cu 132,8% in prima serie si a scazut cu 10,0% in confirmarea cu 32 de perechi. Pastram `off` implicit pana la repetarea pe o masina dedicata si verificarea unui set separat de negative reale confirmate.

**C4 · latenta.** [Reutilizarea scorurilor pe aceeasi generatie](05-retrieval-engine.md#c4-si-evaluarea-candidatilor-lexicali) a pastrat 548/548 pagini. Dupa incalzire, la opt clienti, p95 a coborat de la 906,1 la 690,3 ms pe Tokio si de la 626,8 la 515,4 ms pe istoricul Docdex. Masina a rulat concomitent compilari Rust. Pastram `off` implicit.

## Actualizare locala · 30 decembrie 2026

**T16 · pilot la rece.** Pe Windows am folosit un proces Ollama nou pentru fiecare brat, cu `qwen3.5:4b`, o repetare si sapte cazuri sintetice. [Raportul agregat](evidence/t16-cold-pilot.json) identifica executabilul de dezvoltare folosit in timpul integrarii, anterior modificarilor T53. A3 a rezolvat 6/7 cazuri, A4 a rezolvat 7/7. Prompturile evaluate au insumat 35.944 si respectiv 14.271 de tokeni. Diferenta de 60,3% exclude intrarea reutilizata, pe care Ollama nu a raportat-o. Prima incarcare a modelului intra in timp. Cache-ul sistemului de operare si incarcarea masinii nu au fost controlate. Pastram contextul la cerere pana la evaluarea pe proiecte independente cu intrarea totala cunoscuta.

**T19 · identitate in index.** La publicarea unei generatii, [stocarea aliasurilor](../../src/symbols/lineage.rs) verifica unicitatea semnaturii normalizate pe intregul index pentru functii Rust si Vue. Un corp neschimbat si nevid permite urmarirea dupa mutare, redenumire si deplasarea liniilor. Apelantul salveaza rezultatul `current_symbol_lineage` impreuna cu identificatorul fizic. [Rezolvarea](../../src/index/symbols.rs) verifica ambele valori si fisierul curent, inclusiv dupa o editare care pastreaza numele si pozitia functiei. Un index vechi are nevoie de o reindexare completa pentru a stabili prima referinta. Declaratiile incomplete, semnaturile ambigue si schimbarile de corp nu justifica o asociere. Identificatorul fizic din raspunsurile existente ramane neschimbat.

**T18 · worktree-uri.** [Generatia](../../src/index/generation.rs) foloseste o baza privata de amprente pentru checkout-urile Git legate. Apelantul poate lega explicit o baza comuna autorizata prin `bind_worktree_base`. Documentele, simbolurile si modificarile raman locale. La reconcilierea cu alta revizie, indexul renunta la baza comuna inclusiv cand continutul fisierelor este identic. Partajarea implicita intre proiecte ramane dezactivata.

**T53 · de la numele public la implementare.** In modul experimental `focused`, [rezolvarea Rust](../../src/index/mcp_routes.rs) recunoaste cereri explicite de forma `where is docdex_search implemented`. Verifica o intrare literala din `tool_defs`, ramura de rutare si declaratia metodei pe tipul serverului. Fisierele de peste 1 MiB, rutele dinamice fara apel direct, metodele omonime si dovezile expirate pastreaza cautarea obisnuita. Verificarea numelor brute si a altor forme de rutare ramane separata. [Testul MCP](../../scripts/evaluation/test_surfaces.py) foloseste routerul real si cele patru fisiere cu metodele tinta. Toate cele 19 interogari au dat fisierul corect pe primul loc si linia definitiei.

**C4 · regresie de relevanta.** Pe executabilul Windows de dezvoltare `a7a6ace663a4c6041db69a16aa498575dad4d3349a729a44d4d90bee2025df77`, anterior optimizarii cache-ului T53, am rulat [check_direct](../../scripts/evaluation/validate_c4.py) cu `focused`, limita 10, o trecere. Am folosit revizia Docdex `4d00743` si arhiva verificata Tokio 1.50.0. Pe Docdex au fost 178 de tinte pe primul loc si 186/186 in Top 10. Pe Tokio au fost 29 pe primul loc si 36/36 in Top 10. Cele opt controale negative din fiecare set au primit pagini goale. Proba nu include istoricul privat, negativele reale noi sau o masuratoare de latenta pe masina dedicata. Modul implicit ramane `off`.

**Verificare integrata Windows.** Pe sursele locale de la `df5ffab` cu modificarile S2 au trecut 1.029 teste Rust de biblioteca (trei probe de performanta ignorate) si 205 teste Python. Pe executabilul de dezvoltare `76dad2a6df947b5e93bf84f8ee8bc1d15a0425c9738889b7429c010ab645347e`, am repetat cele 19 intrebari de implementare pe proiectul Docdex complet. Am folosit aceeasi copie a indexului, `docdex_search`, limita 5, rezultate compacte, fara web. Primul rezultat a indicat fisierul corect in 0/19 cazuri cu `off` si 19/19 cu `focused`. Toate cele 19 rezultate din `focused` au indicat si linia definitiei. Duratele observate au fost 33,5–113,6 ms si respectiv 107,7–995,1 ms. Am facut o singura trecere in fiecare mod, cu `off` primul. Comparatia include toate diferentele dintre moduri si nu izoleaza costul T53.

**Dupa review.** Pe Windows au trecut 1.031 teste Rust de biblioteca si 205 teste Python. Trei probe de performanta au ramas ignorate. Regresiile noi acopera reutilizarea identificatorului fizic, apelurile auxiliare din rute dinamice si ramurile conditionale care pot intercepta acelasi nume MCP. Am repetat cele 19 interogari pe selectia de surse reale. Masuratorile pe proiectul complet de mai sus raman cele dinainte de review.

### T53 operatii independente

La 30 decembrie am fixat pentru seria locala [backlog-ul de la d8b80cc](https://github.com/catalinux/docdex/blob/d8b80cca0535108cdbb7bd44ecae125e78dd3979/docs/roadmap/13-implementation-backlog.md). Ordinea este T53 dupa T05/T10/T12, T16 dupa T11/T15, apoi T18 si T19 dupa T11/T17. Toate dependintele directe erau finalizate.

[Raportul T53](evidence/t53-routes.json) foloseste o copie Git a proiectului complet la acea revizie si executabilul Windows de dezvoltare cu modificarile T53. [Runnerul](../../scripts/evaluation/t53_routes.py) porneste doua instante `focused` pe copii ale aceluiasi index. Numai referinta seteaza `DOCDEX_DISABLE_MCP_ROUTES=1`. O trecere de incalzire si patru treceri masurate alterneaza ordinea pentru fiecare cerere MCP, cu limita 5. Fiecare cerere foloseste un apel fara citiri MCP suplimentare.

| Cereri explicite | Fisier si linie pe primul loc fara / cu legatura | p95 fara / cu (ms) |
|---|---:|---:|
| Initiale | 0/19 → 19/19 | 109,20 → 366,15 |
| Suplimentare | 0/6 → 6/6 | 88,36 → 346,44 |

Cele sase operatii din alte trei module includ un alias si doua metode cu nume diferit. Pragul de 17/19 a fost depasit. [Controalele Rust](../../src/index/mcp_routes.rs) verifica abtinerea la rute dinamice, ramuri ambigue, omonime, dovezi vechi si cereri de utilizare. Rezultatul priveste forma explicita de implementare. Pastram `off` implicit. Costul include verificarea surselor in buildul de dezvoltare si necesita masurare release inaintea unei decizii de activare.

### T16 decizia pilotului

**Pastram `task_context` la cerere.** [Pilotul de navigare](evidence/t16-navigation.json) a gasit trei castiguri si trei regresii pereche in fiecare regim. Fiecare grup de trei provine din repetarea aceleiasi cereri. Pragul din [03](03-evaluation-framework.md) exclude regresiile suplimentare. Nu activam contextul automat. T35 ramane suspendat, iar T38 si T45 isi pastreaza dependintele.

[Protocolul reproductibil](../../scripts/evaluation/t16_pilot.md#independent-read-only-navigation) foloseste arhivele publice globset 0.4.18 si walkdir 2.5.0, verificate prin SHA-256, si modelul local `qwen3.5:4b`. Fiecare proiect are o cerere de implementare si una de exemplu Markdown pentru acelasi nume de API. Patru cereri, sase variante in ordine aleatoare, trei repetari si doua regimuri dau 144 de rulari. Executabilul este cel masurat la T53. Rezultatele pe clase au fost identice la cald si la rece.

| Varianta | Implementare cu fisier si simbol | Fisier Markdown | Markdown fara simbol, raspuns complet | Pachete diferite de A4 |
|---|---:|---:|---:|---:|
| A3 · cautare compacta | 3/6 | 3/6 | 3/6 | 12/12 |
| A4 · context | 6/6 | 6/6 | 0/6 | 0/12 |
| A4 fara filtru de extensie | 3/6 | 3/6 | 0/6 | 9/12 |
| A4 fara limita de 2.000 de octeti | 6/6 | 6/6 | 0/6 | 3/12 |
| A4 fara simboluri | 6/6 | 6/6 | 0/6 | 12/12 |
| A4 fara graf | 3/6 | 6/6 | 0/6 | 6/12 |

Am eliminat componentele pe client, pastrand verificarile si limitele serverului. Nicio citire suplimentara si niciun timeout. Toate esecurile au fost raspunsuri gresite. A4 a gasit toate fisierele Markdown, dar a furnizat un simbol. Intervalul bootstrap descriptiv de 95% pentru diferenta de succes este de la −50 la +50 puncte procentuale, cu reesantionare pe proiect si apoi pe cerere. Pilotul nu masoara succesul editarilor.

A3 si A4 au evaluat 7.782 si respectiv 5.382 de tokeni de intrare in fiecare regim. Ollama nu a separat intrarea reutilizata, deci nu putem verifica economia totala de 10%. Cele 12 rulari pe varianta au durat cumulat 6,063 si 6,560 s la cald, respectiv 62,015 si 60,435 s la rece. Timpii sunt orientativi pe aceasta statie Windows partajata. In timpul unei parti a probelor la rece a rulat si compilarea Rust.

### T18 izolarea worktree-urilor

[Testul integrat](../../src/index/generation.rs) a reprodus acceptarea unei baze vechi dupa schimbarea HEAD, inaintea reconcilierii. Indexul refuza acum legarea daca nu poate confirma local revizia publicata. Verificarea suplimentara are loc la conectarea explicita a bazei. Cele doua checkout-uri pastreaza indexuri si simboluri proprii.

Pe Windows au trecut sase teste de worktree, overlay, hibernare si redeschidere dupa evacuare. Proba Git verifica modificari opuse, stergere, `git switch` intre revizii cu continut diferit si recrearea checkout-ului la aceeasi cale. Continutul vechi ramane invizibil inainte si dupa reconciliere. Hibernarea managerului este testata separat.

Proba initiala de izolare a trecut si la `e215fdb` in CI pe [Linux](https://github.com/catalinux/docdex/actions/runs/52735602278/job/163215809791) si [Windows](https://github.com/catalinux/docdex/actions/runs/52735602278/job/163215809862). Extinderea locala nu a rulat pe Linux. WSL nu a pornit pe aceasta statie (`HCS_E_SERVICE_NOT_AVAILABLE`).

### T19 identitatea functiilor

[Testul de regresie](../../src/index/symbols.rs) a reprodus transferul eronat al istoricului intre doua tipuri Rust cu metode identice. [Versiunea v2](../../src/symbols/lineage.rs) verifica semnatura completa, corpul nevid si contextul din acelasi arbore sintactic. In Rust conteaza antetele blocurilor `mod`, `trait` si `impl`. In [Vue](../../src/symbols/vue.rs) conteaza eticheta de deschidere a blocului script, inclusiv `setup` si limba. O schimbare pur textuala a unui antet poate intrerupe urmarirea. La ambiguitate preferam sa nu legam istoricul.

Mutarea, redenumirea si adaugarea de linii pastreaza identitatea in acelasi context verificabil. Clonele cu aceeasi semnatura normalizata, functiile imbricate si implementarile cu suprasarcini TypeScript nu primesc alias automat. Verificarea este sintactica si nu deduce identitatea unei mutari din istoricul Git.

`symbol_id` si raspunsul public raman neschimbate. Versiunea face parte din marcajul generatiei de aliasuri si al reconstruirii. La deschiderea unui index vechi simbolurile fizice raman lizibile. O actualizare incrementala nu poate valida aliasurile vechi. O reindexare completa reia urmarirea de la dovezile curente.

Pe Windows au trecut 1.037 de teste Rust din suita standard si 17 teste de integrare pentru simboluri, Vue, AST, graf si migrare. Evaluarea Python pe executabilul recompilat a trecut 213/213 teste, inclusiv PDF si OCR. Probele noi nu au fost rulate pe Linux. Rezultatele CI de la `e215fdb` din sectiunea T18 includ doar probele anterioare de identitate.

### T27 dovezi de cod

Lista fixata la `51a4545`, arbore `docs/roadmap` `346d0097c9df343f87cc44613ba60b574c1855d5`, este T27 (T18, T19, T26, T47), T28 (T27), T20 (T17, T19), T23 (T03, T20). Calendarul initial ramane mai jos.

Pe Windows, 20 de teste Rust selectate pentru memorie, simboluri, worktree si hibernare au trecut. [Testele T27](../../src/memory/evidence.rs) modifica o singura functie din doua, muta si redenumesc, creeaza o copie ambigua si sterg sursa. O dovada invalida nu inlocuieste faptul existent.

### T28 verificare la citire

Pe Windows au trecut 100 de teste Rust selectate si 9 integrari din sase suite. [Probele T28](../../src/memory/evidence.rs) acopera editarea fara watcher, stergerea, intervalele expirate si viitoare, conflictul declarat, completarea la k=1 si jurnalul legat cu si fara query. Decizia independenta ramane vizibila. `cli_profile_save_http`, `profile_http_list_search` si `memory_profile_http_contracts` folosesc `DOCDEX_ENABLE_MEMORY=0`.

### T20 graf tipizat

Pe Windows au trecut 49 de teste Rust selectate si 15 integrari pentru indexarea grafului, migrare si simboluri. [Testele v3](../../src/impact/typed.rs) compara JSON-ul proiectat cu raspunsul vechi pentru 2 versiuni × 3 radacini × 3 configuratii, inclusiv ciclu, nod izolat, diagnostice, limita si filtru. Roundtrip-ul este stabil. Proba Rust distinge definitia, referinta, apelul, doua implementari si doua metode omonime. O editare fara reindexare retrage relatiile sintactice ale fisierului.

### T23 adiacenta pe snapshot

Windows, profil Rust de test, 32 de radacini, adancime 2, maximum 64 de muchii. Inaintea schimbarii, aceleasi traversari au durat 300,763 ms si 139,841 ms. Tabelul compara ambele variante in aceeasi rulare a testului `adjacency_profile_matches_original_sparse_and_dense`. Timpii sunt totaluri in milisecunde fara I/O, parsare sau transport.

| Graf sintetic | Noduri | Muchii | Original | Constructie unica | 32 cu index cald | Adiacenta estimata |
|---|---:|---:|---:|---:|---:|---:|
| Rar | 4.096 | 8.192 | 327,777 | 8,334 | 0,975 | 392.106 B |
| Dens | 96 | 9.120 | 140,107 | 12,768 | 4,556 | 150.070 B |

Cele patru probe selectate au trecut. Rezultatele si trunchierea coincid inclusiv pentru filtre, cicluri, duplicate, bucle si radacini multiple. Opt cititori concurenti au construit o singura adiacenta. Referintele slabe confirma eliberarea dupa schimbarea generatiei si 17 inlocuiri. Testul de hibernare verifica evacuarea. Estimarea include caile, pozitiile si capacitatea tabelului, fara metadatele alocatorului sau RSS. Duratele sunt observatii locale, fara prag de timp in CI.

Verificarea comuna T27, T28, T20 si T23 pe Windows a trecut cu 1.046 de teste Rust de biblioteca in regimul implicit, 63 de teste de integrare din 22 de suite si 213 evaluari Python fara omisiuni. Au trecut si `test_vue_search.py`, `test_vue_scripts.py`, `test_system_contracts.py`, formatarea si verificarea diff-ului. Proba de rollback a detectat initial o scriere la citire, corectata in T27 si reverificata pe ambele generatii. Linux si CI raman neverificate pentru aceasta serie locala.

## T22 · Graf de build

`separates_workspaces_targets_and_aliases` indexeaza doua workspace-uri cu `@lib/ui`, verifica aliasul TS si tinta binara Cargo, apoi verifica refuzul unui nume duplicat si al unui alias care iese din workspace. [Limite si proiectie](07-semantic-graph.md#t22).

## T21 · Dependinte Vue

`vue_graph_preserves_locations_and_workspace_boundaries` verifica importuri din script setup, componenta dinamica, src extern si partial SCSS prin alias. Fixture-ul include CRLF, UTF-8, doua pachete omonime, traversarea inversa si o expresie necunoscuta pe linia 5. [Contractul Vue](07-semantic-graph.md#t21).

## T29 · Decizii asupra faptelor

`dispute_resolution_and_retraction_replay_across_compaction` verifica istoricul la momente diferite, inchiderea intregului conflict si reluarea dupa redeschidere si compactare. `competing_writers_and_interrupted_decision` foloseste doua instante si un trigger de rollback dupa modificarea tintei. [Contract](06-evidence-memory.md#t29).

## T37 · Capsula de sesiune

`two_clients_reauthorize_capsules_between_steps` foloseste doua instante client MCP, verifica identitatea referintelor, selectia unui eveniment si refuzul dupa redactare. `scoped_capsule_rechecks_evidence_time_and_source` acopera expirarea, o alta identitate de proiect, dezactivarea accesului, schimbarea pe disc si redenumirea. [Protocol](09-session-continuity.md#t37).

Verificare comuna pe Windows pentru T22, T21, T29 si T37, pornind de la `7fb02d7`. Au trecut 1.053 de teste Rust de biblioteca, 57 de teste din 12 suite de integrare si 213 teste Python pe executabilul compilat local. Cele trei probe de performanta marcate `ignored` nu au rulat. Au trecut formatarea Rust si verificarea diff-ului. Validarea pe Linux ramane pentru CI dupa push.

**Review dupa `874c4f7`.** Am reprodus si corectat patru cazuri. Un alias TS fara destinatie ascundea un pachet local, o reasignare dinamica pastra importul Vue anterior, stergerea unui membru bloca rezolvarea disputei, iar `capsule: null` activa raspunsul obisnuit de wakeup. Pe Windows au trecut 1.055 de teste Rust de biblioteca, 57 de integrare din 12 suite si 213 teste Python. Cele trei probe de performanta marcate `ignored` nu au rulat.

**Review dupa `9fe9fc2`.** Am reprodus trei probleme. Importurile dinamice Vue preluau variabile din alte functii, o rezolvare putea preceda disputa dupa stergerea afirmatiei care a deschis-o, iar reluarea aceleiasi decizii intre HTTP si MCP esua. Testele acopera ambele sensuri de reluare si compatibilitatea cu deciziile MCP fara `repoId`. Pe Windows au trecut 1.058 de teste Rust de biblioteca, 58 de integrare din 12 suite si 213 teste Python. Cele trei probe de performanta marcate `ignored` nu au rulat.

## Calendar

Fiecare coloana reprezinta o sesiune. Sesiunile de pe acelasi rand pot lucra in paralel. In aceeasi celula, sageata indica ordinea. Un task dependent incepe pe revizia integrata si verificata a predecesorului. Datele sunt tinte de finalizare.

| Saptamana | Codex A | Codex B | Codex C | Ce verificam la integrare |
|---|---|---|---|---|
| S1 · 28 dec – 3 ian | C4 · cautare → T11 · trei medii (finalizat) | T17 · restaurare → T26 · istoric temporal (finalizate) | T54 · compatibilitatea schemelor MCP (finalizat) | Rapoarte T11 pe toate mediile, restaurare 0.2.103 cu date si permisiuni intacte, set C4 fixat. Verificam accesul la proiectele pilot si la mediile de lansare. |
| S2 · 4–10 ian | T19 · identitate dupa redenumire | T18 · izolare intre worktree-uri | T16 · pilot A3/A4 | Doua checkout-uri cu schimbari opuse raman separate. Numele ambigue nu unesc istorii. Pilotul cere T11 si T15. Documentam decizia asupra contextului automat. |
| S3 · 11–17 ian | T20 · graf v3 → T23 · adiacenta | T27 · legarea faptelor de surse | T53 · nume MCP → implementare | Migrari v1/v2 cu rezultate compatibile. T53 se masoara pe aceleasi cereri cu si fara legaturi, separat de C4. |
| S4 · 18–24 ian | T22 · pachete si dependinte de build | T28 · reverificarea memoriei la citire | T21 · dependinte Vue | Un exemplu Vue cu alias de pachet ajunge la fisierul corect. Dupa modificare, memoria retrage dovada veche chiar daca watcher-ul lipseste. |
| S5 · 25–31 ian | T31 · impactul modificarilor | T29 · conflicte → T30 · retragerea deciziilor | T32 · istoric Git pe simboluri | T31 recupereaza minimum 90% dintre dependentii etichetati. T32 livreaza istoricul separat pentru evaluare. Retragerea se propaga in cache si export. |
| S6 · 1–7 feb | T33 · teste afectate | T37 · reluarea sesiunii → T39 · compatibilitatea clientilor MCP | T55 · sectiuni Markdown afectate | Fiecare test are un motiv. Graful incomplet recomanda suita completa. Doi clienti reiau aceeasi stare fara aprobari transferate. |
| S7 · 8–14 feb | T35 · context v1 | T44 · verificarea confidentialitatii | T34 · validarea selectiei → T36 · istoric de debugging | T35 trece criteriile de valoare. T34 compara cu suita completa si regula de pachet. Validam T44 din nou pe rezultatul integrat. |
| S8 · 15–21 feb | T43 · performanta si recuperare | T38 · diferente intre sesiuni | Reverifica T44 dupa integrare. Pregateste mediile pentru candidat. | Dupa T34, T36, T38, T39, T43 si T44, inghetam revizia si incepem T45. Pastram aceeasi sursa pentru toate platformele. |
| S9 · 22–28 feb | T45 · Windows si centralizarea probelor | T45 · Linux | T45 · macOS | Un singur candidat. Dupa verificarea tuturor celulelor din [matrice](17-release-readiness.md#matrice-minima-pentru-candidatul-t45), responsabilul completeaza T46 si decide lansarea sau amanarea. |
| S10 · 1–7 mar | Remediaza eventualele blocaje ale candidatului | Repeta testele afectate si restaurarea | Verifica dovezile noii revizii | Rezerva. Daca sursa se schimba, refacem candidatul si reverificam matricea inainte de o noua decizie. |

## Cum pornim cele trei sesiuni

1. **A · cautare si index.** Pastreaza fix setul C4 din `d1f6216`. Foloseste `--require-confirmed-negatives` pentru noul set etichetat. Repeta masurarea latentei pe o masina dedicata. La schimbarea reconcilierii repeta [T11](16-consolidation-plan.md#t11-reconciliere-fara-watcher) pe aceeasi revizie in toate cele trei medii.
2. **B · restaurare.** Pastreaza [proba T17](../../scripts/evaluation/t17_migration_blackbox.py) in verificarea executabilului Windows. La fiecare candidat verifica si citirea datelor restaurate cu versiunea originala. T18 si T19 au pornit in paralel.
3. **C · contracte si evaluare.** La modificarile MCP, repeta [comparatia cu referinta T54](../../scripts/evaluation/mcp_schema.md). Pastreaza cazurile A3/A4 separat de corpusul C4.

## Unde trebuie coordonata integrarea

| Moment | Lucrari paralele | Regula de integrare |
|---|---|---|
| S2 | T19 si T18 | A detine identitatea simbolurilor, B izolarea in `repo_manager` si index. Stabiliti formatul generatiei inainte de lucru. B integreaza modificarile comune in `src/index/mod.rs`. |
| S3–S4 | T20, T23, T53, apoi T22 si T21 | A detine schema grafului si inregistrarea adaptoarelor. C foloseste locatii verificate pentru T53. Pentru Vue si build, separati parserul de rezolvarea pachetelor si integrati un singur test comun. |
| S5–S6 | T31 cu T32, apoi T33 cu T55 | A detine `src/diff.rs` si traversarea. C consuma rezultatul pentru istoric si documentatie. Mentiunile din Markdown nu devin dependinte executabile. |
| S7–S8 | T35 si T34, apoi T43 si T38 | Folositi acelasi cod integrat pentru masuratorile comparabile. Pe o singura masina rulati pe rand masuratorile de performanta. Nu compilati alte worktree-uri in timpul lor. |
| S9 | Windows, Linux si macOS | Fiecare sesiune publica intern raportul platformei proprii. Un singur responsabil modifica versiunea, genereaza manifestul si centralizeaza decizia. |

Folositi cate un worktree si o ramura per schimbare, pornite din aceeasi baza integrata. Separati directoarele de build, starea de test si rapoartele. Fiecare sesiune preda revizia, fisierele schimbate, testele efectiv rulate, ce ramane neverificat si cum se revine. Integratorul rezolva fisierele comune, ruleaza verificarile pe rezultatul combinat si actualizeaza backlog-ul o singura data.

## Cum verificam daca economisim timp

[Prognoza Git](16-consolidation-plan.md#prognoza-dupa-ritmul-din-git) indica 10–14 saptamani la ritmul recent. Tinta de noua saptamani presupune aproximativ **12,6 zile-inginer estimate livrate pe saptamana** la efortul central de 113,5 zile. In primele sapte saptamani sunt concentrate 100,5 zile, adica **14,4 pe saptamana**, fata de 8–11 observate. Sunt ponderi din estimari. Cele trei sesiuni impart acelasi efort, inclusiv un singur T45.

- **10 ianuarie.** Verificam daca primele doua saptamani au livrat cele 30,5 zile estimate si daca T11, T17 si T19 permit continuarea. Numaram numai rezultate integrate si acceptate. Daca ritmul ramane la 8–11, revenim la prognoza de 10–14 saptamani si recalculam dupa efortul ramas.
- **Decizia T16.** Extinderea cere minimum 10% economie de tokeni fara scadere a succesului sau regresii suplimentare. Datele insuficiente raman pilot. Daca beneficiul nu este demonstrat, pastram contextul la cerere si replanificam T35, T38 si T45.
- **7 februarie.** T31 deblocheaza T33, care deblocheaza T34 si T35. Daca intarzie, mutam capacitatea libera pe exemple etichetate si verificari. T55 poate astepta fara sa blocheze candidatul.
- **21 februarie.** Verificam toate dependintele T45. Pentru T34 urmarim minimum 95% dintre esecurile istorice si un rezultat mai bun decat regula de pachet la acelasi buget. Fara esecuri cunoscute, masura ramane nedefinita. Suita completa continua sa ruleze. Orice criteriu neindeplinit cere remediere sau o decizie explicita de restrangere a produsului.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md) · [Estimari](16-consolidation-plan.md) · [Lansare](17-release-readiness.md)

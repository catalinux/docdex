# 16 · Plan de consolidare dupa Sprint 0

**26 decembrie 2026 · Propunere pe baza [auditului](15-current-state-audit.md)**

Obiectivul imediat este ca un agent sa recupereze informatia actuala din repo-ul potrivit, sa poata vedea cand lipsesc dovezi si sa consume mai putini tokeni la aceeasi calitate. Pastram contextul la cerere pana la decizia T16.

Din cele 42 de taskuri de baza, 15 au probe locale suficiente, 15 sunt partiale si 12 neincepute. Celelalte 10 sunt cele cinci extensii conditionale si cinci experimente. Estimarea preliminara de **28–48 zile-inginer** privea consolidarea unui scop restrans. Nu o folosim ca termen pentru cele 27 de taskuri de baza deschise. Reestimam dupa masurarea T16 si alegerea platformelor. [13](13-implementation-backlog.md) pastreaza criteriile si estimarile originale.

## Prioritati

Ordinea reflecta valoarea urmarita. [Backlog-ul](13-implementation-backlog.md) stabileste ce putem incepe. T17 poate avansa in paralel cu C4. Ordinea de mai jos nu schimba statutul taskurilor.

| Prioritate | Investitie | Proba care decide continuarea |
|---|---|---|
| 1 | [C4 · precizia cautarii](05-retrieval-engine.md#c4) | [Modul `focused`](05-retrieval-engine.md#c4-candidati-si-relevanta) recupereaza cele patru tinte si trece controalele negative. [Scanarea optimizata](05-retrieval-engine.md#c4-performanta) pastreaza toate cele 432 de liste. Pastreaza modul experimental, verifica latenta in release si investigheaza cele doua ranguri mai slabe inainte de extindere. |
| 2 | T16 · valoarea contextului dupa T11 si T15 | Compara A4 cu A3. Cere minimum 10% economie de tokeni de intrare fara pierdere de succes sau regresii suplimentare. Raporteaza separat costul cu cache si timpul. |
| 3 | T17 · prima lucrare de infrastructura | Pe copii izolate, intrerupe fiecare pas si verifica reluarea si restaurarea 0.2.103 cu permisiunile si continutul intacte. |
| 4–5 | T19 · identitate stabila, apoi T18 · izolare per worktree | Ambele necesita T11 si T17. Verifica redenumiri ambigue si doua checkout-uri cu acelasi HEAD si schimbari opuse. |
| 6 | T27–T28 · actualitatea memoriei | Limiteaza T26 la istoricul necesar. Dupa T18, T19, T26 si T47, leaga faptele de sursa si opreste injectarea celor neverificabile sau expirate. |
| 7 | T31–T34 · impact si teste | Dupa dependintele C9, explica selectia si compara cu suita completa. Pastreaza CI complet chiar daca pilotul trece pragul. |
| 8 | T35 · context v1, conditionat | Investeste doar dupa o decizie favorabila la T16 si indeplinirea T28, T31 si T33. |
| Ulterior | T26 extins si experimentele T48–T52 | Cere beneficiu masurat inainte de modele noi, extinderea grafului pentru cautare sau invatare continua. |

**De ce masuram separat.** [Repo-Premium](https://arxiv.org/abs/2611.20455) motiveaza o baza lexicala corecta pentru cereri fara identificatori. [CodeGrep](https://aclanthology.org/2026.realm-1.80/) raporteaza economii pe probleme rezolvate, iar [Context Has a Price](https://arxiv.org/abs/2611.22238) arata ca mai putine cautari pot costa mai mult cu cache. [MemDev-Bench](https://arxiv.org/abs/2610.27524) motiveaza reverificarea istoricului. Aceste rezultate externe sustin alegerea experimentelor. Decizia de activare depinde de probele Docdex.

## Sprint 1 · Corectitudine si rezultate reproductibile

C1 ([T47](06-evidence-memory.md)) si C2 (T06/T07) au trecut testele locale pe Windows. C4 este activ. C3 are rezultat pe Windows si asteapta rapoartele WSL si Linux. Pentru inchidere atasam revizia, configuratia, testul care esua, rezultatul ulterior si modul de revenire.

| Ordine si responsabil propus | Schimbare si dependinte | Acceptare | Revenire daca apar regresii |
|---|---|---|---|
| C1 · Finalizat · Memorie · T47 dupa T01 | Test automat pentru F2, completare limitata si citire stricta pe MCP, HTTP, CLI si in contextul automat. | La k=1 si k=5 versiunea actuala ramane accesibila. Testeaza si mai mult de k versiuni, numai istoric, lipsa de rezultate si limita atinsa. Semnaleaza raspunsul incomplet. Verifica simularea fara modificari. | Pastreaza datele si istoricul explicit. Dezactiveaza injectia automata a faptelor neverificate daca verificarea esueaza. |
| C2 · P0 · API · T06/T07 dupa T05 | Extinde testele A/B la cache, harta, referinte, export si operatii de context. Refoloseste manifestul existent. | Aceeasi cale relativa in doua repo-uri, revocare intre selectie si raspuns, flux si JSON. Zero continut la refuz si zero trimiteri in modul offline. | Refuza operatia compusa afectata si pastreaza clientul vechi. |
| C3 · P0 · Index · T11 dupa T10 | Ruleaza reconcilierea cu watcher oprit pe Windows, WSL si Linux. Verifica schimbare de continut cu data si dimensiune pastrate, apoi stergere si restart. | Trei rapoarte cu digest, generatie si lista rezultatelor. Nicio dovada expirata returnata drept actuala. | Semnaleaza explicit starea partiala si solicita reconciliere. |
| C4 · P0 · Cautare · T12 dupa T08/T09 | Rejoaca cele 9 descrieri si 2 simboluri ratate Top 1. Compara originalul, fork-ul cu optiunea oprita si fork-ul activ pe acelasi corpus. Separa efectul aliasurilor de fuziune. | Raport pe clase, ID-uri si ranguri pereche, cost si cazuri fara rezultat. Pastreaza 15/15 pe cai si 15/15 pe trace-uri, plus rezultatele corpusului initial. Pastreaza regresia existenta cu aliasuri opuse. | Revino la modul anterior de clasare. Pastreaza esecurile in setul de regresie si verifica imbunatatirile pe cazuri noi. |

**Dovezi C2.** [Testele A/B](../../src/api/v1/chat_tests.rs) folosesc aceeasi cale relativa in chat JSON si streaming, acelasi ID de sesiune la export DAG si un export de conversatie cu surse din repo-uri diferite. Pentru repo-uri criptate, exportul DAG cere `open`, iar exportul conversatiei cere `admin`. [MCP](../../src/api/mcp_http.rs) reverifica permisiunile de citire la returnarea raspunsului sau a lotului si [la livrarea evenimentului SSE](../../src/mcp_proxy.rs). Testul revoca doar `open` dupa trecerea raspunsului prin ambele cozi, pastrand `search`. [Manifestul](../../src/egress.rs) verifica zero apeluri catre transportul simulat in modul offline. [Testele de protocol](../../scripts/evaluation/test_surfaces.py) verifica izolarea sesiunilor de context local. Contextul v0 ramane indisponibil pe repo-uri criptate.

### T11 reconciliere fara watcher

**Windows verificat local. WSL si Linux raman deschise.** [Testul](../../src/index/content.rs#L468) modifica `one.rs` de doua ori pastrand dimensiunea si data. Dupa stergere verifica lipsa continutului, simbolurilor si arborelui sintactic, apoi inchide si redeschide indexul de pe disc fara reindexare. Tabelul arata prefixele identificatorilor si toate rezultatele pentru `alpha`, `bravo` si `gamma`.

| Etapa | Generatie | SHA-256 | Rezultate |
|---|---|---|---|
| Initial | `cb7cc3b3` | `d60d63387e1f` | `alpha` → `one.rs` |
| Reconciliere completa | `5e11172a` | `a05710d8c37f` | `bravo` → `one.rs` |
| Verificare in lot | `4369d68d` | `a78d12ebe30c` | `gamma` → `one.rs` |
| Stergere si reconciliere | `7c428c75` | absent | niciunul |
| Redeschidere | `7c428c75` | absent | niciunul |

[Workflow-ul de verificare](../../.github/workflows/vue-windows.yml) salveaza raportul complet pentru Windows si Linux in artefacte separate `t11-<OS>-<revizie>`. Pentru reproducere locala, seteaza `DOCDEX_T11_REPORT` la o cale absoluta de fisier JSON intr-un director existent, apoi ruleaza `cargo test --locked --lib same_timestamp_and_size_are_verified_without_watcher`. Pentru proba WSL ruleaza testul in distributia Linux din WSL si verifica valoarea `wsl` a campului `platform` in raport.

**Iesire din Sprint 1.** C1–C3 trec pe matricea declarata si C4 produce o comparatie reproductibila. Pentru orice tinta de cautare ratata consemnam cauza si decizia de a restrange sau continua. Pragurile din [14](14-context-intelligence.md) raman tinte de produs. T16 are criteriu separat.

## Sprint 2 · Decizia asupra contextului

1. **C5 · Context · T14/T15.** Dupa T06/T07/T10/T12/T13, verifica fiecare referinta intre selectie si raspuns. Schimba generatia, sterge sursa, depaseste bugetul, introdu instructiuni ostile si testeaza repo criptat. Accepta doar dovezi din acelasi snapshot, lipsuri explicate si refuzul documentat. Pastreaza serviciul local, fara LLM sau web. Retesteaza T15 dupa modificari.
2. **C6 · Evaluare · T16.** Dupa T11 si revalidarea T15, compara A3 cu A4 pe aceleasi taskuri, model, prompt, revizie, limite si teste ascunse. Randomizeaza ordinea, minimum trei repetari, separat la rece si la cald. Pastreaza timeout-urile si raporteaza indisponibilitatea. Elimina pe rand filtrele, bugetul, simbolurile si graful pentru a masura contributia fiecaruia.
3. **C7 · Maintainer · Decizie.** Publica intern rezultatele pereche, intervalele si esecurile pe clase dupa [protocolul A](03-evaluation-framework.md). Tinta este 50–100 taskuri in 8–12 repo-uri autorizate. Cu mai putine date eticheteaza rezultatul drept pilot. Extinde numai la o reducere de cel putin 10% a tokenilor de intrare totali, fara scadere a succesului sau crestere a regresiilor. La variatie mare extinde esantionul. Daca beneficiul lipseste, pastreaza primitivele, restrange sau opreste extinderea si replanifica T35, T38 si T45.

[Comparatia existenta](context-aware-simulator.md) intre varianta compacta si cea cu definitii a economisit 12,41% din tokenii de intrare pe 10 sarcini repetate de trei ori. Primul fisier corect a coborat de la 18 la 16 din 30, perechea fisier–simbol a urcat de la 0 la 7, iar p95 a crescut de la 6,82 la 8,09 s. Fara cazul CSV, costul a crescut cu 33,42%. Acest rezultat justifica o verificare suplimentara. Comparatia A3/A4 si tinta separata de reducere cu 40% fata de catalogul MCP complet raman deschise.

## Dependinte pentru consolidare

Grupurile pastreaza dependintele din 13. Prima parte din C8, T17, poate incepe inainte de decizia T16.

| Grup si responsabil propus | Ordine | Criteriu de iesire |
|---|---|---|
| C8 · Stocare si index | T17 dupa T06/T10, apoi T19 si T18 dupa T11/T17 | Oprire la fiecare etapa si restaurare verificata. Doua worktree-uri izolate. Identitate stabila fara uniri ambigue. |
| C9 · Graf | T20 dupa T17/T19, apoi T21, T22 si T23 | Compatibilitate v1/v2, dependinte Vue si workspace explicate, o constructie de adiacenta per snapshot cu RAM masurata. |
| C10 · Memorie | T26 dupa T17, T27 dupa T18/T19/T26/T47, apoi T28 → T29 → T30 | Citirea reverifica sursa, conflictele sunt reproductibile, deciziile retrase dispar din proiectii. |
| C11 · Impact si teste | T31 dupa T04/T21/T22, T32 dupa T19/T22, T33 dupa T31, apoi T34 | Recall impact ≥90%. Experiment C pe 200–500 commituri daca exista, recall teste ≥95% si economie fata de ownership. La zero esecuri recall este nedefinit. CI ramane complet. |
| C12 · Context si sesiuni | T35 dupa T16/T28/T31/T33, T36 dupa T29/T34, T37 dupa T07/T18/T28, T38 dupa T35/T37, T39 dupa T05/T30/T31/T37 | Pentru v1 cere +5 puncte procentuale de succes sau economie ≥10% la aceeasi calitate. Verifica reluare intre clienti, reconstructie, revocare si paritate intre transporturi. |
| C13 · Lansare | T43 dupa T18/T23/T35, T44 dupa T07/T29/T37/T39, apoi T45 dupa T34/T36/T38/T39/T43/T44 si T46 dupa T45 | [Matricea 17](17-release-readiness.md) completata cu probe si decizie separata de publicare. |

**In afara scopului imediat.** T24–T25 si T40–T42 se includ doar daca se asuma explicit suportul aferent. T48 este primul experiment optional dupa T16. Cere minimum 5% castig relativ nDCG@10 pe holdout, fara pierdere pe cai exacte sau depasiri de resurse. T49–T52 raman cercetare independenta. Orice reducere a domeniului 1.0 cere actualizarea explicita a dependentelor si a matricei de release.

[Master plan](README.md) · [Inventar](15-current-state-audit.md) · [Criterii originale](13-implementation-backlog.md)

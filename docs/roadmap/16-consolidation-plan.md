# 16 · Plan de consolidare dupa Sprint 0

**27 decembrie 2026 · Propunere pe baza [auditului](15-current-state-audit.md)**

Obiectivul imediat este ca un agent sa recupereze informatia actuala din repo-ul potrivit, sa poata vedea cand lipsesc dovezi si sa consume mai putini tokeni la aceeasi calitate. Pastram contextul la cerere pana la decizia T16.

## Efort ramas pana la 1.0

**Dupa inchiderea T54, T17, T26 si T11 pe `catalinux`** raman **72–132 zile-inginer**, cu mijlocul intervalului la 102 zile. Am scazut 1–2 zile pentru [T11](#t11-reconciliere-fara-watcher) din estimarea de 73–134 zile de dupa T17 si T26. Nucleul are 18 taskuri finalizate, 13 partiale (29–57 zile) si 11 neincepute (33–57 zile). Pastram integral cele 4–7 zile pentru T19 pana la verificarea integrarii in index. Cu 2–5 zile pentru C4, nucleul insumeaza 64–119 zile. T53 si T55 adauga 8–13 zile. Tabelul initial ramane reperul de la `3fecffd`.

**27 decembrie 2026 · cod la `3fecffd` si [backlog-ul de lucru](13-implementation-backlog.md).** Estimarea ajunge pana la decizia T46, inclusiv candidatul si verificarile de lansare. Pentru ordinea initiala, cu T54, T53 si T55 inainte de 1.0, estimarea initiala a fost de **aproximativ 114 zile-inginer**. Acesta este mijlocul intervalului de 80–147 zile, rotunjit pentru planificare.

| Plan initial la `3fecffd` | Zile-inginer estimate atunci |
|---|---:|
| 15 taskuri finalizate din nucleul de 42 | 0 |
| 15 taskuri partiale la inceput, inclusiv T17 si T26 | 30–60 |
| 12 taskuri neincepute din nucleu, la estimarile din backlog | 37–64 |
| Inchiderea investigatiei C4 | 2–5 |
| **Nucleul 1.0 inclusiv T45 si T46** | **69–129** |
| T54, T53 si T55, daca pastram ordinea actuala | +11–18 |
| **Planul la `3fecffd` pana la T46** | **80–147** |

La 15 zile efective pe luna pentru un inginer, nucleul ocupa aproximativ 4,6–8,6 luni, iar planul cu extensii 5,3–9,8 luni. Cele 28–48 zile din estimarea preliminara acopereau doar o consolidare restransa.

Am folosit [auditul initial](15-current-state-audit.md), actualizarile din Sprint 1 si [matricea de lansare](17-release-readiness.md). T06 si T47 sunt inchise. Verificarile de integrare raman in taskurile care le cer. T12 este implementat. Pentru [C4](05-retrieval-engine.md#c4-trafic-mcp-si-concurenta) am rezervat separat analiza celor 12 ratari, controalele negative si masurarea latentei. Pastram optiunea de a lasa `focused` dezactivat. Implementarea T53 este bugetata separat.

### Calendar cu trei sesiuni Codex

[Planul saptamanal](18-weekly-plan.md) incepe pe 28 decembrie 2026 cu C4 si T11, restaurarea T17 si comparatia schemelor T54. Tinta accelerata pentru T46 este 28 februarie 2027, cu rezerva pana pe 7 martie. Verificam pe 10 ianuarie daca ritmul de integrare sustine aceasta tinta. Calendarul pastreaza ponderile initiale pentru masurarea ritmului.

### Prognoza dupa ritmul din Git

**Reper de planificare cu Codex la 27 decembrie 2026.** Daca ritmul ultimei saptamani se mentine, estimam **10–14 saptamani pana la decizia T46**, cu un reper central in a doua jumatate a lui martie 2027. Includem T54, T53 si T55. Masuram ritmul intregului proiect. Git nu identifica sigur contributia Codex, numarul sesiunilor sau orele lucrate.

| Interval local inclusiv | Revizii pe ramura catalinux | Commituri fara merge | Zile cu commituri |
|---|---|---:|---:|
| 12–27 decembrie | `8233ba4..3fecffd` | 77 | 10 |
| 21–27 decembrie | `7fe1d4a..3fecffd` | 21 | 4 |
| 25–27 decembrie | `eab7076..3fecffd` | 20 | 3 |

Intervalele se suprapun. Am folosit data comiterii in ora locala si toate ramurile integrate pana la `3fecffd`, fara modificarile din directorul de lucru. Pe ultimele sapte zile, diferenta intre capetele intervalului acopera 37 de fisiere in `src` si 25 in `tests` si `scripts/evaluation`. Din ultimele 20 de commituri, 13 au domeniul `search`. [C4](05-retrieval-engine.md#c4-trafic-mcp-si-concurenta) si verificarile T11 au avansat, dar raman deschise.

**Cum transformam efortul in calendar.** Pentru fiecare task finalizat folosim mijlocul estimarii originale din [backlog](13-implementation-backlog.md). Suma exprima volumul planificat al livrabilelor, fara a presupune ca acele zile au fost efectiv lucrate. Impartim efortul central ramas, 113,5 zile-inginer, la volumul livrat pe saptamana calendaristica.

| Scenariu | Volum estimat livrat pe saptamana | Durata la efortul central |
|---|---:|---:|
| Ritmul de la inceputul planului, 15 taskuri finalizate | 46 × 7 / 16 = 20,1 | 5,6 saptamani |
| Ultimele 7 zile, cu tot efortul T06 atribuit inchiderii | 4 pentru T14 + 1,5 pentru T15 + 2,5 pentru T47 + 3 pentru T06 = 11 | 10,3 saptamani |
| Aceeasi saptamana, fara credit pentru T06 | 8 | 14,2 saptamani |

T14 si T15 apar in `4d00743`, T47 in `28cf40c`. T06 incepe in `71b5c3c` pe 12 decembrie si se inchide prin `b4b5068` si `5ff1114` pe 25 decembrie. Cele doua variante recente arata cat depinde rezultatul de atribuirea acestui task. Nu extrapolam ritmul initial, care include multe livrabile mici. Un singur commit poate cumula munca mai multor zile.

**Incertitudine.** Cele 10–14 saptamani tin fix efortul central. Daca variaza si efortul intre 80 si 147 de zile, aceleasi ritmuri dau aproximativ 7–18 saptamani. Aceste scenarii nu sunt intervale statistice. Recalculeaza dupa T16, cand putem masura si timpul pentru validare pe mai multe platforme.

### Ce lipseste la taskurile partiale

| ID | Zile ramase | Lucrare ramasa dupa probele disponibile |
|---|---:|---|
| T16 | 3–6 | [Pilotul la cald](evidence/t16-pilot.json) acopera sapte cazuri sintetice. [Pilotul la rece](evidence/t16-cold-pilot.json) foloseste acelasi set. Masoara intrarea totala si cache-ul pe proiecte independente, izoleaza contributiile si verifica regresiile. |
| T18 | 4–7 | Integrarea in index are [probe locale](18-weekly-plan.md#actualizare-locala--30-decembrie-2026). Repeta pe Linux si verifica reluarea dupa hibernare. |
| T19 | 4–7 | Aliasurile pentru functii Rust si Vue au trecut probe locale pe mai multe generatii. Verifica si coexistenta cu indexuri vechi si limitele la schimbarea contextului. |
| T20 | 2–4 | Porneste de la graful v2. Adauga relatiile tipizate, provenienta, migrarea si paritatea cu versiunile vechi. |
| T23 | 1–3 | Exista cache pentru graf. Masoara adiacenta, reutilizarea pe generatie, memoria si evacuarea. |
| T29 | 2–3 | Exista inlocuirea faptelor. Verifica atomicitatea, conflictele concurente, reluarea si revenirea. |
| T30 | 1–3 | Exista operatii pe straturile de memorie. Verifica retragerea deciziilor din toate proiectiile, cache-urile si exporturile. |
| T31 | 3–5 | Exista diff si traversare. Completeaza traseele intre simboluri si valideaza impactul pe ambele revizii. |
| T36 | 1–3 | Exista istoricul de sesiune. Leaga eroarea de cauza, modificare si test, inclusiv pentru solutii expirate. |
| T37 | 2–4 | Exista sincronizare si explicatii. Mai trebuie capsula portabila, reluarea progresiva si revocarea intre doi clienti. |
| T39 | 2–4 | Exista capabilitati si context v0. Verifica negocierea, paritatea intre transporturi, erorile si anularea. |
| T43 | 2–4 | Exista controlul resurselor. Masoara profilurile de 10k si 100k fisiere si recuperarea dupa intrerupere. |
| T44 | 2–4 | Refoloseste probele T06 si T07. Verifica integrat izolarea, logurile, exporturile si pachetul instalat. |

Cele 11 taskuri neincepute din nucleu sunt T21, T22, T27, T28, T32–T35, T38, T45 si T46. T45 si T46 includ deja 5–9 zile pentru candidat si decizie. Cele cinci extensii conditionale T24–T25 si T40–T42 ar adauga 17–30 zile daca se cere suportul integral. T48–T52 si T56 raman in afara estimarii pentru lansare.

**Urmatoarea reestimare.** Dupa C4 si T16, verifica daca avem suficiente proiecte si esecuri istorice pentru experimente, daca pastram T35 si daca putem rula matricea Windows, Linux si macOS. Estimarea presupune acces la aceste medii si la datele de evaluare. Asteptarea accesului, refacerea majora dupa un experiment nereusit si publicarea ulterioara deciziei T46 raman in afara intervalului.

## Prioritati

Ordinea reflecta valoarea urmarita. [Backlog-ul](13-implementation-backlog.md) stabileste ce putem incepe. Ordinea de mai jos nu schimba statutul taskurilor.

| Prioritate | Investitie | Proba care decide continuarea |
|---|---|---|
| 1 | [C4 · precizia cautarii](05-retrieval-engine.md#c4) | [Reverificarea](05-retrieval-engine.md#c4-trafic-mcp-si-concurenta) confirma 222/222 tinte de regresie, 16 controale negative goale si 114/114 tinte istorice pe ruta individuala. Din [196 cereri fara verdict](evidence/c4-negative-audit.json), niciuna nu a primit automat eticheta negativa. Pastreaza modul experimental pana la confirmarea negativelor reale si a [latentei la opt clienti](05-retrieval-engine.md#c4-la-opt-clienti-dupa-gruparea-scrierilor-dag) pe o masina dedicata. |
| 1a | T54 · finalizat · 3–5 zile estimate | [Comparatorul](../../scripts/evaluation/mcp_schema.md) a verificat cele trei profiluri la integrare. Referinta recurenta este `3fecffd` cu exportul T05 din `e3a5966`. |
| 1b | T53 · nume MCP → cod · 4–7 zile | Partial. [Testul MCP](../../scripts/evaluation/test_surfaces.py) verifica 19 operatii pe o selectie de surse reale. [Pe proiectul complet](18-weekly-plan.md#actualizare-locala--30-decembrie-2026) au trecut 19/19. Mai trebuie cazuri independente si masurarea separata a costului. Tinta este 17/19 pe primul loc la cereri de implementare, fara legaturi certe in cazurile ambigue. |
| 2 | T16 · valoarea contextului dupa T11 si T15 | Compara A4 cu A3. Cere minimum 10% economie de tokeni de intrare fara pierdere de succes sau regresii suplimentare. Raporteaza separat costul cu cache si timpul. |
| 3 | T17 · finalizat | [Reluarea dupa intrerupere si restaurarea](12-migration-strategy.md#t17--restaurare-verificata-pe-windows) au trecut. Repeta proba pe fiecare pachet candidat. |
| 4–5 | T19 · identitate stabila, in paralel cu T18 · izolare per worktree | Ambele necesita T11 si T17. Verifica redenumiri ambigue si doua checkout-uri cu acelasi HEAD si schimbari opuse. |
| 6 | T27–T28 · actualitatea memoriei | Limiteaza T26 la istoricul necesar. Dupa T18, T19, T26 si T47, leaga faptele de sursa si opreste injectarea celor neverificabile sau expirate. |
| 7 | T31–T34 · impact si teste | Dupa dependintele C9, explica selectia si compara cu suita completa. Pastreaza CI complet chiar daca pilotul trece pragul. |
| 7a | T55 · documentatie afectata · 4–6 zile | Imediat ce T31 identifica simbolurile din ambele revizii, verifica mutari si stergeri in Markdown. Poate avansa in paralel cu T33. |
| 8 | T35 · context v1, conditionat | Investeste doar dupa o decizie favorabila la T16 si indeplinirea T28, T31 si T33. |
| Ulterior | T26 extins si experimentele T48–T52 | Cere beneficiu masurat inainte de modele noi, extinderea grafului pentru cautare sau invatare continua. |
| Dupa 1.0 | T56 · explorare vizuala · 6–10 zile | Programeaza interfata locala dupa lansare. Verifica paritatea cu T31, limitele de afisare si retragerea accesului. |

### Ordinea de implementare a extensiilor

Pentru un singur inginer, ordinea initiala a fost **T54 → T53 → T55 → T56**, intercalata cu lucrarile din tabel. T54 foloseste direct catalogul existent. Pentru T53, ingheata mai intai setul C4 si masoara separat efectul legaturilor catre cod. Cele doua taskuri P0 insumeaza **7–12 zile-inginer** din estimarea initiala. T54 este inchis.

T55 si T56 insumeaza **10–16 zile-inginer**. Ambele depind de T31. Prioritizam raportul asupra documentatiei pentru ca poate fi folosit direct la review. Amanarea interfetei pana dupa 1.0 este o alegere de calendar. T56 nu depinde tehnic de T55 sau T46. Niciuna dintre extensii nu conditioneaza inchiderea C4, pilotul T16 sau lansarea.

**De ce masuram separat.** [Repo-Premium](https://arxiv.org/abs/2611.20455) motiveaza o baza lexicala corecta pentru cereri fara identificatori. [CodeGrep](https://aclanthology.org/2026.realm-1.80/) raporteaza economii pe probleme rezolvate, iar [Context Has a Price](https://arxiv.org/abs/2611.22238) arata ca mai putine cautari pot costa mai mult cu cache. [MemDev-Bench](https://arxiv.org/abs/2610.27524) motiveaza reverificarea istoricului. Aceste rezultate externe sustin alegerea experimentelor. Decizia de activare depinde de probele Docdex.

## Sprint 1 · Corectitudine si rezultate reproductibile

C1 ([T47](06-evidence-memory.md)) si C2 (T06/T07) au trecut testele locale pe Windows. C4 este activ. C3 a trecut pe Windows, WSL 2 si Linux. Pentru inchidere atasam revizia, configuratia, testul care esua, rezultatul ulterior si modul de revenire.

| Ordine si responsabil propus | Schimbare si dependinte | Acceptare | Revenire daca apar regresii |
|---|---|---|---|
| C1 · Finalizat · Memorie · T47 dupa T01 | Test automat pentru F2, completare limitata si citire stricta pe MCP, HTTP, CLI si in contextul automat. | La k=1 si k=5 versiunea actuala ramane accesibila. Testeaza si mai mult de k versiuni, numai istoric, lipsa de rezultate si limita atinsa. Semnaleaza raspunsul incomplet. Verifica simularea fara modificari. | Pastreaza datele si istoricul explicit. Dezactiveaza injectia automata a faptelor neverificate daca verificarea esueaza. |
| C2 · P0 · API · T06/T07 dupa T05 | Extinde testele A/B la cache, harta, referinte, export si operatii de context. Refoloseste manifestul existent. | Aceeasi cale relativa in doua repo-uri, revocare intre selectie si raspuns, flux si JSON. Zero continut la refuz si zero trimiteri in modul offline. | Refuza operatia compusa afectata si pastreaza clientul vechi. |
| C3 · Finalizat · P0 · Index · T11 dupa T10 | Ruleaza reconcilierea cu watcher oprit pe Windows, WSL si Linux. Verifica schimbare de continut cu data si dimensiune pastrate, apoi stergere si restart. | Trei rapoarte cu digest, generatie si lista rezultatelor. Nicio dovada expirata returnata drept actuala. | Semnaleaza explicit starea partiala si solicita reconciliere. |
| C4 · P0 · Cautare · T12 dupa T08/T09 | Rejoaca cele 9 descrieri si 2 simboluri ratate Top 1. Compara originalul, fork-ul cu optiunea oprita si fork-ul activ pe acelasi corpus. Separa efectul aliasurilor de fuziune. | Raport pe clase, ID-uri si ranguri pereche, cost si cazuri fara rezultat. Pastreaza 15/15 pe cai si 15/15 pe trace-uri, plus rezultatele corpusului initial. Pastreaza regresia existenta cu aliasuri opuse. | Revino la modul anterior de clasare. Pastreaza esecurile in setul de regresie si verifica imbunatatirile pe cazuri noi. |

**Dovezi C2.** [Testele A/B](../../src/api/v1/chat_tests.rs) folosesc aceeasi cale relativa in chat JSON si streaming, acelasi ID de sesiune la export DAG si un export de conversatie cu surse din repo-uri diferite. Pentru repo-uri criptate, exportul DAG cere `open`, iar exportul conversatiei cere `admin`. [MCP](../../src/api/mcp_http.rs) reverifica permisiunile de citire la returnarea raspunsului sau a lotului si [la livrarea evenimentului SSE](../../src/mcp_proxy.rs). Testul revoca doar `open` dupa trecerea raspunsului prin ambele cozi, pastrand `search`. [Manifestul](../../src/egress.rs) verifica zero apeluri catre transportul simulat in modul offline. [Testele de protocol](../../scripts/evaluation/test_surfaces.py) verifica izolarea sesiunilor de context local. Contextul v0 ramane indisponibil pe repo-uri criptate.

### T11 reconciliere fara watcher

**Finalizat la [`f2fb0cf`](https://github.com/catalinux/docdex/actions/runs/52151949676).** Aceeasi revizie a trecut proba fara watcher pe [Windows](evidence/t11-f2fb0cf/windows.json), [Linux](evidence/t11-f2fb0cf/linux.json) si [WSL 2](evidence/t11-f2fb0cf/wsl.json). [Manifestul](evidence/t11-f2fb0cf/manifest.json) fixeaza revizia si SHA-256 pentru fiecare raport din [artefactul comun](https://github.com/catalinux/docdex/actions/runs/52151949676/artifacts/17993612555). Cele 12 generatii sunt distincte intre platforme si intre schimbarile de continut. Redeschiderea pastreaza generatia stergerii. Proba WSL a rulat pe runnerul GitHub, independent de configuratia locala.

**Windows si Linux verificate la `a8abf4c`.** [GitHub Actions](https://github.com/catalinux/docdex/actions/runs/52129515545) a produs rapoartele [Linux](evidence/t11-a8abf4c/linux.json) si [Windows](evidence/t11-a8abf4c/windows.json). Arhivele corespund sumelor SHA-256 publicate de GitHub. Fiecare raport are patru generatii independente si cinci etape. Stergerea si redeschiderea pastreaza aceeasi generatie. [Proba WSL](../../scripts/evaluation/README.md#reproduce-the-missing-wsl-leg-for-s1) ramane deschisa.

**[Reverificare la `bc7352e`](https://github.com/catalinux/docdex/actions/runs/52134978769).** [Manifestul](evidence/t11-bc7352e/manifest.json) leaga rapoartele [Linux](evidence/t11-bc7352e/linux.json) si [Windows](evidence/t11-bc7352e/windows.json) de revizia completa si de SHA-256 pentru fiecare fisier. Cele opt generatii sunt distincte. Pentru reproducerea la aceasta revizie ruleaza [scriptul WSL](../../scripts/evaluation/t11_wsl_runner.py) conform exemplului din antet, pe un kernel WSL real. Scriptul exporta revizia exacta si valideaza cele trei rapoarte inainte de publicarea manifestului local. Pastreaza separat rezultatele din alte revizii.

[Testul](../../src/index/content.rs#L468) modifica `one.rs` de doua ori pastrand dimensiunea si data. Dupa stergere verifica lipsa continutului, simbolurilor si arborelui sintactic, apoi inchide si redeschide indexul de pe disc fara reindexare. Tabelul rularii locale initiale pe Windows arata prefixele identificatorilor si toate rezultatele pentru `alpha`, `bravo` si `gamma`.

| Etapa | Generatie | SHA-256 | Rezultate |
|---|---|---|---|
| Initial | `cb7cc3b3` | `d60d63387e1f` | `alpha` → `one.rs` |
| Reconciliere completa | `5e11172a` | `a05710d8c37f` | `bravo` → `one.rs` |
| Verificare in lot | `4369d68d` | `a78d12ebe30c` | `gamma` → `one.rs` |
| Stergere si reconciliere | `7c428c75` | absent | niciunul |
| Redeschidere | `7c428c75` | absent | niciunul |

[Workflow-ul de verificare](../../.github/workflows/vue-windows.yml) valideaza fiecare raport cu [validatorul T11](../../scripts/evaluation/validate_t11.py) in modul `--single`, apoi salveaza raportul complet pentru Windows si Linux in artefacte separate `t11-<OS>-<revizie>`. Pentru reproducere locala, seteaza `DOCDEX_T11_REPORT` la o cale absoluta de fisier JSON intr-un director existent, apoi ruleaza `cargo test --locked --lib same_timestamp_and_size_are_verified_without_watcher`. Pentru proba WSL ruleaza testul in distributia Linux din WSL si verifica valoarea `wsl` a campului `platform` in raport. Pentru verificarea comuna foloseste `--wsl` si `--linux` impreuna, cu `--windows` pentru a include toate cele trei platforme.

**Verificarea comuna in CI.** Dupa testele native, jobul `t11-wsl` instaleaza Ubuntu 24.04 pe un runner temporar Windows 2025. Executabilul de test folosit pe Linux este verificat prin SHA-256 si rulat pe sistemul de fisiere WSL 2. Kernelul trebuie sa confirme WSL 2. Validatorul compara cele cinci etape si verifica daca generatiile sunt distincte intre platforme. Doar dupa validare se publica `t11-parity-<revizie>` cu `linux.json`, `windows.json`, `wsl.json` si `manifest.json`. Din directorul artefactului extras, ruleaza urmatoarea comanda cu calea catre validatorul din checkout.

```sh
python3 -B "$REPO/scripts/evaluation/validate_t11.py" --wsl wsl.json --linux linux.json --windows windows.json --revision-manifest manifest.json
```

**Iesire din Sprint 1.** C1–C3 trec pe matricea declarata si C4 produce o comparatie reproductibila. Pentru orice tinta de cautare ratata consemnam cauza si decizia de a restrange sau continua. Pragurile din [14](14-context-intelligence.md) raman tinte de produs. T16 are criteriu separat.

## Sprint 2 · Decizia asupra contextului

1. **C5 · Context · T14/T15.** Dupa T06/T07/T10/T12/T13, verifica fiecare referinta intre selectie si raspuns. Schimba generatia, sterge sursa, depaseste bugetul, introdu instructiuni ostile si testeaza repo criptat. Accepta doar dovezi din acelasi snapshot, lipsuri explicate si refuzul documentat. Pastreaza serviciul local, fara LLM sau web. Retesteaza T15 dupa modificari.
2. **C6 · Evaluare · T16.** T11 si T15 au trecut. Compara A3 cu A4 pe aceleasi taskuri, model, prompt, revizie, limite si teste ascunse. Randomizeaza ordinea, minimum trei repetari, separat la rece si la cald. Pastreaza timeout-urile si raporteaza indisponibilitatea. Elimina pe rand filtrele, bugetul, simbolurile si graful pentru a masura contributia fiecaruia.
3. **C7 · Maintainer · Decizie.** Publica intern rezultatele pereche, intervalele si esecurile pe clase dupa [protocolul A](03-evaluation-framework.md). Tinta este 50–100 taskuri in 8–12 repo-uri autorizate. Cu mai putine date eticheteaza rezultatul drept pilot. Extinde numai la o reducere de cel putin 10% a tokenilor de intrare totali, fara scadere a succesului sau crestere a regresiilor. La variatie mare extinde esantionul. Daca beneficiul lipseste, pastreaza primitivele, restrange sau opreste extinderea si replanifica T35, T38 si T45.

[Comparatia existenta](context-aware-simulator.md) intre varianta compacta si cea cu definitii a economisit 12,41% din tokenii de intrare pe 10 sarcini repetate de trei ori. Primul fisier corect a coborat de la 18 la 16 din 30, perechea fisier–simbol a urcat de la 0 la 7, iar p95 a crescut de la 6,82 la 8,09 s. Fara cazul CSV, costul a crescut cu 33,42%. Acest rezultat justifica o verificare suplimentara. Comparatia A3/A4 si tinta separata de reducere cu 40% fata de catalogul MCP complet raman deschise.

## Dependinte pentru consolidare

Grupurile pastreaza dependintele din 13. Prima parte din C8, T17, este finalizata.

| Grup si responsabil propus | Ordine | Criteriu de iesire |
|---|---|---|
| C8 · Stocare si index | T17 dupa T06/T10, apoi T19 si T18 dupa T11/T17 | Oprire la fiecare etapa si restaurare verificata. Doua worktree-uri izolate. Identitate stabila fara uniri ambigue. |
| C9 · Graf | T20 dupa T17/T19, apoi T21, T22 si T23 | Compatibilitate v1/v2, dependinte Vue si workspace explicate, o constructie de adiacenta per snapshot cu RAM masurata. |
| C10 · Memorie | T26 dupa T17, T27 dupa T18/T19/T26/T47, apoi T28 → T29 → T30 | Citirea reverifica sursa, conflictele sunt reproductibile, deciziile retrase dispar din proiectii. |
| C11 · Impact si teste | T31 dupa T04/T21/T22, T32 dupa T19/T22, T33 si T55 independent dupa T31, T34 dupa T32/T33 | Recall impact ≥90%. Experiment C pe 200–500 commituri daca exista, recall teste ≥95% si economie fata de ownership. La zero esecuri recall este nedefinit. CI ramane complet. |
| C12 · Context si sesiuni | T35 dupa T16/T28/T31/T33, T36 dupa T29/T34, T37 dupa T07/T18/T28, T38 dupa T35/T37, T39 dupa T05/T30/T31/T37 | Pentru v1 cere +5 puncte procentuale de succes sau economie ≥10% la aceeasi calitate. Verifica reluare intre clienti, reconstructie, revocare si paritate intre transporturi. |
| C13 · Lansare | T43 dupa T18/T23/T35, T44 dupa T07/T29/T37/T39, apoi T45 dupa T34/T36/T38/T39/T43/T44 si T46 dupa T45 | [Matricea 17](17-release-readiness.md) completata cu probe si decizie separata de publicare. |

**In afara scopului imediat.** T24–T25 si T40–T42 se includ doar daca se asuma explicit suportul aferent. T48 este primul experiment optional dupa T16. Cere minimum 5% castig relativ nDCG@10 pe holdout, fara pierdere pe cai exacte sau depasiri de resurse. T49–T52 raman cercetare independenta. T56 foloseste graful C11 dupa lansare. Orice reducere a domeniului 1.0 cere actualizarea explicita a dependentelor si a matricei de release.

[Master plan](README.md) · [Inventar](15-current-state-audit.md) · [Criterii originale](13-implementation-backlog.md)

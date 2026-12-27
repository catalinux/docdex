# 14 · Context verificabil pentru agenti

> Prioritati istorice din 15 decembrie. T13–T15 sunt implementate la `4d00743`. Vezi [masuratorile pe Docdex](15-current-state-audit.md) si [decizia ramasa pentru T16](16-consolidation-plan.md).

**Revizie din 15 decembrie 2026** · [Master plan](README.md) · [Backlog](13-implementation-backlog.md) · [Protocol de evaluare](03-evaluation-framework.md)

Decizia de produs este sa masuram cat de bine poate un agent rezolva o sarcina cu un singur pachet de dovezi locale. Prioritatea imediata este T13–T16. Prima investitie experimentala dupa pilot este cautarea dupa descrieri. Pe cele doua proiecte evaluate, T12 pune fisierul corect pe primul loc pentru 30 din 30 de cai exacte, dar numai pentru 7 din 30 de descrieri.

## Inainte de T13

1. **Identifica versiunile.** La data analizei, originalul v0.2.103 corespundea lui `9d7d88c`, iar fork-ul publicat era la `b99e4c6`. Local, `c655ab2` adauga starea indexului si acoperirea grafului, `9c4a063` adauga CSV/TSV si motivele excluderii, iar `3d1108f` documenteaza procesul de release Windows. Inregistreaza separat HEAD, modificarile locale, SHA-ul binarului, build ID si revizia indexului la fiecare rulare. Numarul de versiune singur nu identifica implementarea.
2. **Valideaza candidatul izolat.** Testeaza o schimbare de HEAD, modificari locale fara commit si o generatie partiala. Separa potrivirea metadatelor de verificarea continutului. Verifica un fisier fara parser, un import nerezolvat si doua fisiere cu acelasi nume. O referinta textuala ramane un indiciu. Pentru CSV/TSV verifica randurile multilinie, coordonatele sursa si motivele excluderii. Publicarea si instalarea sunt decizii separate.
3. **Compara patru variante.** Foloseste originalul, T08, T12 si candidatul validat pe aceleasi revizii Docdex si rm-refresh, cu stare izolata. Pastreaza amprentele corpusului si interogarilor, configuratia rankingului, hardware-ul si versiunea evaluatorului. Verifica limita efectiva MCP. Daca o varianta accepta doar opt rezultate, compara toate la opt si raporteaza separat variantele care accepta zece. Marcheaza functiile absente explicit.
4. **Livreaza raportul.** Include ranguri pe caz, regresii, MRR, latenta p50/p95/p99 la rece si la cald, CPU, RAM maxima, timp si dimensiune de indexare, precizia simbolurilor si a relatiilor etichetate, tokeni MCP pe sarcina si erori. Pastreaza rezultatele brute local. Identifica separat costul verificarii worktree-ului la cerere.

## E1 · Pilotul de context

| Pas | Ce implementam | Cum decidem |
|---|---|---|
| T13 | Rezervam spatiu pentru campurile obligatorii, unim fragmentele suprapuse si numaram raspunsul serializat. | Testam 256, 2.000 si 8.000 de tokeni cu doi tokenizatori. Zero depasiri la numarare exacta. Un buget imposibil produce un raspuns explicit. |
| T14 | Apelul propus `docdex_task_context` combina cautare, fragmente, simboluri si impact limitat. Include locatie, generatie, motivul selectiei, verificarea si omisiunile. | Un agent poate deschide fiecare dovada in aceeasi generatie. La schimbarea generatiei, raspunsul indica limitele. Pilotul functioneaza offline, fara LLM. |
| T15 | Selectam instructiunile aplicabile caii si pastram originea lor. | Testele cu instructiuni imbricate si continut adversarial respecta bugetul si permisiunile. |
| T16 | Comparam apelul unic cu secventa de instrumente individuale, pe aceleasi sarcini si cu acelasi model. | Aplicam [experimentul A](03-evaluation-framework.md). Publicam esecurile pe clase. Daca pilotul pierde calitate, restrangem contextul si reevaluam T35 si T38. |

Exemplu de acceptare pentru T14. La intrebarea „Unde se verifica dreptul de a modifica o comanda?”, agentul primeste codul relevant si dovezile disponibile despre apelanti. Daca graful nu acopera limbajul, raspunsul precizeaza aceasta limita. Testele afectate si memoria verificata intra in T35 dupa validarea surselor lor.

## T48

**Primul experiment optional dupa T16**, independent de pornirea T17. Folosim estimarea existenta din E7 o singura data. Etichetarea extinsa se estimeaza separat. T48 poate fi inchis cu rezultat negativ fara a bloca 1.0.

1. Construieste un set separat de descrieri scrise manual, inclusiv in romana si engleza, erori fara cale completa si intrebari fara raspuns. Eticheteaza fisierele si fragmentele relevante inainte de rulare. Separa proiectele de reglaj de cele folosite la validarea finala.
2. Fixeaza costul maxim de RAM, latenta si indexare conform [profilului de performanta](11-performance.md). Compara BM25, apoi contributia simbolurilor si a grafului. Evalueaza separat propagarea scorurilor prin Personalized PageRank. Dupa exemplul [Aider](https://github.com/Aider-AI/aider/blob/main/aider/repomap.py#L525), personalizeaza pornirea dupa fisierele active si simbolurile mentionate. Compara cu ordinea fara personalizare la acelasi buget de tokeni. Include un modul cu multi apelanti care nu rezolva sarcina.
3. Compara embeddings locale pentru cod si fuziunea listelor prin Reciprocal Rank Fusion. Testeaza fuziunea mai intai pe descrieri fara identificatori, cu aceiasi candidati si fara PageRank. [SocratiCode](https://github.com/giancarloerra/SocratiCode/blob/main/src/services/qdrant.ts#L1102) ilustreaza combinarea celor doua liste. Pastreaza identificatorii si caile exacte drept controale. Inregistreaza licenta, versiunea modelului si costul reindexarii. Masoara separat un reranker local cu o fereastra fixa de candidati.
4. Elimina pe rand fiecare componenta si repeta masurarea. Conform experimentului B, adoptarea unui model cere o crestere relativa de cel putin 5% la nDCG@10 pe setul rezervat, fara degradare pe cai exacte sau depasiri ale profilului. Daca nu trece, pastreaza cautarea lexicala si structurala.

## E2–E5 · Ce urmeaza dupa pilot

| Directie si dependinte | Livrabil verificabil |
|---|---|
| E2 · T17–T25 | Izoleaza doua worktree-uri cu modificari opuse. Leaga simbolurile de identitati stabile si relatii tipizate. Compara Tree-sitter cu importul SCIP si LSP optional pe cazuri cu metode omonime. Respinge locatiile din alta revizie. |
| E3 · T26–T30 si T47 | Pilot local de intretinere a memoriei. La stergere, mutare sau schimbarea digestului identifica faptele afectate, marcheaza dovezile expirate si propune rezolvarea duplicatelor. Pastreaza istoricul si cere confirmare la ambiguitate. Verifica reluarea repetata fara efecte suplimentare. |
| E4 · T31–T35 | Leaga liniile din diff de simboluri, apelanti si teste. Afiseaza motivul fiecarei recomandari si compara cu suita completa. Cand graful e partial, recomanda suita completa. |
| E5 · T38–T39 | Compara catalogul MCP complet cu descoperirea progresiva si raspunsurile incrementale. Masoara separat definitiile, rezultatele, apelurile suplimentare si tokenii totali per client. Pastreaza instrumentele existente si retransmite dovezile schimbate. |
| E5 · T40–T41, conditionat de suport | Piloteaza traseul ruta API → handler → serviciu → test pe un exemplu etichetat. Diferentiaza apelurile deduse de cele observate la executie. Marcheaza verigile necunoscute si testeaza o ruta omonima fara legatura. |
| E7 · T52, optional | Leaga doar contractele publicate de proiecte cu acord bilateral, fara index comun implicit. Testeaza revocarea accesului intre selectie si livrarea contextului, inclusiv in cache. |

## Indicatori urmariti

[Masurarea T12](05-retrieval-engine.md) foloseste 120 de cazuri derivate din cod, cate 30 pe clasa. Originalul public nu a fost masurat in aceasta comparatie. Tinte propuse pentru evaluarea extinsa, distincte de criteriile de acceptare ale experimentelor A–C.

| Indicator | T12 | Tinta propusa |
|---|---:|---:|
| Top 1 general | 90/120 | ≥ 90% |
| Top 10 general | 103/120 | ≥ 97% |
| MRR@10 | 0,7892 | ≥ 0,92 |
| Top 1 descrieri | 7/30 | ≥ 70% |
| Top 1 simboluri | 23/30 | ≥ 95% |
| Top 1 cai exacte si stack traces cu cale | 30/30 fiecare | Mentine rezultatele pe corpusul initial |
| Reducere tokeni MCP per sarcina fata de catalogul complet | De masurat | ≥ 40% la calitate mentinuta |

Raporteaza separat corpusul initial si setul independent. Orice divulgare intre proiecte fara autorizare blocheaza livrarea fluxului afectat.

## Cercetarea care motiveaza prioritatile

| Sursa primara | Observatie si aplicatie in Docdex |
|---|---|
| [Cursor, cautare semantica](https://cursor.com/blog/semsearch) | Rezultatele pe intrebari naturale motiveaza T48. Masuram contributia locala pe clase. |
| [Cursor, context dinamic](https://cursor.com/blog/dynamic-context-discovery) si [eficienta tokenilor](https://cursor.com/blog/improved-token-efficiency) | Incarcarea la cerere a definitiilor MCP motiveaza T13 si T39. Economia raportata de Cursor depinde de client. |
| [GitNexus, interfata MCP](https://github.com/abhigyanpatwari/GitNexus/blob/main/docs/mcp-reference.md) | Cautarea hibrida si gruparea dupa fluxuri leaga T48 de analiza impactului din T31–T34. |
| [Serena, servere de limbaj](https://github.com/oraios/serena) | Rezolvarea referintelor prin LSP motiveaza comparatia cu analiza sintactica in T24–T25. |
| [Augment, Context Engine MCP](https://www.augmentcode.com/blog/context-engine-mcp-now-live) si [versiuni CLI](https://www.augmentcode.com/changelog) | Selectia workspace-ului per cerere si accesul la modificarile locale motiveaza T14, T18 si testele de izolare T52. |
| [GitHub, Copilot Dreaming](https://docs.github.com/en/copilot/concepts/prompting-and-context/copilot-dreaming) | Intretinerea memoriei in fundal motiveaza verificarea faptelor si conflictelor in T27–T30. |

Sursele descriu alegerile furnizorilor. Comparatia directa de performanta intre produse ramane deschisa.

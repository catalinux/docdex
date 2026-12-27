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
| A · C4 si T11 | Integrate prin `4028d07` si `c50ecaa`. [Raportul C4 din d1f6216](evidence/c4-history.json) a trecut verificarea offline pentru 27.980 de apeluri. In modul `focused`, ruta individuala a trecut de la 102 la 114 din 114 tinte Top 10. [CI la `bc7352e`](https://github.com/catalinux/docdex/actions/runs/52134978769) a confirmat cele cinci etape T11 pe [Windows](evidence/t11-bc7352e/windows.json) si [Linux](evidence/t11-bc7352e/linux.json). | Pastreaza `off` implicit. Repeta [proba sub sarcina](05-retrieval-engine.md#c4-sub-sarcina-sustinuta) pe o masina dedicata, incepand cu Tokio la opt clienti. O rulare locala s-a suprapus cu o compilare Rust. Repeta C4 cu [exemple negative confirmate](../../scripts/evaluation/c4_negatives.md), separat de cele 196 de cereri neetichetate. Pentru T11 lipseste [proba WSL](../../scripts/evaluation/t11_wsl_runner.py). |
| B · T17 si T26 | Finalizate. [T17](12-migration-strategy.md#t17--restaurare-verificata-pe-windows) a pastrat datele si separarea proiectelor dupa reinstalarea 0.2.103. [T26](../http_api.md#repo-memory) a trecut pe Linux si Windows pentru corectii retroactive, limitele de valabilitate, izolarea si istoricul grafului. | La T45 repeta proba pe pachetele candidatului. T27 mai depinde de T18 si T19. |
| C · T54 | Finalizat prin `3250429` si `30cf172`. [Cele trei profiluri](../../scripts/evaluation/mcp_schema.md) exportate pe `catalinux` sunt compatibile cu referinta `3fecffd` (113 instrumente fiecare). Comparatia legacy fata de `173f64e` trece de la 107 la 113 fara incompatibilitati detectate. | Repeta verificarea la schimbarea catalogului. Cele sapte cazuri A3/A4 sunt pregatite pentru T16. Cele sase probe T15 au trecut pe Windows. Comparatia asteapta proba WSL din T11. |

## Calendar

Fiecare coloana reprezinta o sesiune. Sesiunile de pe acelasi rand pot lucra in paralel. In aceeasi celula, sageata indica ordinea. Un task dependent incepe pe revizia integrata si verificata a predecesorului. Datele sunt tinte de finalizare.

| Saptamana | Codex A | Codex B | Codex C | Ce verificam la integrare |
|---|---|---|---|---|
| S1 · 28 dec – 3 ian | C4 · cautare → T11 · WSL si Linux | T17 · restaurare → T26 · istoric temporal (finalizate) | T54 · compatibilitatea schemelor MCP (finalizat) | Rapoarte T11 pe toate mediile, restaurare 0.2.103 cu date si permisiuni intacte, set C4 fixat. Verificam accesul la proiectele pilot si la mediile de lansare. |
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

1. **A · cautare si index.** Pastreaza fix setul C4 din `d1f6216`. Verifica separat controalele negative si latenta sub sarcina. Pentru T11 completeaza [proba WSL](16-consolidation-plan.md#t11-reconciliere-fara-watcher). Rezultatele Windows si Linux sunt verificate la `a8abf4c`, `bc7352e` si `9384b10`. Pentru scriptul WSL foloseste manifestul inclus la `bc7352e`. Nu combina rapoarte din revizii diferite.
2. **B · restaurare.** Pastreaza [proba T17](../../scripts/evaluation/t17_migration_blackbox.py) in verificarea executabilului Windows. La fiecare candidat verifica si citirea datelor restaurate cu versiunea originala. T18 si T19 asteapta T11.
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

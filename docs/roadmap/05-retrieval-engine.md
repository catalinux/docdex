# 05 · Retrieval si calitatea indexului

T08–T12, T15 si T48. Obiectivul imediat este ca prima pagina sa contina dovezi utile pentru intentia utilizatorului. In sesiunea initiala, toate cele patru rezultate pentru affected tests au fost rapoarte JSON din artifacts/tests. Observatia nu este un benchmark repetat si nu justifica excluderea tuturor JSON-urilor.

| Caz | Regula propusa | Contraexemplu de test |
|---|---|---|
| Cale explicita | Rezolva direct in scope, pastreaza excluderile ferme | Un raport indexat cerut explicit ramane accesibil |
| Simbol | Exact inainte de alias, apoi definitii si referinte | Doua clase cu acelasi nume in pachete diferite |
| Stack trace | Extrage cale, linie, mesaj si apoi vecini | Cale Windows si mesaj in log generat |
| Cerere libera | Lexical cu vocabular local si fuziune optionala | Acronim comun mai multor module |
| Investigatie CI | Permite rapoarte si teste cu eticheta de origine | Un raport nu trebuie eliminat pentru ca este generat |

## Ordinea schimbarii

1. Pastreaza politica de includere din index/ignore_rules. Pentru fisiere admise calculeaza separat semnale generated, vendor, minified, repetitie si tip. Nicio exceptie de ranking nu readuce fisiere excluse.
2. Aplica retrogradarea inainte de taierea finala top-k, altfel rezultate bune pot ramane in afara ferestrei. Limiteaza candidatii intermediari si raporteaza truncarea. Schimbarea ponderilor nu necesita reindexare daca semnalele sunt disponibile.
3. Afiseaza motiv, scor pe semnal cand exista, rang initial si final, origine si interval. Pastreaza explicatiile scurte din Hit. Urmareste doar valori agregate implicit.
4. Testeaza un corpus cu cod scris manual, lockfile, bundle, fixture JSON, snapshot, fisier generat dar editabil si manifest de build. Publica false positives si false negatives pe fiecare clasa.
5. Activeaza reguli noi intai in comparatie paralela fara a modifica rezultatul livrat. Revino la rankingul vechi prin configuratie daca scade calitatea. Evalueaza scriptul C2LLM separat, fara sa presupui ca strategia lui este deja activa in search.

## T08 · Comparatie locala

Seteaza `DOCDEX_GENERATED_RANKING` in mediul procesului Docdex. Nu e necesara reindexarea. Politica de includere ramane in `ignore_rules` si `decide_file`.

| Valoare | Comportament |
|---|---|
| `off` (implicit) | Ranking lexical existent. Foloseste acest mod si pentru revenire. |
| `shadow` | Ambele cautari folosesc acelasi snapshot Tantivy. Livreaza varianta existenta si scrie in logul debug daca ordinea difera, impreuna cu `legacy_elapsed_us` si `generated_elapsed_us`. A doua trecere compara ID-urile, refoloseste verificarile comune si omite fragmentele. Timpul ei masoara doar comparatia, fara costul complet de livrare in modul `on`. |
| `on` | Aplica noul ranking lexical inainte de top-k. Etapele ulterioare de ranking structural pot schimba ordinea. |
| `focused` (experimental) | Extinde `on` pentru descrieri in engleza. [Masuratori si limite](#c4-candidati-si-relevanta). Selecteaza `on` pentru comparatia precedenta. |

Pentru k pozitiv, fereastra lexicala este `min(max(4*k, 16), k+64)`. Un rezultat suplimentar detecteaza truncarea. O cale relativa exacta, inclusiv cu separator Windows, se cauta separat prin ID in acelasi index si poate adauga un candidat. Nu citim documente neindexate ca fallback. In `retrieval_explanation.signals`, `lexical_rank` indica pozitia inainte si dupa ajustare in aceasta fereastra, iar `candidate_window_truncated` indica existenta altor candidati.

Rezultatele clasificate ca artefact, vendor, generate, minificate, snapshot sau lockfile primesc 20% din scorul lexical. Termenii `report`, `reports`, `artifacts` si `coverage` pastreaza scorul artefactelor. Pentru documente cu text identic, cel mai bine clasat dupa ajustare isi pastreaza scorul, iar celelalte primesc 25% din scorul ajustat. Nu comparam documente goale sau compuse doar din spatii albe. O cale exacta are prioritate fata de duplicate si trece de filtrul de relevanta chiar daca numele fisierului lipseste din text.

Regulile de cale se aplica in toate modurile, inclusiv cand un rezultat provine din simboluri, AST sau acces direct la un raport. La redeschiderea indexului, regulile noi pot elimina un rezultat chiar daca datele structurale vechi sunt inca stocate. Cautarea criptata decide eligibilitatea pe baza caii indexate, fara sa citeasca sursa. Verificarea binara a fisierelor mari ramane la ingestie. In logul debug, `candidate_bytes` reprezinta volumul textului indexat evaluat in fereastra, inclusiv continutul gol sau format din spatii.

### Pilot reproductibil

Runnerul izoleaza mediul daemonului. Selecteaza modul prin argumentul CLI, implicit `off`. Foloseste acelasi executabil si directoare de iesire noi pentru fiecare serie. Exemplu PowerShell din radacina proiectului

```powershell
$out = "target/evaluation/t08-$(Get-Date -Format yyyyMMdd-HHmmss)"
$binary = "target/release/docdexd.exe"
py -3 -B scripts/evaluation/run.py $binary --out "$out/off" --generated-ranking off
foreach ($mode in "shadow", "on") {
    py -3 -B scripts/evaluation/run.py $binary --out "$out/$mode" --generated-ranking $mode --check-baseline "$out/off/quality.json"
}
```

Campul `generated_ranking` identifica modul configurat in manifestul JSONL si in `quality.json`. Raportul Markdown il afiseaza langa build. Modul descrie candidatul, deci nu modifica identificatorul protocolului. Rapoartele vechi fara acest camp afiseaza `unknown`. Pentru profilarea locala a ferestrei mari si a SHA-256, ruleaza `cargo test --locked --release --lib profile_large_candidate_bodies -- --ignored --nocapture`.

### Masuratori locale din 13 decembrie 2026

Pilotul MCP A3 a folosit acelasi executabil release Windows, 12 cazuri sintetice, trei repetari si modul `hint`. Rezultatele de calitate au fost identice la rece si la cald. Nicio cerere A3 nu a expirat. Ultimele doua coloane provin din teste Rust separate, fara transport MCP.

| Mod | Succes A3 pe serie | MRR | Recall@10 | nDCG@10 | p95 repo (ms) | p95 documente mari (ms) |
|---|---:|---:|---:|---:|---:|---:|
| off | 33/36 | 0.864 | 0.955 | 0.888 | 1.06 | 16.52 |
| shadow | 33/36 | 0.864 | 0.955 | 0.888 | 5.33 | 110.84 |
| on | 36/36 | 1.000 | 0.955 | 0.968 | 3.63 | 92.16 |

Pragul automat de 50 ms se aplica testului repo cu indexul de biblioteci prezent. Profilul suplimentar foloseste 16 documente identice, k=4, 20 de masuratori si 4.190.576 octeti in fereastra extinsa. SHA-256 masurat izolat a costat in medie 15,62 ms pe fereastra. Media izolata nu se poate scadea din p95 pentru a prezice o optimizare. Pastram `off` implicit. Aceste rezultate T08 preced optimizarea descrisa mai jos.

### Verificare pe exemple sintetice

Testul `index::generated::tests::origins_and_exceptions` verifica eticheta de origine separat de includerea in index. Fiecare exemplu este evaluat fata de toate cele sase clase penalizate. Esantionul mic verifica regulile si nu estimeaza rata erorilor in proiecte reale.

| Clasa | Exemple pozitive | Fals pozitive | Fals negative |
|---|---:|---:|---:|
| Artefact | 1 | 0 | 0 |
| Vendor | 1 | 0 | 0 |
| Generat | 1 | 0 | 0 |
| Minificat sau bundle | 2 | 0 | 0 |
| Snapshot | 1 | 0 | 0 |
| Lockfile | 1 | 0 | 0 |

Cele patru controale fara penalizare sunt codul manual, un fixture JSON, manifestul de build si fisierul cu marcaj `@generated editable`. Testul cu sase rapoarte identice verifica separat cele cinci penalizari pentru duplicate. Pentru `affected tests` cu un singur rezultat, codul manual urca de pe pozitia 7 pe pozitia 1 in pilotul MCP local.

Limitele includ cod manual in directoare de rapoarte, bundle-uri fara sufix cunoscut si marcaje de generare dupa prima linie. Fisierele cu extensii excluse raman in afara indexului chiar daca exista o regula de clasificare pentru ele.

## T09–T12 · Contracte si validare

T09 adauga rangul initial, pozitia returnata, motivul selectiei si contoare pentru omisiuni. Testul `scripts/evaluation/test_surfaces.py` compara HTTP si MCP pe un proiect temporar, inclusiv pentru documentatia unei biblioteci si candidati vechi trimisi la rerank. Seteaza `DOCDEX_TEST_BINARY` la executabilul compilat pentru aceste teste.

T10 marcheaza actualizarea in `index.pending` inainte sa modifice straturile. Publicarea inlocuieste atomic `index_ready.json` dupa commit, reload si actualizarea grafului. Generatia include identitatea repo-ului si a worktree-ului, revizia si starea Git observate la publicare, versiunile parserelor, simbolurilor si grafului si opstamp-ul Tantivy. Un repo fara Git are `revision` si `dirty` nule. In timpul unei scrieri, dupa o intrerupere sau in lipsa unui manifest compatibil, `partial=true` avertizeaza ca straturile pot proveni din momente diferite. Recuperarea necesita reconstructie. Un cititor MCP separat verifica opstamp-ul publicat de scriitorul HTTP.

T11 pastreaza comparatia rapida a metadatelor la montare. Reconcilierea explicita compara si continutul cu digestul SHA-256 al textului indexat. Watcher-ul verifica pana la 32 de cai cunoscute la fiecare 30 de secunde. Descoperirea fisierelor noi ramane in sarcina notificarilor si a reconcilierii complete. Cautarea verifica rezultatele selectate si omite dovezile schimbate pana la reindexare. Snapshot-urile criptate raman independente de sursa de pe disc si nu publica digesturi ale textului in clar.

T12 clasifica interogarile si foloseste, in modul `on`, locatii relative de forma `at function (src/module.ts:42:1)`. Fuzioneaza candidatul direct din acelasi index cu fereastra lexicala inainte de taiere. O cale indexata are prioritate fata de aliasuri. Sunt suportate numele din `package.json` si prefixele wildcard din `compilerOptions.paths` in fisiere JSON valide de maximum 128 KiB din radacina proiectului. Nu este un resolver TypeScript complet. Nu interpreteaza JSON cu comentarii, configuratii mostenite sau pachete externe.

### Garantii dupa review

- Un cititor MCP cu un snapshot existent lasa reconstructia in responsabilitatea writer-ului. In timpul unei publicari poate returna rezultate lexicale cu `partial=true`. Daca generatia se schimba in timpul citirii unei cai JSON sau YAML, raspunsul pastreaza ID-ul initial si marcheaza citirea partiala.
- Citirile de simboluri si AST verifica sursa si stabilitatea generatiei. Cand dovada nu poate fi confirmata, datele structurale raman indisponibile pana la actualizare. Regula de izolare a snapshot-urilor criptate ramane activa.
- Watcher-ul verifica starea actuala a fiecarei cai din lot. Un fisier lipsa sau exclus este eliminat din index. O eroare temporara la citire pastreaza documentul indexat pentru urmatoarea verificare. Loturile cu modificari publica o generatie la final, cu o singura citire a starii Git si o singura rescriere a manifestului. Commit-urile Tantivy raman per fisier.
- Aliasurile validate beneficiaza de aceeasi protectie la filtrarea rezultatelor ca o cale exacta. La reranking repetat, `initial_rank` ramane prima pozitie cunoscuta, iar `rank` reflecta lista curenta.

### Documente mari dupa optimizare

Clasarea reutilizeaza digestul calculat la ingestie cand este disponibil. Pentru candidatii intermediari retine adresele documentelor si construieste fragmentele dupa selectia top-k. In lipsa digestului, deduplicarea calculeaza SHA-256 din corpul indexat.

Profilul release pe Windows, cu aceleasi 16 documente si 20 de masuratori, a dat urmatoarele valori. Testul foloseste direct un index cu drept de scriere. A fost compilat inaintea corectiei separate de sincronizare pentru cititorii MCP read-only. Reindexarea unui alt proiect a rulat concomitent. Valorile sunt orientative.

| Mod | p50 (ms) | p95 (ms) |
|---|---:|---:|
| off | 23.55 | 25.10 |
| shadow | 49.27 | 51.31 |
| on | 26.90 | 29.14 |

Fata de masurarea T08, p95 cu ranking activ a scazut cu aproximativ 68%. In modul off a crescut de la 16.52 la 25.10 ms. Noul flux verifica si continutul rezultatelor si reciteste documentele selectate. Testul nu izoleaza costul fiecarei schimbari. Cu ranking activ, p95 in testul obisnuit pe repo a fost 4.82 ms si p95 pentru repo plus biblioteci a fost 6.25 ms.

### Latenta dupa review

Am repetat profilul release dupa eliminarea fragmentelor din trecerea experimentala `shadow`. Tabelul arata p95 in milisecunde. Prima rulare s-a suprapus cu indexarea de evaluare. Urmatoarele doua au rulat dupa terminarea ei.

| Test | Cu indexare | Separat 1 | Separat 2 |
|---|---:|---:|---:|
| Documente mari, off | 23.98 | 22.92 | 25.24 |
| Documente mari, shadow | 35.34 | 29.80 | 26.34 |
| Documente mari, on | 33.66 | 27.99 | 29.48 |
| Repo, on | 5.49 | 4.73 | 4.75 |
| Repo si biblioteci, on | 6.75 | 6.08 | 6.48 |

Intr-un repo Git temporar, modificarea simultana a 12 fisiere a produs o singura schimbare de generatie observata. Am verificat fiecare fisier prin `docdex_symbols`. Cele 22 de cautari MCP din timpul verificarii au reusit. Un fisier care nu mai putea fi decodat ca UTF-8 a fost omis la cautare, iar textul a redevenit disponibil dupa corectare.

### Comparatie pe doua proiecte reale

Foloseste Python 3 si doua executabile locale. Ruleaza comenzile din radacina Docdex, cu o cale de iesire noua pentru fiecare masuratoare. Fara `--binary`, scriptul interogheaza daemonul local deja pornit.

```text
python scripts/evaluation/checkout.py --repo <repo> --binary <T08> --mode on --out target/before.json
python scripts/evaluation/checkout.py --repo <repo> --binary <T12> --mode on --baseline target/before.json --out target/after.json
```

Sunt 15 cazuri pe clasa si proiect, cu definitii distincte din 120 de fisiere urmarite in Git si indexate. Cazurile sunt determinate de surse. Comparatia refuza modificarea amprentei esantionului. Rapoartele contin identificatori si ranguri, fara interogari sau cod sursa. MRR@k este media inverselor rangurilor pana la pozitia k, cu zero pentru absente. Evaluatorul citeste limita publicata de `docdex_batch_search`, o inregistreaza in `cutoff` si refuza comparatiile cu limite diferite sau nedeclarate. Cu `--binary` seteaza `DOCDEX_MCP_MAX_RESULTS=10` doar in mediul temporar. Descrierile provin din separarea cuvintelor din identificatori. Rezultatele nu estimeaza precizia pentru intrebari scrise liber de utilizatori.

Masurare pe Windows, 13 decembrie 2026. Prima coloana de rezultate provine de la daemonul anterior. T08 a reprodus aceleasi rezultate la reindexarea in stare temporara. Buildul T12 cu corectia cititorului MCP a reprodus toate cele 120 de ranguri ale primei rulari T12. Verificarea locala a reconcilierii a rulat pe Windows. WSL si Linux raman de verificat. T08 si T12 au avut rankingul activ. In masurarea initiala, MCP a limitat raspunsul la 8 rezultate, chiar daca evaluatorul a cerut 10. Cifrele de mai jos sunt recalculate din rangurile salvate pentru top 1 / top 8 / MRR@8.

| Clasa | Initial | T08 | T12 |
|---|---|---|---|
| Simbol, 30 | 23 / 29 / 0.8483 | 23 / 29 / 0.8483 | 23 / 29 / 0.8483 |
| Cale, 30 | 18 / 30 / 0.7708 | 30 / 30 / 1.0000 | 30 / 30 / 1.0000 |
| Stack trace, 30 | 7 / 18 / 0.3637 | 8 / 18 / 0.3820 | 30 / 30 / 1.0000 |
| Descriere, 30 | 6 / 14 / 0.2928 | 7 / 14 / 0.3094 | 7 / 14 / 0.3094 |
| Total, 120 | 54 / 91 / 0.5689 | 68 / 91 / 0.6349 | 90 / 103 / 0.7894 |

T12 a imbunatatit 22 de ranguri fata de T08, cate 11 in fiecare proiect, fara regresii observate in top 8. Toate castigurile suplimentare au venit din stack traces care contineau calea relativa corecta. Din cele 17 absente ramase, 16 sunt descrieri. Prioritatea urmatoare este testarea unor descrieri formulate manual si a urmelor incomplete, fara calea exacta.

### Comparatie la limita MCP verificata de 10

Dupa review, toate cele 120 de ranguri la limita de 8 au ramas identice cu cele ale versiunii T12 anterioare. Am repetat separat ambele masuratori cu limita 10 confirmata prin `tools/list`. Amprentele cazurilor coincid cu esantionul anterior. Fereastra de candidati depinde de k, deci rangurile pot varia si intre primele opt pozitii.

| Clasa | T08 top 1 / top 10 / MRR@10 | T12 dupa review top 1 / top 10 / MRR@10 |
|---|---|---|
| Simbol, 30 | 23 / 29 / 0.8483 | 23 / 29 / 0.8483 |
| Cale, 30 | 30 / 30 / 1.0000 | 30 / 30 / 1.0000 |
| Stack trace, 30 | 8 / 19 / 0.3853 | 30 / 30 / 1.0000 |
| Descriere, 30 | 7 / 14 / 0.3087 | 7 / 14 / 0.3087 |
| Total, 120 | 68 / 92 / 0.6356 | 90 / 103 / 0.7892 |

22 de ranguri au crescut si 98 au ramas identice, inclusiv absentele comune. Niciun rang nu a scazut. Comparatia la 10 rezultate foloseste T08 drept baza. Tabelul pentru opt rezultate include si daemonul folosit inainte de T08.

## C4

**26 decembrie 2026 · [candidati si relevanta](#c4-candidati-si-relevanta).** Modul experimental `focused` a recuperat cele patru tinte absente si a eliminat rezultatele pe cele patru controale negative. Pastram setarea implicita. Probele de mai jos separa clasarea in daemon de primul experiment, care verifica definitiile prin apeluri MCP suplimentare.

Am reluat pe Windows cele 60 de cazuri [Sprint 0](evidence/sprint0/on.json) in aceeasi ordine si am adaugat 60 de fisiere distincte din acelasi checkout Docdex. Descrierile provin din numele definitiilor. Acest generator favorizeaza potrivirea dupa nume. Comparatia anterioara pe doua proiecte ramane separata.

### Rezultate pe aceleasi 120 de cazuri

Celulele arata Top 1 / Top 10. [CSV cu ranguri pereche](evidence/c4.csv) contine ID-ul complet, clasa, grupul, semnalele si costul in apeluri. Rangul 0 inseamna ca fisierul asteptat lipseste din Top 10. Fiecare cautare de baza a intors cel putin un rezultat in toate cele trei moduri.

| Varianta | Descrieri | Simboluri | Cai | Trace-uri | Total | MRR@10 |
|---|---|---|---|---|---|---|
| Original 0.2.103 | 12 / 22 | 27 / 29 | 12 / 29 | 11 / 23 | 62 / 103 | 0.6474 |
| Fork off | 12 / 22 | 27 / 29 | 12 / 29 | 11 / 23 | 62 / 103 | 0.6474 |
| Fork on | 12 / 22 | 27 / 29 | 30 / 30 | 30 / 30 | 99 / 111 | 0.8619 |
| On + fuziune | 13 / 28 | 27 / 29 | 30 / 30 | 30 / 30 | 100 / 117 | 0.8916 |
| On + simboluri | 22 / 22 | 29 / 29 | 30 / 30 | 30 / 30 | 111 / 111 | 0.9250 |
| On + ambele | 25 / 28 | 29 / 29 | 30 / 30 | 30 / 30 | 114 / 117 | 0.9625 |

Originalul si fork-ul off au dat aceleasi 120 de ranguri. On a imbunatatit 37, toate pe cai si trace-uri. Fata de on, combinatia a imbunatatit 18 ranguri, fara regresii observate. Pe cele 60 de cazuri istorice Top 1 a trecut de la 50 la 58, iar pe cele 60 suplimentare de la 49 la 56. Nu am observat semnalul `manifest_alias` in esantion. Testul separat `test_opposite_aliases_choose_between_identical_candidates` confirma ca on urmeaza maparea locala intre doua fisiere identice, iar off nu emite semnalul. Fuziunea nu participa la acest test.

### Ce s-a intamplat cu cele 11 ratari istorice

Desi toate cele 60 de ID-uri coincid, in Sprint 0 scorul off era 30/60, iar on 49/60. Acum sunt 33/60 si 50/60. ID-urile verifica fisierele tinta si cererile, fara sa garanteze identitatea tuturor fisierelor din index. Binarul fork difera si el de cel din audit. Cauza exacta a diferentei ramane deschisa.

- La reluarea on, `d373e138` trece de pe 2 pe 1 si `abf2c429` de pe 7 pe 6. Celelalte 58 de ranguri coincid cu on din audit.
- Combinatia aduce pe primul loc sapte descrieri si un simbol din cele zece ratari ramase. `a1f956b3` ajunge pe 2, iar simbolul `4bc63dbc` ramane in afara listei. Acesta din urma necesita candidati suplimentari.
- In total raman trei absente si trei rezultate pe locul 2. Printre tintele de pe locul 2 sunt constante locale si o declaratie JavaScript intr-un sir de test Rust. Generatorul bazat pe expresii regulate le considera definitii. Pastram toate randurile si cerem etichete verificate manual pentru etapa urmatoare.

### Cost si decizie

In aceasta rulare, indexarea / cautarea de baza au durat 163.46 / 5.39 s pentru original, 164.92 / 6.05 s pentru off si 181.80 / 7.04 s pentru on. Rularile s-au suprapus partial. Timpii sunt orientativi. Dupa cautarea on, evaluarea comuna a celor trei variante a durat 3.72 s pentru 28 de cautari si 240 de apeluri `docdex_symbols` suplimentare. Nu putem deduce din acest timp latenta fiecarei variante sau costul unei sarcini de agent.

### Cereri naturale si cost

Am adaugat [24 de cazuri manuale](evidence/c4-queries.json) in afara checkout-ului indexat. Cele 16 formulari in engleza pornesc de la schimbari anterioare din istoria Git. Fiecare are o singura tinta verificata manual, desi pot fi relevante si alte fisiere. Cele patru trace-uri incomplete omit directorul sau calea. Ultimele patru cer functionalitate absenta din Docdex. Acesta este un pilot pe un singur proiect, fara trafic real de la utilizatori.

[Protocol](../../scripts/evaluation/README.md#paired-c4-timing-and-manual-queries) · [Rezultate si costuri](evidence/c4-costs.json). Am rulat 144 de cazuri × 5 variante × 3 repetari pe acelasi daemon izolat, in ordine amestecata. Fiecare varianta porneste cu o cautare proprie. Toate rangurile s-au repetat. Cele patru variante anterioare au reprodus integral [rangurile generate](evidence/c4.csv). Raportam cazuri distincte, apeluri pe repetare si timpii tuturor repetarilor, inclusiv cautarea initiala. Cache-urile sunt comune. Timpii descriu acest build Windows dev.

| Varianta | Top 1 / Top 10 pe 120 generate | Top 1 / Top 10 pe 16 naturale | Cautari + apeluri de simboluri pe 16 naturale | p50 / p95 pe cereri naturale (ms) |
|---|---|---|---|---|
| On | 99 / 111 | 5 / 12 | 16 + 0 | 51 / 87 |
| Simboluri | 111 / 111 | 5 / 12 | 16 + 65 | 102 / 189 |
| Fuziune | 100 / 117 | 5 / 12 | 28 + 0 | 75 / 124 |
| Ambele | 114 / 117 | 5 / 12 | 28 + 65 | 143 / 238 |
| Maximum patru verificari | 112 / 114 | 5 / 12 | 28 + 45 | 122 / 171 |

Varianta limitata verifica primele patru fisiere eligibile in ordinea data de fuziune. Se opreste la prima definitie confirmata si promoveaza numai acel fisier. Pe cazurile generate reduce apelurile de simboluri de la 240 la 93, cu doua rezultate Top 1 mai putin fata de combinatia completa. Pastreaza 30/30 pe cai si 30/30 pe trace-urile complete.

Niciun rang al tintelor manuale nu s-a schimbat. Patru dintre cele 16 cereri naturale ocolesc experimentul din cauza punctuatiei sau lungimii. Pentru celelalte 12 cautarea suplimentara nu a schimbat pozitia tintei. Pe trace-uri incomplete toate variantele obtin 2/4 Top 1 si 4/4 Top 10. Toate intorc rezultate la fiecare dintre cele patru cereri fara raspuns. Aceste controale sunt excluse din Top 1 si Top 10.

### C4 candidati si relevanta

**Activare explicita.** `DOCDEX_GENERATED_RANKING=focused` foloseste aceeasi schema de index. Reporneste daemonul cu valoarea anterioara pentru revenire. Valoarea implicita ramane `off`. Comparatia C4 foloseste `on` drept baza.

Am verificat mai intai [cererile manuale](evidence/c4-queries.json) la limita de 50. Trei tinte au aparut pe locurile 34, 12 si 29. Cea pentru numararea tokenilor a ramas absenta. Pe controale, termeni precum `calculate` si `records` au atras rezultate fara legatura cu sarcina. Fereastra de candidati depinde de limita, deci acest diagnostic este separat de masurarea la zece rezultate.

Modul experimental actioneaza numai pe descrieri simple cu 3–10 termeni distincti dupa normalizare. Omite cai, urme de stiva, identificatori camelCase, sintaxa explicita de cautare, caractere non-ASCII si indexuri criptate. Foloseste forme scurte pentru unele sufixe englezesti. Pe acelasi snapshot, pe langa fereastra lexicala, cauta conjunctia ultimilor doi termeni si adauga cel mult 32 de candidati distincti. Pastreaza regulile de eligibilitate si verificarea sursei.

Un candidat trebuie sa contina doi termeni diferiti la cel mult 32 de pozitii distanta in cale si continut sau sa aiba un indiciu de declaratie pentru ultimul cuvant. Verificarea declaratiei este textuala. Scorul tine cont de ordine, repetare limitata, cale si numele fisierului. Semnalele `normalized_pair_match` si `focused_query_match` indica sursa suplimentara si evaluarea. `insufficient_term_support` numara candidatii eliminati. Daca filtrul goleste lista, cautarea structurala locala nu o completeaza din nou pe suprafata de cautare. Bibliotecile si web-ul se evalueaza separat.

[Protocol de reproducere](../../scripts/evaluation/README.md#native-c4-ranking) · [Ranguri si costuri](evidence/c4-relevance.json). Modurile `on` si `focused` folosesc acelasi executabil Windows dev si acelasi index local al copiei Docdex `4d00743`. Binarul raporteaza revizia de baza `ce5b026` si include modificarile C4 inainte de commit. Raportul identifica executabilul prin SHA-256. Am verificat toate cele 144 de ID-uri si rangurile pereche la limita 10, cu trei repetari per mod.

| Clasa | On Top 1 / Top 10 | Focused Top 1 / Top 10 | Tinte pierdute din Top 10 |
|---|---|---|---|
| Cereri naturale, 16 | 5 / 12 | 11 / 16 | 0 |
| Trace-uri incomplete, 4 | 2 / 4 | 2 / 4 | 0 |
| Descrieri generate, 30 | 12 / 22 | 22 / 27 | 0 |
| Simboluri, 30 | 27 / 29 | 27 / 29 | 0 |
| Cai, 30 | 30 / 30 | 30 / 30 | 0 |
| Trace-uri complete, 30 | 30 / 30 | 30 / 30 | 0 |

- Tinta pentru numararea tokenilor apare pe 2, cea pentru reutilizarea fragmentelor pe 1, statisticile pe extensii pe 1, iar istoricul executarilor pe 3. Numarul de controale negative cu rezultate scade de la 4/4 la 0/4.
- Doua ranguri scad. Cererea 11 despre CSV trece de pe 3 pe 4 si descrierea generata `9d77d8b6` de pe 1 pe 2. Nicio tinta prezenta anterior in Top 10 nu a iesit din lista.
- Pe proiectul sintetic separat, prima incercare a pierdut cazurile `locale` si `edited`. Dupa protejarea numelor de declaratii si a identificatorilor camelCase, simulatorul A4 a revenit la 11/12 in ambele moduri, iar A3 a trecut de la 6/12 la 7/12, la rece si la cald. Cazul `spacing` ramane nerezolvat in A4. Am folosit o repetare si acelasi prag de regresie.

**Latenta.** Dupa incheierea compilarilor si a testelor, am repetat masurarea separat, mai intai cu `on`, apoi cu `focused`. Pe cele 16 cereri naturale p50 a crescut de la 81 la 312 ms si p95 de la 141 la 640 ms. Timpii includ apelul MCP si exclud indexarea. Rangurile si numarul de rezultate au coincis cu prima serie in toate cele 864 de masuratori. Aceste valori descriu buildul de dezvoltare pe Windows.

### C4 performanta

Am comparat modul `focused` din `6d67dc7` cu aceeasi clasare dupa optimizarea scanarii. Am folosit acelasi index local Docdex `4d00743`, pe Windows, cu doua executabile dev. Am masurat intai referinta si apoi varianta optimizata, fara compilari simultane. Ambele au folosit aceeasi ordine pseudoaleatoare si cate trei repetari. Mediana referintei in aceasta sesiune a fost 261 ms pe cereri naturale. Cei 312 ms de mai sus provin din alta rulare.

| Cereri | p50 inainte / dupa (ms) | p95 inainte / dupa (ms) |
|---|---|---|
| 16 naturale | 261 / 179 | 480 / 239 |
| 30 descrieri generate | 229 / 156 | 418 / 311 |
| 4 controale negative | 226 / 81 | 492 / 145 |
| Toate cele 144 | 62 / 62 | 399 / 231 |

**Precizie.** [Verificarea listelor](../../scripts/evaluation/README.md#checking-native-ranking-parity-across-builds) a confirmat aceleasi ID-uri, cai si scoruri in aceeasi ordine pentru toate cele 432 de raspunsuri. Top 1 si Top 10 raman 11/16 si 16/16 pe cereri naturale, respectiv 109/120 si 116/120 pe cazurile generate. Toate cele patru controale negative au ramas fara rezultate. Cele doua scaderi de rang fata de `on` se pastreaza.

Pe proiectul sintetic separat, toate scorurile agregate au ramas identice dupa optimizare. La o repetare, A3 a rezolvat 7/12 cazuri si A4 a rezolvat 11/12, atat la rece cat si la cald.

**Cost.** Scanarea delimiteaza cuvintele si tranzitiile camelCase intr-o singura trecere. Primele doua litere elimina comparatiile imposibile inainte de normalizare. Verificarea declaratiilor evita descompunerea pe linii cand lipseste textul cautat. Fereastra de candidati, pragurile, ponderile si verificarea sursei raman aceleasi.

[Masuratorile pe clase](evidence/c4-performance.json) folosesc duratele apelurilor MCP `docdex_batch_search` cu o singura cerere. Am profilat separat `docdex_search` cu `DOCDEX_SEARCH_TIMINGS=1` pe cele 16 formulari naturale. Media etapei `lexical_candidates` a scazut de la 164 la 67 ms. Castigul este concentrat pe descrieri. Pe trace-uri incomplete p95 a crescut de la 81 la 90 ms intr-un esantion de doar 12 apeluri.

Am ajustat algoritmul pe aceste exemple, asa ca le folosim ca teste de regresie. T16 evalueaza separat succesul si costul pentru agent.

### C4 release si Tokio

**Decizie.** Pastram valoarea implicita `off`. Modul `focused` ramane experimental. In release a recuperat noua tinte in Top 10 pe Docdex, dar pe Tokio a pierdut doua si a recuperat una. Urmatorul pas este sa verificam declaratiile de tip pentru cererile cu un singur termen util si sa reducem rezultatele pentru intrebari fara raspuns.

[Raport pe clase si schimbari de rang](evidence/c4-release.json) · [Intrebarile Tokio](evidence/c4-tokio.json) · [Protocol](../../scripts/evaluation/README.md#release-comparison-on-docdex-and-tokio)

Am compilat `b45f8fa` pe Windows cu `cargo build --offline --locked --release --bin docdexd`. Am folosit acelasi executabil pentru `on` si apoi `focused`, cu indexuri temporare separate, aceleasi cai indexate in fiecare pereche, web si memorie oprite. Am masurat cate trei repetari in aceeasi ordine pseudoaleatoare. Cele 1.032 de raspunsuri acopera 144 de cereri Docdex si 28 Tokio in ambele moduri. Listele si scorurile au fost stabile intre repetari.

| Cereri | Top 1 on / focused | Top 10 on / focused | p50 on / focused (ms) | p95 on / focused (ms) |
|---|---:|---:|---:|---:|
| Docdex · 16 naturale | 5 / 11 | 12 / 16 | 23,7 / 39,5 | 36,1 / 62,4 |
| Docdex · 140 cu tinta | 106 / 122 | 127 / 136 | — | — |
| Tokio · 16 naturale | 8 / 10 | 15 / 15 | 23,9 / 28,1 | 33,0 / 47,8 |
| Tokio · 4 cu un singur termen util | 0 / 2 | 3 / 2 | 25,4 / 42,3 | 134,2 / 55,4 |
| Tokio · 4 simboluri si cai | 3 / 3 | 3 / 3 | 19,3 / 18,6 | 26,1 / 27,4 |
| Tokio · 24 cu tinta | 11 / 15 | 21 / 20 | — | — |

Timpii includ apelul local MCP si exclud indexarea. Pe toate cererile, inclusiv controalele negative, p95 a crescut de la 31,2 la 48,8 ms pe Docdex si de la 32,8 la 51,5 ms pe Tokio. Pentru grupele mici p95 reprezinta maximul din 12 apeluri. Ordinea fixa a modurilor si cache-urile sistemului limiteaza interpretarea diferentelor mici.

**Docdex.** Pe copia `4d00743` cu 717 cai indexate, toate cele 432 de liste `focused` coincid cu [rularea dev optimizata](evidence/c4-performance.json), inclusiv ID-urile, ordinea, caile si scorurile. Fata de `on`, am recuperat patru tinte pe cereri naturale si cinci pe descrieri generate. Nu am pierdut tinte din Top 10. Cele doua scaderi de rang din comparatia precedenta se reproduc. Caile si trace-urile complete raman fiecare la 30/30 pe primul loc.

**Tokio.** Am verificat arhiva sursa 1.50.0 din cache-ul Cargo fata de suma din `Cargo.lock`. Am indexat 544 de cai. Am stabilit cererile in engleza si cate un fisier tinta inainte de prima cautare. Cererile sunt scrise pentru evaluare. Nu avem inca validare pe cereri reale de la utilizatori. De acum folosim aceste exemple pentru regresie.

- La cererile naturale, ambele moduri rateaza cazul 15 despre diferenta dintre anulare si panica la `JoinError`. Cazurile 3, 10 si 16 coboara in clasament, dar raman in Top 10.
- La cererile cu un singur termen util, `barrier` si `notify` ies din Top 10 de pe locurile 2 si 10. Prima cerere mai primeste sapte rezultate, a doua niciunul. `mutex` intra pe primul loc, iar `sleep` urca de pe 6 pe 1.
- [Focus::names_declaration](../../src/index/focus.rs) compara numele declarat cu ultimul cuvant convertit la litere mici. In lipsa unui al doilea termen apropiat, `pub struct Barrier` si `pub struct Notify` nu trec aceasta verificare. Celelalte doua fisiere declara si functiile `mutex` si `sleep`. Verificam o potrivire a numelui complet fara distinctie intre majuscule si minuscule inainte de a modifica regula.
- Cele patru cautari exacte au liste identice intre moduri. Ambele rateaza fisierul de implementare pentru `TcpListener`. Acest caz necesita analiza separata a candidatilor pentru simboluri.

**Controale negative.** Pe Docdex, numarul cererilor cu rezultate nedorite scade de la 4/4 la 0/4. Pe Tokio scade de la 4/4 la 2/4. Intrebarile despre carduri de plata si resetarea parolei primesc inca 10 si respectiv 8 rezultate. Am repetat ambele masuratori dupa corectiile de mai jos.

### C4 declaratii si potriviri accidentale

[Masuratori release](evidence/c4-focused.json) · [Referinta precedenta](evidence/c4-release.json) · [Protocol](../../scripts/evaluation/README.md#release-comparison-on-docdex-and-tokio)

Am repetat cele 172 de cazuri pe Windows cu modificarile din [focus.rs](../../src/index/focus.rs) peste `b702558`, inainte de commit. Raportul identifica executabilul prin SHA-256. Am verificat aceleasi cai indexate, trei repetari, limita de zece rezultate si perechile de ID-uri pe Docdex si Tokio. Cele 516 liste `on` coincid cu rularea anterioara, inclusiv ordinea si scorurile. In tabel comparam cele doua versiuni `focused`.

| Cazuri | Top 1 anterior / nou | Top 10 anterior / nou | p50 anterior / nou (ms) | p95 anterior / nou (ms) |
|---|---:|---:|---:|---:|
| Docdex · 16 naturale | 11 / 11 | 16 / 16 | 39,5 / 37,6 | 62,4 / 61,7 |
| Tokio · 16 naturale | 10 / 10 | 15 / 15 | 28,1 / 31,5 | 47,8 / 58,7 |
| Tokio · 4 cu un termen util | 2 / 3 | 2 / 4 | 42,3 / 42,5 | 55,4 / 57,5 |

**Declaratii.** Comparam numele intreg fara distinctie intre majuscule si minuscule. Pastram bonusul pentru scrierea exacta a numelui sau a radacinii confirmate de alt termen. Prima varianta acorda bonusul si pentru diferente de majuscule, ceea ce cobora tintele pentru buget si `mutex` de pe 1 pe 2. In varianta finala ambele raman pe 1. `Barrier` revine pe 2, iar `Notify` pe 1.

**Controale negative.** Pentru cel putin patru termeni distincti, doua cuvinte apropiate in fisier trebuie sa fie vecine si in cerere daca lipseste un al treilea termen si nu avem o declaratie potrivita. Cuvintele `runtime` si `number` sau `send` si `reset` nu mai sunt suficiente in exemplele despre plati si parole. Pe cele doua proiecte, controalele cu rezultate nedorite scad de la 2/8 la 0/8.

**Ranguri si cost.** Pe Docdex pastram 136/140 tinte in Top 10. Cautarea istoricului comenzilor urca de pe 3 pe 2. Pe Tokio trecem de la 20/24 la 22/24. Nicio tinta anterioara nu iese din Top 10. Normalizarea pluralelor in `-sses` permite potrivirea `addresses` cu `address`. Cererea pentru `lookup_host.rs` coboara de pe 6 pe 9. Cele patru cautari exacte Tokio pastreaza aceleasi liste, dar unul dintre cele 12 apeluri dureaza 146 ms, fata de cel mult 26 ms pentru celelalte. Timpii provin din rularea fiecarui build separat.

**Cereri noi.** Am fixat [16 exemple suplimentare pe Tokio](evidence/c4-followup.json) dupa modificarea regulilor initiale, inainte de a masura aceste cereri. Am verificat trei repetari cu aceeasi arhiva si aceleasi cai indexate. Am comparat `on` din noul build, `focused` anterior si `focused` revizuit. Au fost 144 de apeluri suplimentare. Am masurat doar calitatea pe acest set deoarece alte teste rulau simultan.

| Indicator | On | Focused anterior | Focused revizuit |
|---|---:|---:|---:|
| Top 1 | 7/12 | 9/12 | 11/12 |
| Top 10 | 9/12 | 10/12 | 12/12 |
| Controale negative cu rezultate | 4/4 | 4/4 | 3/4 |

Cererile pentru `Instant` si `Runtime` ajung pe primul loc. Intrebarea despre calendar ramane fara rezultate, insa cele despre facturi, salarii si catalog primesc inca 4, 10 si 10 rezultate. Aceste cereri au fost formulate pentru evaluare. Nu avem inca cereri colectate de la utilizatori.

### C4 acoperirea termenilor

**Rezultat.** In modul experimental `focused`, cererile Tokio despre facturi, salarii si catalog nu mai primesc rezultate. Fisierul `src/net/lookup_host.rs` urca de pe locul 9 pe 3, peste locul 6 din prima comparatie release. Niciunul dintre cele 12 controale negative de pe cele doua proiecte nu mai primeste rezultate. Nicio tinta gasita anterior nu iese din Top 10 si nicio tinta de pe primul loc nu il pierde.

[Raport release](evidence/c4-coverage.json) · [Rularea precedenta](evidence/c4-focused.json) · [Setul suplimentar](evidence/c4-followup.json) · [Protocol](../../scripts/evaluation/README.md#release-comparison-on-docdex-and-tokio)

| Cerere Tokio | Focused anterior | Focused curent |
|---|---:|---:|
| Fisiere de facturi | 4 rezultate | 0 rezultate |
| Notificari salariale | 10 rezultate | 0 rezultate |
| Incarcarea catalogului | 10 rezultate | 0 rezultate |
| Rezolvarea adreselor | locul 9 | locul 3 |
| Limita de cititori pentru un lock | locul 5 | locul 3 |

**Cauza si remediere.** Nume generale precum `File`, doi termeni comuni sau un al treilea termen aflat la sute de pozitii puteau sustine o potrivire. Pentru o descriere cu cel putin patru termeni distincti, [regula noua](../../src/index/focus.rs) cere una dintre urmatoarele dovezi.

- Trei termeni distincti la maximum 32 de pozitii intre primul si ultimul.
- Doi termeni consecutivi ai cererii, in aceeasi ordine, uniti in cod sau in cale prin camelCase sau un singur underscore.
- Cel putin patru termeni distincti in fisier si cale, dintre care doi la maximum 32 de pozitii.

Pentru trei termeni distincti ramane regula anterioara, inclusiv potrivirea unei singure declaratii. Pentru rezolvarea adreselor, `host`, `socket` si `address` apar la cel mult cinci pozitii in fisierul tinta. Mai multe fisiere care mentioneaza doar socketuri si adrese nu mai trec filtrul.

**Verificare.** Am compilat in release pe Windows peste `b231a7e`, cu modificarile locale incluse inainte de commit. Raportul identifica executabilul prin SHA-256. Am rulat 188 de cazuri in doua moduri, de trei ori, cu 1.128 de raspunsuri. Cele 516 liste `on` din setul initial de 172 de cazuri coincid cu referinta, inclusiv ordinea si scorurile. Optiunea `--check-followup` verifica locurile 1–6 pentru rezolvarea adreselor, toate cele 12 tinte suplimentare in Top 10 si cele patru controale suplimentare fara rezultate.

| Set | Top 1 anterior / nou | Top 10 anterior / nou | p50 anterior / nou (ms) | p95 anterior / nou (ms) |
|---|---:|---:|---:|---:|
| Docdex · 144 cereri, 140 cu tinta | 122 / 122 | 136 / 136 | 21,5 / 21,4 | 48,2 / 54,6 |
| Tokio · 28 cereri, 24 cu tinta | 16 / 16 | 22 / 22 | 32,6 / 37,0 | 58,7 / 52,0 |
| Tokio · 16 suplimentare, 12 cu tinta | 11 / 11 | 12 / 12 | — | — |

Timpii compara rulari separate ale modului `focused`. Pentru setul suplimentar nu avem o referinta de latenta izolata. Pe Docdex, cererea despre CSV coboara de pe locul 4 pe 5. Pe acelasi index, `src/index/table.rs` pastreaza scorul 27,48. Dupa extinderea listei de candidati, `src/index/mod.rs` si `src/symbols.rs` intra inaintea tintei, iar `scripts/evaluation/test_eval.py` iese din lista.

**Decizie.** Pastram valoarea implicita `off`. Verificam separat efectul completarii listei de candidati, latenta si cazurile `JoinError` si `TcpListener`. Aceste exemple sunt teste de regresie. Pentru activarea generala avem nevoie de intrebari noi, inclusiv cereri reale de la utilizatori.

### C4 latenta si CSV

[Raport release si comparatie alternata](evidence/c4-latency.json) · [Referinta](evidence/c4-coverage.json) · [Protocol](../../scripts/evaluation/README.md#release-comparison-on-docdex-and-tokio)

**Rezultat.** Pentru cererea despre citirea randurilor CSV cu retur de car, `src/index/table.rs` urca de pe locul 5 pe 3. In [modul experimental](../../src/index/focus.rs), un acronim scris cu majuscule in cerere primeste un singur bonus daca in cod apare ca nume de modul urmat de un tip, de exemplu `csv::Reader`. Regula este lexicala si se aplica dupa filtrul de relevanta. Poate recunoaste exemplul si intr-un comentariu.

**Completarea paginii.** [Cautarea](../../src/index/mod.rs) foloseste acelasi instantaneu Tantivy pentru ambele treceri in modul `focused`. Daca nici fereastra initiala, nici pagina ordonata nu au taiat rezultate, cautarea se opreste. Altfel, a doua trecere sare peste documentele deja respinse pentru suport insuficient. Adresele si numarul de octeti raman locale cererii. Rezultatele eligibile trec din nou prin verificarile de acces si continut.

**Precizie.** Am comparat executabilul release construit pe Windows peste `bfd9853`, cu modificarile locale incluse, cu referinta identificata prin SHA-256. Dupa trei repetari in fiecare mod, toate cele 564 de pagini `on` coincid cu referinta, inclusiv scorurile. In `focused`, nicio tinta nu pierde pozitii, `lookup_host.rs` ramane pe locul 3 si toate cele 12 controale negative raman goale. In afara de CSV, se schimba scorurile pentru doua cereri TCP. Ambele tinte raman pe primul loc si aceleasi fisiere formeaza Top 10. Pentru reunirea jumatatilor unui flux TCP se schimba ordinea locurilor 4–7.

| Set in modul `focused` | Top 1 / Top 10, neschimbate | p50 anterior / nou (ms) | p95 anterior / nou (ms) |
|---|---:|---:|---:|
| Docdex · 140 de tinte | 122 / 136 | 21,36 / 22,13 | 54,61 / 43,31 |
| Tokio · 24 de tinte | 16 / 22 | 36,98 / 31,95 | 52,03 / 46,26 |
| Tokio suplimentar · 12 tinte | 11 / 12 | 37,01 / 29,66 | 54,87 / 44,00 |

Timpii din tabel includ si cele patru controale negative din fiecare set si provin din rulari separate. Mediana Docdex creste cu 0,77 ms. Pentru cele 16 descrieri Docdex, mediana scade de la 39,12 la 35,84 ms.

**Comparatie alternata pe Tokio.** Am pornit doua servere locale cu stari separate si aceleasi fisiere indexate. Dupa o trecere de incalzire pentru fiecare executabil, am amestecat cele 44 de cereri cu `Random(42)` in fiecare dintre cele opt runde. Am rulat fiecare cerere consecutiv pe ambele versiuni si am inversat ordinea versiunilor la fiecare runda. Din 352 de masuratori pe versiune, p50 scade de la 36,38 la 32,09 ms (11,8%), iar p95 de la 53,85 la 47,27 ms (12,2%). Intr-o trecere separata cu timpi pe faze, numarul completarilor scade de la 31 la 28, iar timpul mediu pentru evaluarea candidatilor de la 23,23 la 17,90 ms pe cerere.

**Decizie.** Pastram valoarea implicita `off`. Optiunea `--check-followup` verifica acum si locurile 1–4 pentru CSV si toate controalele negative. Urmeaza cazurile `JoinError` si `TcpListener` si verificarea pe cereri noi.

### C4 declaratii de tip

[Raport release](evidence/c4-tokio-identifiers.json) · [Referinta](evidence/c4-latency.json) · [Protocol](../../scripts/evaluation/README.md#release-comparison-on-docdex-and-tokio)

**Rezultat.** In modul `focused`, intrebarea despre diferenta dintre panica si anularea unei sarcini returneaza prima data `src/runtime/task/error.rs`. Cautarea exacta `TcpListener` returneaza `src/net/tcp/listener.rs` pe primul loc. Am verificat ambele cazuri si cautarea exacta `JoinError` la limite de 1, 3, 10 si 40 de rezultate. Optiunea `--check-followup` cere acum primul loc pentru ambele cazuri initiale la limita 10.

**Cauza.** Intrebarea contine cuvintele `error` si `panic`, deci primeste intentia `error` si ocoleste ordonarea descrierilor. Fisierul cu declaratia `JoinError` era pe locul 11. Pentru `TcpListener`, mai multe teste care folosesc tipul depaseau declaratia, aflata pe locul 17 in ordinea lexicala. La limita 10, ambele fisiere ieseau din lista inainte de etapa structurala.

**Modificare.** [Analiza cererii](../../src/index/focus.rs) recunoaste identificatori cu initiala mare si perechi de cuvinte alaturate precum `join error` in intrebari simple care se termina cu `?`. [Cautarea](../../src/index/mod.rs) acorda un bonus egal cu cel mai mare scor BM25 din lista, o singura data pe document de cod care declara numele exact. Pentru aceste cautari, chiar si la limite mici, fereastra permite cel putin 40 de candidati. Semnalul `lexical_type_declaration` descrie o potrivire de text la inceput de linie. Poate recunoaste si exemple din comentarii pe mai multe linii. Regula se aplica exclusiv in `focused`, pe index necriptat si cerere fara rescriere.

**Verificare.** Am comparat executabilul release pentru Windows construit peste `7ece7d4` cu modificarile locale incluse si executabilul anterior, ambele identificate prin SHA-256. In trei repetari, toate cele 564 de pagini `on` coincid cu referinta. In `focused`, nicio tinta nu pierde pozitii, CSV si `lookup_host.rs` raman pe locul 3, iar toate cele 12 controale negative raman goale. Pe Docdex se schimba cinci pagini de simboluri. Trei tinte urca pe primul loc, dintre care una lipsea din Top 10.

| Set in modul `focused` | Top 1 anterior / nou | Top 10 anterior / nou | p50 anterior / nou (ms) | p95 anterior / nou (ms) |
|---|---:|---:|---:|---:|
| Docdex · 140 de tinte | 122 / 125 | 136 / 137 | 22,13 / 20,91 | 43,31 / 46,83 |
| Tokio · 24 de tinte | 16 / 18 | 22 / 24 | 31,95 / 30,77 | 46,26 / 45,99 |
| Tokio suplimentar · 12 tinte | 11 / 11 | 12 / 12 | 29,66 / 29,49 | 44,00 / 42,11 |

Timpii includ cele patru controale negative din fiecare set si provin din rulari separate. Pe Docdex, p95 creste cu 3,53 ms. In [comparatia alternata](#c4-latenta-si-csv) pe cele 44 de cereri Tokio, cu 352 de masuratori pe versiune, p50 trece de la 31,39 la 31,32 ms si p95 de la 45,58 la 45,41 ms.

**Decizie.** Pastram valoarea implicita `off`. Cele trei tinte Docdex ramase in afara Top 10 provin din descrieri generate. Urmeaza verificarea pe cereri noi de la utilizatori si analiza acestor descrieri.

### C4 descrieri si cereri noi

[Raport release](evidence/c4-descriptions.json) · [Referinta](evidence/c4-tokio-identifiers.json) · [Cereri noi](evidence/c4-unseen.json) · [Protocol](../../scripts/evaluation/README.md#release-comparison-on-docdex-and-tokio)

**Rezultat.** Cele trei descrieri initiale ratate ajung pe primul loc in `focused`. Pe copia Docdex `4d00743`, `metadata after first` duce la `metadataAfterFirst`, `via dirname` la `viaDirname`, iar `c2 llmcontract tests` la `C2LLMContractTests`. In al doilea caz, declaratia este intr-un exemplu JavaScript dintr-un test Rust. Evaluarea masoara gasirea fisierului, fara sa confirme ca simbolul este o declaratie Rust.

**Cauza si remediere.** Cuvintele separate nu gaseau identificatorul nici la limita de 100 de rezultate. Scrierea fara spatii gasea de fiecare data tinta pe primul loc. [Cautarea](../../src/index/mod.rs) verifica acum cel mult 16 candidati pentru termenul reunit in acelasi index. [Analiza declaratiei](../../src/index/focus.rs) cere ca numele complet sa reproduca toate cuvintele in ordine, cu separare la trecerea de la litera mica sau cifra la majuscula. [Filtrul de relevanta](../../src/orchestrator/web.rs) verifica si cuvintele din linia declaratiei marcata cu `compact_declaration_match`. Se pastreaza textul original si numarul liniei.

Regula este limitata la expresii simple de 2–10 cuvinte ASCII, in modul experimental `focused`, pe index necriptat. Sunt excluse interogarile rescrise, operatorii expliciti si declaratiile care depasesc bugetul fragmentului. Ramane o euristica lexicala.

**Validare.** Am folosit doua executabile release Windows identificate prin SHA-256. Referinta corespunde commitului `2e5f3e9`, iar candidatul include modificarile locale peste acel commit. Am fixat separat 50 de cereri inaintea modificarii. Primele 30 sunt descrieri generate din alte fisiere, urmatoarele 20 sunt exemple scrise pentru aceasta evaluare. Nicio cerere nu repeta textul uneia din setul initial. Nu avem aici trafic real de la utilizatori.

| Set in modul `focused` | Tinte | Top 1 anterior / nou | Top 10 anterior / nou |
|---|---:|---:|---:|
| Docdex initial | 140 | 125 / 129 | 137 / 140 |
| Tokio, ambele seturi | 36 | 29 / 29 | 36 / 36 |
| Descrieri generate noi | 30 | 16 / 19 | 22 / 25 |
| Expresii scurte noi | 8 | 1 / 8 | 1 / 8 |
| Intrebari naturale noi | 8 | 5 / 5 | 5 / 5 |

Pe noul set, Top 10 creste de la 28 la 38 din 46 de tinte. Nicio tinta nu pierde pozitii. Toate cele 16 controale negative raman goale. Cele trei repetari in fiecare mod confirma rezultate stabile pe 238 de cereri. Toate cele 564 de pagini `on` din setul initial coincid cu referinta. Tokio pastreaza si toate paginile `focused`. Optiunea `--check-followup` cere ca toate cele 30 de descrieri Docdex initiale sa ramana in Top 10.

**Latenta.** Am repetat [comparatia alternata](#c4-latenta-si-csv) cu opt runde pe fiecare proiect, dupa incalzire. Pe cele 194 de cereri Docdex, cu 1.552 de masuratori pe versiune, p50 trece de la 22,35 la 22,32 ms si p95 de la 48,00 la 50,37 ms. Separat, p95 pe cele 50 de cereri noi creste de la 66,25 la 71,31 ms. Pe cele 44 de cereri Tokio, p50 trece de la 32,71 la 32,85 ms si p95 de la 49,17 la 49,96 ms.

**Ce ramane.** Pastram valoarea implicita `off`. Cele opt ratari noi existau si in versiunea anterioara. Cinci vizeaza `run_graph`, `embedding_for`, `parse_report`, `CONVERSATION_SCHEMA_VERSION` si `run_single`. Celelalte trei intrebari privesc delimitatorul TSV, identificarea radacinii locale la instalare si calculul amprentei proiectului. Acest set devine referinta pentru regresii. Urmeaza verificarea pe cereri noi de la utilizatori si investigarea costului la p95.

### C4 acoperire si p95

[Raport release](evidence/c4-coverage-p95.json) · [Referinta](evidence/c4-descriptions.json) · [Protocol](../../scripts/evaluation/README.md#release-comparison-on-docdex-and-tokio)

**Rezultat.** In `focused`, toate cele opt ratari de mai sus ajung pe primul loc. Nicio tinta nu pierde pozitii. Pe Docdex, Top 1 creste de la 129 la 133 din 140 pe setul initial si de la 32 la 45 din 46 pe cel suplimentar. Pe Tokio raman 29 din 36 pe primul loc, cu aceleasi pagini de rezultate. Toate cele 222 de tinte sunt in Top 10. Toate cele 16 controale negative raman goale. Cele 714 pagini din modul `on` coincid cu referinta la trei repetari. Verificarea `--check-followup` cere acum acoperire completa pentru fiecare cerere.

**Modificari.** [Selectia candidatilor](../../src/index/mod.rs) cauta atat termenul reunit, cat si cuvintele consecutive din corpul indexat. Pentru a promova o declaratie, [analiza lexicala](../../src/index/focus.rs) verifica numele complet, inclusiv limitele marcate prin underscore. Pentru intrebari scurte poate cauta si prima pereche de termeni daca ambele cuvinte isi pastreaza forma. Pentru cele mai lungi verifica o pereche cu acronim si o posibila declaratie formata din ultimele patru cuvinte semnificative. In cazul TSV, functia numita in intrebare si literalul din apropiere sustin impreuna rezultatul.

Pe index necriptat, pentru cel putin 16 candidati, `focused` poate distribui evaluarea pe cel mult patru fire partajate intre proiecte. Reunirea rezultatelor respecta ordinea initiala. Verificarile de eligibilitate si de actualitate a continutului raman active.

| Cereri in modul `focused` | Masuratori pe versiune | p50 anterior / nou (ms) | p95 anterior / nou (ms) |
|---|---:|---:|---:|
| Docdex initial | 5.760 | 21,58 / 19,79 | 50,40 / 41,87 |
| Docdex suplimentar | 2.000 | 28,14 / 22,43 | 71,64 / 63,73 |
| Docdex total | 7.760 | 23,02 / 20,42 | 52,96 / 44,09 |
| Tokio total | 1.760 | 34,23 / 24,03 | 54,73 / 48,05 |

**Masurare.** Am comparat executabilele release Windows pentru `8d29536` si modificarile locale peste acel commit, pe Docdex `4d00743` si Tokio 1.50.0. Fiecare bloc a inceput cu o incalzire. Am amestecat cererile si am alternat ordinea executabilelor de la o runda la alta. In primele opt runde, p95 pe Tokio a crescut de la 66,01 la 77,43 ms. Am extins ambele comparatii cu 32 de runde. Tabelul foloseste toate observatiile din cele 40 de runde, inclusiv varfurile. Raportul pastreaza separat rezultatele celor doua blocuri si timpii din rularile independente de precizie. Variatia intre rulari ramane vizibila.

**Verificare suplimentara.** Dupa implementare am extras urmatoarele 30 de descrieri din generatorul determinist, pozitiile 61–90 pentru acest tip de cerere. Am verificat ca sunt distincte de cele 194 de cereri Docdex. In trei repetari, Top 10 creste de la 26 la 30 din 30, iar Top 1 de la 22 la 30. Aceste cereri sunt separate de comparatia alternata.

**Apeluri individuale.** Tabelul si rezultatele C4 folosesc `docdex_batch_search`, cate o cerere pe apel. Am verificat separat aceleasi 194 de cereri Docdex prin `docdex_search`, cu `repo_only=true` si limita 10. Cele opt tinte ajung si aici pe primul loc. Top 10 creste de la 174 la 182 din 186, fara pierderi de pozitie sau rezultate la cele opt controale negative. Patru ratari anterioare persista doar pe acest traseu. Urmeaza analiza filtrului de relevanta pentru `reuse snippets from the search index`, `panic in prune_stale_artifacts`, `withRepoGate` si `simple_thread_preserves_all_source_records`.

**Decizie.** Valoarea implicita ramane `off`. Inainte de extindere mai trebuie verificate cererile reale si cautarile simultane.

### C4 cautare individuala

[Raport release](evidence/c4-direct.json) · [Referinta](evidence/c4-coverage-p95.json) · [Protocol](../../scripts/evaluation/README.md#release-comparison-on-docdex-and-tokio)

**Rezultat.** Pe aceleasi 194 de cereri Docdex, `docdex_search` in modul `focused` ajunge la 186 din 186 in Top 10 si 178 pe primul loc. Doar cele patru liste de rezultate de mai jos isi schimba componenta. Nicio tinta nu pierde pozitii. Pe Tokio raman 36 din 36 in Top 10, dintre care 29 pe primul loc. Toate cele 16 controale negative raman goale. Cele 30 de descrieri suplimentare Docdex isi pastreaza primul loc in trei repetari.

| Cerere recuperata | Pozitie | Ce vede acum filtrul |
|---|---:|---|
| `reuse snippets from the search index` | 1 | Termenul `reuse` si componenta `snippets` din `query_snippets` in acelasi fragment de cod |
| `panic in prune_stale_artifacts` | 2 | Declaratia functiei din `src/mswarm_telemetry.rs` |
| `withRepoGate` | 1 | Declaratia exportata din `src/mcp/tools/handler.ts` |
| `simple_thread_preserves_all_source_records` | 1 | Declaratia testului din `src/conversations/session/tests.rs` |

**Mecanism.** Toate cele patru fisiere erau deja in primele doua rezultate inainte de filtrarea relevantei. Pentru identificatori expliciti si diagnostice scurte, [indexul](../../src/index/focus.rs) poate selecta linia declaratiei complete din codul verificat. [Filtrul local](../../src/orchestrator/web.rs) poate lua in calcul un singur termen generic dintr-un identificator compus cu underscore daca fragmentul de cod verificat contine si un termen specific. Pragurile raman aceleasi. Filtrul refoloseste calculul suprapunerii pentru decizia de relevanta.

**Verificare.** Optiunea `--check-followup` verifica acum si apelurile individuale Docdex cu limita 10 si `repo_only=true`. La comparatia batch cu `a46b4bf`, toate cele 1.428 de pagini au aceleasi documente, ordine si scoruri in modurile `on` si `focused`. Fragmentele se pot schimba chiar daca ordinea ramane identica.

| Proiect si apel | Apeluri pe versiune | p50 anterior / nou (ms) | p95 anterior / nou (ms) |
|---|---:|---:|---:|
| Docdex individual | 7.760 | 23,008 / 22,981 | 42,685 / 41,629 |
| Docdex batch | 7.760 | 18,233 / 18,154 | 34,877 / 35,161 |
| Tokio individual | 3.520 | 24,761 / 24,920 | 36,418 / 36,427 |
| Tokio batch | 3.520 | 20,578 / 20,403 | 34,097 / 34,482 |

Am alternat executabilele release Windows dupa incalzire, cu aceleasi cereri in ordine amestecata, cate o cerere pe apel. Am rulat 40 de runde pe fiecare proiect. Pe Tokio am repetat inca 40 cu ordinea pornirii proceselor inversata si am inclus ambele serii. Intervalele de 95% pentru diferenta p95, estimate prin 2.000 de reesantionari ale rundelor pereche, includ zero pentru toate cele patru comparatii. Masuratorile nu stabilesc o schimbare sistematica a latentei. Ramane de verificat comportamentul sub sarcina concurenta si pe trafic real.

### C4 trafic MCP si concurenta

[Raport agregat](evidence/c4-concurrency.json) · [Protocol](../../scripts/evaluation/README.md#concurrent-c4-replay) · [Referinta release](evidence/c4-direct.json)

**Esantion.** Am extras 310 cautari distincte din cererile MCP inregistrate local pentru Docdex inainte de 27 decembrie 2026 UTC. Istoricul include activitatea agentilor si nu permite identificarea sigura a autorului. Am exclus cererile web si diff, am pastrat texte ASCII simple de 3–150 de caractere fara siruri lungi de cifre sau litere si am eliminat duplicatele exacte. Nicio cerere nu coincide textual cu cele 194 de controale Docdex. Nu publicam cautarile, fragmentele sau caile tinta din istoric.

**Relevanta.** Inainte de rulare am stabilit cate o tinta pentru 114 cereri, in total 56 de fisiere distincte. Pentru 93 de cereri am cerut ca identificatorii compusi sa indice prin declaratii un singur fisier sursa din copia fixata. Am ales manual fisierele pentru alte 21 de descrieri. Masuram cat de des apare fisierul ales pe primul loc sau in primele zece rezultate. Pot exista si alte raspunsuri utile. Celelalte 196 de cereri contribuie doar la latenta si stabilitate. Nu avem verdicte umane pentru toate rezultatele sau exemple negative confirmate din istoric.

| Cereri cu tinta | N | Top 1 off / focused | Top 10 off / focused |
|---|---:|---:|---:|
| Identificator | 62 | 31 / 38 | 58 / 62 |
| Mai multi termeni | 31 | 10 / 10 | 28 / 28 |
| Descriere | 21 | 3 / 7 | 11 / 12 |
| Total istoric | 114 | 44 / 55 | 97 / 102 |
| Regresie Docdex | 186 | 74 / 178 | 130 / 186 |
| Regresie Tokio | 36 | 16 / 29 | 25 / 36 |

Pe istoric, `focused` recupereaza sase tinte si pierde una fata de `off`. Rata Top 10 creste de la 85,1% la 89,5%. Pe controale, `focused` pastreaza toate cele 222 de tinte si lasa goale cele 16 cautari negative. In `off`, una din opt cautari negative Docdex si sase din opt pe Tokio intorc rezultate.

**Sarcina.** Am folosit executabilul release Windows din verificarea anterioara, copia Docdex `4d00743` si arhiva Tokio 1.50.0 verificata prin SHA-256. Am refacut indexul pentru fiecare mod si am verificat amprentele listelor de fisiere. Am standardizat apelurile `docdex_search` la limita 10 si `repo_only=true`. Dupa incalzire am rulat trei repetari cu ordine amestecata la fiecare nivel de concurenta. Fiecare client MCP are stare proprie. In toate grupurile complete de 4 si 8 clienti, apelurile s-au suprapus in timp. Toate cele 9.864 de apeluri cronometrate au reprodus documentele, ordinea, scorurile, liniile si fragmentele observate serial in modul respectiv.

| Esantion | Clienti | Apeluri pe mod | p50 off / focused (ms) | p95 off / focused (ms) | Cereri/s off / focused |
|---|---:|---:|---:|---:|---:|
| Istoric | 1 | 930 | 39,8 / 45,0 | 136,4 / 174,2 | 18,30 / 15,22 |
| Istoric | 4 | 930 | 115,3 / 136,1 | 379,7 / 414,4 | 17,88 / 17,85 |
| Istoric | 8 | 930 | 187,5 / 225,8 | 702,3 / 721,3 | 17,58 / 18,76 |
| Docdex | 1 | 582 | 41,9 / 37,7 | 102,3 / 119,1 | 19,69 / 19,62 |
| Docdex | 4 | 582 | 159,8 / 160,2 | 298,5 / 616,8 | 20,46 / 15,44 |
| Docdex | 8 | 582 | 309,5 / 312,9 | 639,8 / 795,9 | 20,76 / 18,49 |
| Tokio | 1 | 132 | 55,5 / 60,4 | 175,4 / 134,2 | 14,63 / 13,98 |
| Tokio | 4 | 132 | 98,5 / 106,6 | 197,2 / 217,5 | 25,13 / 27,18 |
| Tokio | 8 | 132 | 173,4 / 154,7 | 348,1 / 214,7 | 26,26 / 38,98 |

Latenta include transportul local si decodarea raspunsului. Debitul include asteptarea ultimului raspuns din fiecare grup. Primele masuratori ruleaza intai `off`, apoi `focused`. Momentele de sosire si frecventele din trafic nu se pastreaza. Evita compararea directa cu seriile de pe alte masini sau din alte sesiuni.

**Reverificare.** Am pornit doua instante in ordine inversa, am alternat modurile dupa fiecare grup de 310 cautari si am folosit trei ordini noi. Cele 5.580 de apeluri cronometrate suplimentare au pastrat rezultatele seriale. Pe cele 114 tinte, `focused` castiga 11 locuri intai fara sa piarda vreunul. MRR@10 creste de la 0,5660 la 0,6376. Am atribuit zero fiecarei tinte absente din primele zece rezultate.

| Clienti | p95 off / focused (ms) | Min–max p95 pe runda, off (ms) | Min–max p95 pe runda, focused (ms) |
|---|---:|---:|---:|
| 1 | 148,2 / 139,9 | 80,0–203,0 | 100,9–161,8 |
| 4 | 287,2 / 254,2 | 252,0–341,7 | 211,4–264,8 |
| 8 | 710,2 / 633,1 | 535,7–772,7 | 461,4–890,9 |

Pe istoric, diferenta p95 dintre moduri isi schimba semnul intre cele doua serii la toate nivelurile. Trei runde pe serie nu stabilesc un avantaj de viteza. In ambele serii p95 creste puternic la opt clienti, fara o crestere proportionala a debitului.

**Cele 12 ratari.** Am verificat separat noua descrieri si trei cautari cu mai multi termeni. Trei tinte apar la limita 40 pe locurile 12, 18 si 33. Alte patru apar in Top 10 pe ruta batch, pe locurile 2–5. Pentru acestea merita verificata filtrarea fragmentelor pe ruta individuala. Cinci lipsesc la ambele verificari. Intre ele este singura descriere care pierde o tinta din Top 10 fata de `off`, unde fisierul era pe locul 5.

**Decizie.** Pastram `off` implicit. Verificam relevanta tintelor cu utilizatori, incepand cu pierderea de pe locul 5, si adaugam cazuri negative reale confirmate. Pentru latenta, masuram separat timpul de asteptare si executia cautarii pe o masina cu sarcina controlata inainte de a modifica paralelismul.

**Actualizare la `d1f6216`.** [Raportul public](evidence/c4-history.json) compara doua versiuni `focused` pe aceleasi cereri. Dupa modificari, ruta individuala recupereaza toate cele noua descrieri si trei cautari cu mai multi termeni. Rezultatul Top 10 trece de la 102 la 114 din 114. Cele 196 de cereri neetichetate raman in afara calculului. Raportul agregat nu dovedeste rangurile istorice pe ruta batch.

| Clienti | p95 in blocuri, inainte → dupa (ms) | p95 in valuri pereche, inainte → dupa (ms) |
|---:|---:|---:|
| 1 | 134,5 → 155,1 | 79,2 → 41,8 |
| 4 | 506,0 → 467,7 | 444,9 → 67,0 |
| 8 | 772,8 → 1.192,6 | 870,7 → 96,1 |

[Validarea offline](../../scripts/evaluation/validate_c4.py) verifica acoperirea si cele 27.980 de apeluri cronometrate. La unul si opt clienti, metodele indica evolutii opuse. Repetam blocurile sub sarcina controlata si verificam cazuri negative reale inainte de o schimbare a modului implicit.

### C4 sub sarcina sustinuta

Am repetat comparatia celor doua executabile release Windows `focused` din
[raportul anterior](evidence/c4-history.json). Am folosit aceleasi versiuni ale
proiectelor si aceleasi etichete. Fiecare client a trimis urmatoarea cerere
dupa verificarea raspunsului, fara sa astepte ceilalti clienti. Dupa incalzire,
am cronometrat 25.948 de apeluri `docdex_search` in 24 de blocuri de minimum
60 de secunde, cu ordinea versiunilor inversata in a doua runda.

**Relevanta.** Fiecare pagina a reprodus rezultatele seriale ale versiunii sale,
inclusiv ordinea, scorurile si fragmentele. Pe istoric, Top 10 trece de la
102 la 114 din 114, iar Top 1 de la 55 la 57. Controalele Docdex pastreaza
186/186 in Top 10 si 178 pe primul loc. Tokio pastreaza 36/36 si 29 pe primul
loc. Nicio tinta nu pierde pozitii. Toate cele 16 controale negative raman
goale. Cele 196 de cereri istorice fara eticheta contribuie doar la masuratorile
de performanta si stabilitate. Lipsesc in continuare negative reale confirmate
de utilizatori.

**Latenta si debit.** Fiecare pereche arata valorile inainte si dupa modificarile
C4. Calculam p95 pe apelurile individuale din ambele runde. Debitul Docdex
include istoricul si controalele amestecate. Tokio ruleaza separat.

| Clienti | p95 istoric (ms) | p95 controale Docdex (ms) | p95 Tokio (ms) | Docdex (cereri/s) | Tokio (cereri/s) |
|---:|---:|---:|---:|---:|---:|
| 1 | 272,0 → 221,5 | 219,4 → 225,5 | 89,0 → 71,7 | 11,52 → 11,90 | 22,02 → 22,84 |
| 4 | 890,6 → 581,4 | 564,7 → 633,1 | 767,6 → 710,2 | 14,96 → 16,83 | 15,67 → 14,02 |
| 8 | 1.714,0 → 1.188,5 | 1.487,5 → 1.397,9 | 2.283,1 → 2.820,0 | 15,46 → 16,61 | 11,38 → 8,91 |

La opt clienti, p95 pe istoric scade in ambele runde. Pe Tokio scade de la
5,25 la 2,67 s in prima si creste de la 1,66 la 3,77 s in a doua. In ultima
treime a celui de-al doilea bloc al versiunii noi ajunge la 13,27 s.
Au fost in medie intre 7,81 si 7,99 cereri in curs in blocurile cu opt clienti.
Masina a fost partajata. Doua runde nu separa efectul versiunii de variatia
incarcarii sistemului.

**Decizie.** Pastram `off` implicit. Pe ambele proiecte, trecerea de la patru
la opt clienti creste p95 fara sa imbunatateasca debitul versiunii noi.
Prioritatea este repetarea pe o masina dedicata, cu masurarea separata a
asteptarii si a executiei, incepand cu Tokio la opt clienti.

[Raport agregat](evidence/c4-sustained.json) · [Protocol](../../scripts/evaluation/README.md#sustained-c4-replay)

### C4 la opt clienti dupa gruparea scrierilor DAG

**Diagnostic.** Pe Tokio, in doua probe cu `DOCDEX_SEARCH_TIMINGS=1`,
verificarea proiectului si a indexului (`bind_and_index_ready`) a ocupat
in medie 325 si 429 ms din 415 si 493 ms pe apel. Verificarea indexului
foloseste acelasi grup de fire Tokio ca scrierile jurnalului DAG. Fiecare
eveniment pornea o operatie blocanta separata care astepta acelasi fisier
de blocare si redeschidea baza SQLite a proiectului.

[Jurnalul DAG](../../src/dag/logging.rs) grupeaza acum evenimentele MCP si
waterfall intr-o tranzactie pentru fiecare lot. Un singur fir scrie loturile
unui proiect la un moment dat. La 128 de evenimente in asteptare, urmatorul
producator asteapta asincron pana se elibereaza loc. Testele acopera ordinea
pe sesiune, separarea proiectelor, coada plina si reluarea dupa inactivitate.

In cele doua probe de diagnostic repetate la opt clienti dupa modificare,
media pentru `bind_and_index_ready` a scazut la 1,71 si 1,51 ms. Acum
evaluarea candidatilor lexicali ocupa cea mai mare parte a timpului. Aceste
probe de cate 15 secunde includ si programarea firelor de executie. Nu
masoara separat timpul de asteptare pentru un anumit lock.

**Validare release.** Am folosit ca referinta executabilul `after` din
[proba precedenta](evidence/c4-sustained.json). L-am masurat din nou alaturi
de versiunea optimizata, cu opt clienti si ordinea inversata intre runde.
Tabelul foloseste cele 33.620 de apeluri noi, fara instrumentarea etapelor.

| Set | Runde pereche | p95 inainte → dupa (ms) | Debit inainte → dupa (cereri/s) |
|---|---:|---:|---:|
| Tokio 1.50.0 | 4 | 784,6 → 333,6 | 24,42 → 72,00 |
| Istoric Docdex | 2 | 1.936,5 → 438,0 | 12,68 → 64,45 pentru setul mixt |
| Controale Docdex | 2 | 1.802,5 → 394,4 | inclus in setul mixt |

Pe Tokio, fiecare pereche are p95 mai mic si debit mai mare dupa modificare.
P99 agregat scade de la 2.854 la 908 ms. Pe Docdex, o alta compilare Rust
s-a suprapus cu validarea pe masina partajata. Timpii absoluti variaza cu
incarcarea sistemului.

Toate cele 548 de pagini de referinta coincid intre executabile. Fiecare
raspuns cronometrat respecta pagina sa de referinta. Top 10 ramane 36/36
pe Tokio, 114/114 pe istoric si 186/186 pe controalele Docdex. Cele 16
controale negative raman goale. Cele 196 de cereri fara eticheta confirma
stabilitatea rezultatelor, fara sa masoare relevanta. Modul implicit ramane
`off`.

[Raport agregat](evidence/c4-tokio-load.json) · [Protocol](../../scripts/evaluation/README.md#sustained-c4-replay)

### C4 si evaluarea candidatilor lexicali

In modul `focused`, [evaluarea descrierilor](../../src/index/focus.rs) poate
refolosi scorul calculat din calea, tipul si continutul documentului indexat,
inclusiv absenta suportului lexical. Cheia combina interogarea exacta dupa
eliminarea spatiilor exterioare, generatia cititorului Tantivy si adresa
documentului. Fiecare index pastreaza cel mult 256 de interogari cu cate
160 de scoruri. Candidatii peste limita sunt evaluati in continuare.
Verificarea cuvintelor din cale se poate opri dupa confirmarea pragului de
termeni distincti in corpul documentului si in cale.

[Cautarea](../../src/index/mod.rs) recalculeaza ordinea si verifica in continuare
eligibilitatea fisierelor si continutul curent al rezultatelor. Testele
acopera si modificarea, reindexarea si stergerea unui fisier dupa prima cautare.
Cache-ul ramane in memorie si se aplica doar descrierilor acceptate de
`Focus::parse` pe indexuri necriptate. Modul implicit ramane `off`.

**Validare release la opt clienti.** Am masurat din nou executabilul `after`
din [raportul anterior](evidence/c4-tokio-load.json) langa versiunea optimizata.
Am folosit [protocolul de sarcina sustinuta](../../scripts/evaluation/README.md#sustained-c4-replay)
cu `--clients 8`, patru runde pereche pe Tokio si doua pe Docdex. Cele 31.936
de apeluri cronometrate urmeaza unei treceri seriale de incalzire.

| Set | p95 inainte → dupa (ms) | Debit inainte → dupa (cereri/s) |
|---|---:|---:|
| Tokio 1.50.0 | 906,1 → 690,3 | 33,52 → 43,58 |
| Istoric Docdex | 626,8 → 515,4 | 45,80 → 56,26 pentru setul mixt |
| Controale Docdex | 621,3 → 520,8 | inclus in setul mixt |

P95 a scazut si debitul a crescut in fiecare pereche. Alte compilari Rust
au rulat pe aceeasi masina. Comparatia foloseste doar masuratorile din aceasta
serie. Beneficiul depinde de repetarea interogarilor pe aceeasi generatie.

**Profilare separata pe Tokio.** Cu `DOCDEX_SEARCH_TIMINGS=1`, p95 pentru
`lexical_candidates` a trecut de la 105,94 la 88,85 ms la prima parcurgere
seriala a celor 44 de cazuri. O singura trecere nu stabileste performanta
pe interogari noi. La opt clienti, in patru perechi de blocuri de minimum
15 secunde (seminte 70–73), p95 al aceleiasi etape a scazut de la 496,4 la
327,6 ms. Aceste durate interne includ asteptarea lucratorilor si sunt
raportate separat de latenta completa a apelurilor MCP.

[Raportul agregat](evidence/c4-lexical-load.json) confirma zero pagini
schimbate din 548. Top 10 ramane 36/36 pe Tokio, 114/114 pe istoric si
186/186 pe controalele Docdex. Cele 16 controale negative raman goale.
Cele 196 de cereri fara eticheta contribuie doar la performanta si stabilitate.

### C4 si cautarile noi fara cache de interogari

In modul `focused`, [evaluarea lexicala](../../src/index/mod.rs) foloseste
acelasi grup de cel mult opt fire pentru ferestrele mari din toate
depozitele, inclusiv la extindere. Ocuparea grupului nu declanseaza o
scanare pe firul apelant. Ferestrele mici si gazdele fara paralelism
disponibil pastreaza calea seriala. Cititorii manifestului pot lucra
simultan. Scrierile raman exclusive.

Pe acelasi cititor, extinderea combina noua lista BM25 cu adresele gasite
pentru perechi de termeni, declaratii si indicii din cuvinte cheie. Daca
prima pagina este deja prea scurta, verificarea continutului si crearea
fragmentelor se fac pe pagina finala. La o eroare ramane disponibila
pagina initiala. Un rezultat invechit poate declansa extinderea si dupa
verificare. [Testele](../../src/index/focus.rs) compara inclusiv pagina
serializata si motivele omisiunilor cu evaluarea directa a ferestrei largi.

Pentru cereri diferite, fiecare index poate reutiliza pozitiile cuvintelor
din acelasi document si aceeasi generatie. Limitele sunt 16 MiB de pozitii
si 1.024 de documente. [Cautarea de simboluri](../../src/symbols.rs)
filtreaza numele si semnaturile in ordinea SQL. Pastreaza cel mult 4 MiB
de text si 32.768 de randuri, apoi foloseste interogarea `LIKE` pentru
bazele mai mari. Citirea versiunii si a randurilor se face in aceeasi
tranzactie. Scrierile locale si externe invalideaza filtrul.
[Clasificarea AST](../../src/search/mod.rs) evita accesul la baza cand
cererea nu identifica tipuri de noduri. Modul implicit ramane `off`.

**Validare release, 28 decembrie 2026.** Am comparat executabilul de la
`d8a01dc` cu optimizarea peste `24d3f41`. Intre revizii au intrat si
extensiile T18. [Protocolul](../../scripts/evaluation/README.md#first-searches-in-a-fresh-process)
foloseste opt clienti MCP si un proces nou la fiecare bloc. Fiecare
cerere apare o singura data pe bloc. Am alternat ordinea executabilelor
si sursa indexului. Fiecare proces din pereche primeste o copie privata
a aceleiasi stari, salvata inaintea cererilor de referinta. Astfel, nicio
scriere in DAG sau WAL nu trece la blocul urmator. Indexarea, copierea,
pornirea si conectarea sunt in afara cronometrarii. Cache-ul sistemului
de fisiere poate fi cald. Am verificat amprentele grupurilor si ale
cererilor cu extindere intre serii.

**Rezultate la opt clienti.** Valorile sunt p95 in milisecunde pentru
toate cererile masurate si debitul in cereri/s, calculat din timpul total
al blocurilor. Pe Docdex coloanele de latenta separa istoricul si
controalele. Debitul le include pe amandoua.

| Serie | Perechi | p95 Tokio sau istoric | p95 controale Docdex | Debit |
|---|---:|---:|---:|---:|
| [Tokio imediat](evidence/c4-cold-load.json) | 64 | 152,13 → 127,38 | — | 89,36 → 103,49 |
| [Tokio dupa 1 s](evidence/c4-cold-ready.json) | 32 | 232,90 → 180,12 | — | 66,06 → 80,65 |
| [Docdex imediat](evidence/c4-cold-load.json) | 24 | 212,07 → 160,01 | 184,20 → 143,52 | 77,33 → 107,99 |
| [Docdex dupa 1 s](evidence/c4-cold-ready.json) | 24 | 209,75 → 152,12 | 176,69 → 130,71 | 79,33 → 112,45 |

Dupa repaus, pe istoricul Docdex, p95 a scazut si debitul total a crescut
in toate cele 24 de perechi. Pe Tokio imediat dupa conectare, p95 a scazut
in 52 din 64 de perechi si debitul a crescut in 56. Variatia intre serii
este mare. Comparam executabilele in aceeasi serie.

**Cererile cu extindere.** In fiecare bloc, 28 din 44 de cereri Tokio si
23 din 504 de cereri Docdex au extins fereastra. Tabelul arata p95 in ms
pentru aceleasi cereri la trei niveluri. Intervalele se suprapun.

| Serie | Doar `lexical_refill` | Ambele treceri lexicale | Cerere MCP completa |
|---|---:|---:|---:|
| Tokio imediat | 83,49 → 69,06 | 141,66 → 114,08 | 165,38 → 138,69 |
| Tokio dupa 1 s | 124,01 → 103,34 | 217,54 → 164,41 | 258,05 → 208,96 |
| Docdex imediat | 43,73 → 58,37 | 81,28 → 89,98 | 176,15 → 138,60 |
| Docdex dupa 1 s | 40,61 → 48,19 | 74,46 → 72,19 | 175,18 → 128,86 |

Pe Docdex, regresia la nivelul cererii a disparut. Costul masurat in
`lexical_refill` ramane mai mare. Cand prima pagina e scurta, verificarea
si generarea fragmentelor se fac acum in intervalul extinderii. La pornire
imediata, p95 lexical complet pe acest subset ramane cu 10,7% mai mare.
Dupa repaus a scazut cu 3,0%. Urmatorul pas este sa separem asteptarea
lucratorilor de timpul efectiv de evaluare si creare a fragmentelor.

**[Confirmare fata de varianta din review](evidence/c4-cold-confirmation.json).**
Comparatia separata foloseste executabilul experimental `52c5377c` si
acelasi candidat `00de5f5b`. In 24 de perechi Docdex dupa repaus, p95 pe
istoric a scazut de la 241,67 la 179,98 ms, iar debitul a crescut de la
73,43 la 105,04 cereri/s. In 32 de perechi Tokio imediat dupa conectare,
p95 a trecut de la 154,92 la 151,59 ms si debitul de la 85,24 la 95,84
cereri/s. Pe Tokio p95 a scazut doar in 15 perechi. Pe subsetul cu
extindere, p95 MCP a crescut cu 0,5% (172,28 → 173,22 ms), iar p99 pentru
intregul set a crescut de la 203,41 la 214,69 ms. In prima serie cu aceleasi
executabile, inainte de raportarea separata a subsetului, p95 Tokio a
scazut cu 7,7% si debitul a crescut cu 14,5%. Aceste masuratori sustin
castigul de debit mai clar decat diferenta de p95 fata de experiment.

**Precizie.** Nicio pagina schimbata din 548. Toate raspunsurile masurate
au pastrat ordinea, scorurile, liniile si fragmentele de referinta.
Top 10 ramane 36/36 pe Tokio, 114/114 pe istoric si 186/186 pe controalele
Docdex, cu toate cele 16 controale negative goale. Cele 196 de cereri
neetichetate masoara doar stabilitatea si performanta.

### C4 si costul extinderii ferestrei lexicale

**28 decembrie 2026.** [Evaluarea candidatilor](../../src/index/mod.rs)
aplica regulile statice ale caii inainte de evaluarea descrierii. Un
candidat fara suficient suport lexical nu necesita rezolvarea caii pe
disc pentru a fi respins. Fiecare candidat admis in clasament trece prin
verificarea caii reale, iar verificarea continutului ramane activa.

Pe o pagina goala, o singura cale eligibila dintre cele respinse lexical
este suficienta pentru a pastra abtinerea de la completarea structurala.
Daca toate lipsesc, motivul devine `ineligible`. Cand lista contine atat
cai valide cat si cai disparute, `insufficient_term_support` numara acum
respingerile lexicale inclusiv pentru documentele a caror existenta nu a
mai fost verificata. [Testul de regresie](../../src/index/focus.rs)
acopera si disparitia tuturor fisierelor. Fragmentele independente ale
paginii extinse folosesc aceiasi lucratori, doar pentru continut verificat.
Randurile de tabel pastreaza citirea seriala cu antete comune.

Prima varianta a redus p95 pentru extindere pe Docdex dupa repaus cu 36,4%,
dar a crescut p95 pe istoric cu 9,4% si a redus debitul cu 3,0%. Am
continuat cu [clasificarea AST](../../src/search/mod.rs). Rezultatele AST
folosesc eticheta structurala, deci am eliminat crearea fragmentului
inutil. Scorurile deja plafonate nu mai necesita gruparea pe tip de nod.
[Stocarea locala](../../src/symbols.rs) reutilizeaza cel mult 64 de
liste cu numaratori brute si cai pentru modul `Any`. Cache-ul se
invalideaza la scrieri locale sau externe. Eligibilitatea se verifica
in continuare la fiecare cautare.

**[Validare release](evidence/c4-tail.json).** Am comparat `ded4487`
(`00de5f5b`) cu `9052e845` folosind opt clienti si aceleasi amprente
ale grupurilor si subseturilor cu extindere. Fiecare bloc porneste
intr-un proces nou, pe propria copie a indexului. Timpii sunt in ms,
iar debitul reprezinta cereri pe secunda. Pentru Docdex, p95 si p99
din tabel sunt pe istoric, iar debitul acopera si controalele.

| Proiect | Perechi | p95 MCP | p99 MCP | p95 lexical_refill | Debit |
|---|---:|---:|---:|---:|---:|
| Docdex imediat | 24 | 319,40 → 209,46 | 675,32 → 354,15 | 104,56 → 73,10 | 67,91 → 88,12 |
| Docdex dupa 1 s | 24 | 252,20 → 175,95 | 573,36 → 282,71 | 95,63 → 91,78 | 82,11 → 103,38 |
| Tokio imediat | 64 | 339,73 → 146,31 | 523,84 → 232,54 | 205,84 → 54,11 | 57,80 → 103,20 |
| Tokio dupa 1 s | 32 | 326,97 → 190,16 | 882,92 → 1.893,92 | 160,44 → 66,13 | 56,23 → 60,85 |
| Tokio dupa 1 s, confirmare | 96 | 240,68 → 140,84 | 825,73 → 542,62 | 116,84 → 52,62 | 69,81 → 96,54 |

Pe cele 23 de cereri Docdex cu extindere, p95 al ambelor treceri
lexicale a scazut cu 28,3% imediat si cu 22,3% dupa repaus. P95 MCP
pentru aceleasi cereri a scazut cu 25,9% si respectiv 16,4%. Pentru
`lexical_refill` singur, imbunatatirea dupa repaus a fost mai putin
stabila, de 4,0% si prezenta in 14 din 24 de perechi. Pe cele 194 de
controale p95 a scazut cu 28,6% imediat si 20,6% dupa repaus.

In comparatia directa cu varianta din review (`52c5377c`), la pornirea
imediata pe Tokio, p99 a scazut de la 330,41 la 213,17 ms (53 din 64
de perechi), p95 de la 237,89 la 134,71 ms si debitul a crescut de la
66,63 la 117,31 cereri/s. Timpii absoluti au variat mult intre serii,
inclusiv pentru executabilul de referinta. Comparam doar executiile
alternative din aceeasi serie.

**Variabilitatea p99 dupa repaus.** O incercare intrerupta la verificarea
`/healthz` a unui proces temporar a fost reluata integral. In seria completa
de 32 de perechi Tokio, p99 a scazut in 29 de perechi, dar doua blocuri de
7,15 si 3,04 secunde au ridicat p99 agregat cu 114,5%. Procesorul era la
100% imediat dupa serie, fara a putea atribui varfurile unei singure cauze.
Am pastrat toate blocurile si am repetat separat masuratoarea pe 96 de
perechi. P99 agregat a scazut cu 34,3% in confirmare, cu imbunatatiri in
79 de perechi. Varfurile izolate raman de urmarit sub incarcare variabila.

Toate cele 548 de pagini au pastrat identificatorii, caile, ordinea,
scorurile, liniile si fragmentele. Toate cele 336 de tinte etichetate
au ramas in Top 10. Cele 16 controale negative au ramas goale, iar cele
196 de cereri neetichetate contribuie doar la stabilitate si performanta.

### C4 la 1, 4 si 8 clienti

**28 decembrie 2026.** [Raportul de validare](evidence/c4-final.json)
compara executabilele Windows release `00de5f5b` (ded4487) si `9052e845`
(d45385b) in modul `focused`. Folosim aceleasi 44 de cereri Tokio 1.50.0
prin `docdex_search`, cu limita 10. Alternam ordinea executabilelor si a
nivelurilor de concurenta. Calculam percentilele pe apelurile individuale
din fiecare serie si debitul pe durata totala, inclusiv ultimele raspunsuri.

**Sarcina sustinuta.** Dupa incalzire am masurat 31.020 de apeluri in
doua runde cu blocuri de minimum 60 s. Valorile sunt inainte → dupa.

| Clienti | p95 (ms) | p99 (ms) | Cereri/s |
|---:|---:|---:|---:|
| 1 | 94,84 → 28,93 | 989,03 → 877,62 | 16,47 → 24,66 |
| 4 | 263,13 → 100,41 | 2.770,12 → 176,88 | 25,65 → 89,27 |
| 8 | 623,30 → 518,94 | 2.362,58 → 1.776,12 | 36,26 → 45,83 |

P99 agregat a scazut cu 11,3%, 93,6% si 24,8%. Masina a fost partajata,
cu CPU la 100% la o verificare spre final. La patru clienti, p99 al
referintei a variat intre 324 si 9.616 ms. La un client, in runda a doua,
p99 a crescut de la 5.349 la 6.808 ms. La opt clienti, p99 a scazut in
ambele runde, dar p95 a crescut in a doua. Numarul de treceri complete
variaza cu viteza, deci blocurile lente contribuie cu mai putine apeluri
la percentilele agregate. Castigurile nu sunt garantate pe o masina dedicata.

Am pastrat separat pilotul de patru runde cu blocuri de minimum 12 s.
P99 la 1, 4 si 8 clienti a fost 218,06 → 109,51, 351,52 → 181,18 si
612,09 → 267,96 ms. In ultimul bloc al referintei la un client, un apel
de 8,61 s a traversat treimea centrala a blocului de 13,54 s. In acel
interval nu a inceput niciun apel, deci p95 pe interval este `null`.

**Dupa repaus.** Fiecare bloc porneste un proces nou pe o copie privata
a indexului comun perechii. Asteptam o secunda dupa conectare. Cele 12
perechi pe nivel dau 528 de apeluri pe versiune si nivel.

| Clienti | p95 (ms) | p99 (ms) | Cereri/s |
|---:|---:|---:|---:|
| 1 | 43,18 → 34,99 | 55,93 → 44,99 | 35,91 → 43,42 |
| 4 | 110,20 → 67,80 | 188,00 → 116,99 | 74,97 → 104,87 |
| 8 | 165,93 → 97,10 | 240,59 → 560,22 | 89,20 → 122,19 |

La opt clienti, p99 a crescut cu 132,8%. Toate apelurile peste 500 ms
apartin primului bloc al candidatului. Maximul acelui bloc este 620,05 ms,
iar in celelalte 11 blocuri ale candidatului maximul ramane sub 144 ms.
Cu 44 de apeluri pe bloc, p99 al unui bloc este maximul. Pentru cele
528 de apeluri, p99 este al saselea cel mai lent raspuns.

**Confirmare la opt clienti.** Am repetat independent aceeasi proba dupa
repaus cu 32 de perechi (1.408 apeluri pe versiune). P99 a scazut de la
877,85 la 789,79 ms (10,0%), p95 de la 463,23 la 247,33 ms, iar debitul
a crescut de la 46,93 la 71,97 cereri/s. Maximul pe bloc a scazut in 26
din 32 de perechi. Cresterea p99 din seria de 12 perechi nu s-a repetat.
Variatia mare intre serii, inclusiv pentru referinta, lasa deschisa
verificarea stabilitatii pe o masina dedicata.

**Cereri reale.** Am reprodus [auditul](evidence/c4-negative-audit.json)
pe cele 790 de fisiere de la `4d00743` si cele 310 cereri originale.
Doua dintre cele 20 de cautari cu un singur identificator fara verdict
nu au o potrivire nici dupa normalizare. Ambele au corespondente in cod.
Testul `serialized_tools_match_policy_with_and_without_client_capabilities`
verifica unicitatea si acoperirea catalogului MCP in `src/mcp_server/tests.rs`.
Ramura `SourceLanguage::Vue` din `src/symbols.rs` apeleaza
`vue::extract_symbols` din `src/symbols/vue.rs`. Niciuna nu poate servi
drept exemplu confirmat de cautare fara raspuns.

Am rulat cele 196 de cereri fara verdict prin `off` si `focused` pe
acelasi index, cu executabilul `9052e845` si limita 10. Ambele moduri
au returnat rezultate pentru 189 de cereri. Sase au ramas goale in ambele
moduri si una a primit rezultate numai in `focused`. Nicio pagina cu
rezultate in `off` nu a devenit goala in `focused`.

Am repetat separat cele sapte cautari fara rezultat in `off`. Primul
rezultat nou din `focused`, `src/index/generated.rs`, implementeaza
clasificarea cautata. Pentru toate cele sase pagini goale exista surse
plauzibile la revizia fixata. Pe langa testul MCP si extractorul Vue,
am identificat `SessionEntry` in `src/mcp_proxy.rs`, pasajul despre ordinea
retrogradarii in `docs/roadmap/05-retrieval-engine.md`, estimarile pe
taskuri in `docs/roadmap/13-implementation-backlog.md` si limitele trimise
prin `WaterfallRequest` in `src/api/v1/chat.rs`. Sunt posibile ratari.
Pastram cele 196 de cereri fara verdict si nu publicam textul lor.

**Decizie.** Modul implicit ramane `off`. Cele opt controale negative Tokio
au ramas goale, iar toate cele 36 de tinte au ramas in Top 10, dintre care
29 pe prima pozitie. Nu putem estima rata de fals pozitive pe trafic real
fara [negative confirmate](../../scripts/evaluation/c4_negatives.md).
Inainte de activare verificam separat acel set si repetam masuratorile
pe o masina dedicata.

### C4 si recuperarea paginilor goale

**28 decembrie 2026.** [Recuperarea](../../src/index/recovery.rs) se
aplica in `focused` numai daca filtrarea locala a lasat pagina goala pe
suprafata Search. Excludem cautarile pe diff, rescrierile de sintaxa,
filtrarea cu model si indexurile criptate sau partiale. Pastram pagina
initiala cand avem deja rezultate. Pe ruta individuala verificam cel mult
16 candidati dintr-o a doua cautare lexicala. Acceptam un singur document
verificat si ancoram fragmentul in liniile originale. Daca generatia s-a
schimbat, abandonam recuperarea.

Pentru nume compuse, verificam componentele in cale si intr-un fragment
de cel mult zece linii. Pentru un nume descriptiv partial, cerem ambele
capete ale numelui si cel putin trei componente in corp. Ignoram liniile
de comentariu la calculul acestei potriviri. Pentru utilizarea unui tip
cerem modulul in cale, apoi tipul si un camp numit in acelasi fragment.
Pentru estimari verificam domeniul din cale, documentul de backlog si
un tabel cu identificatori si intervale numerice. Cand unicul rezultat
lexical a pierdut cuvantul cautat la scurtarea fragmentului, cautam
linia care contine termenul intreg.

**[Validare release](evidence/c4-recovery.json).** Am comparat `9052e845`
(500af79) si `d840a67f` pe copii ale aceluiasi index de la `4d00743`,
cu opt clienti si limita 10. Toate cele sase fisiere stabilite prin
analiza anterioara apar acum pe prima pozitie. Am verificat fiecare
fragment fata de liniile din sursa. Pentru testul de politica MCP,
varianta intermediara a returnat un comentariu si apoi a combinat
termeni din functii vecine. Varianta finala indica verificarile din
`src/mcp_server/tests.rs`, liniile 543–546.

Celelalte 498 de pagini Docdex au pastrat identificatorii, ordinea,
scorurile, liniile si fragmentele. Toate cele 114 tinte istorice si 186
de controale pozitive raman in Top 10. Cele opt controale negative au
ramas goale. Cele sase cazuri de dezvoltare sunt raportate separat.
Pastram etichetele originale si nu deducem intentia utilizatorului din
prezenta sau absenta unui rezultat.

**Tokio 1.50.0, prima varianta (`d840a67f`).** Toate cele 44 de pagini au ramas identice. Avem
36/36 tinte in Top 10, dintre care 29 pe primul loc, si zero rezultate
la cele opt controale negative. Paginile pozitive sar peste recuperare.
Cele opt intrebari negative se termina cu `?`, deci verificarea sintaxei
le respinge inainte de o noua cautare lexicala. Acest set verifica
impactul asupra cautarilor existente. Nu masoara costul recuperarii
unui nume eligibil.

Am folosit [protocolul C4](../../scripts/evaluation/README.md#c4-tail-latency)
pe masina partajata. Seria sustinuta are doua perechi de cel putin 60 s
pe nivel si indexuri construite independent. Am repetat seria cu ordinea
de pornire inversata. Dupa repaus avem 12 perechi
de procese noi pe nivel, cu o secunda de asteptare si 44 de cereri pe
proces. Confirmarea repeta acest protocol in 24 de perechi la patru
clienti. Cele doua serii cu index comun alterneaza versiunile in 16
perechi de cel putin 3 s pe nivel. Fiecare server foloseste o copie
privata. Prima serie porneste referinta prima, iar seria inversata
porneste candidatul primul si foloseste indexul lui.

Tabelul arata referinta → candidat inclusiv la seria inversata.
Percentilele includ toate apelurile din seria si nivelul respectiv.
Debitul foloseste durata totala a blocurilor.

| Serie | Clienti | p95 (ms) | p99 (ms) | Cereri/s |
|---|---:|---:|---:|---:|
| Sustinuta | 1 | 61,70 → 83,99 | 90,79 → 162,52 | 32,77 → 26,87 |
| Sustinuta | 4 | 186,99 → 219,58 | 302,43 → 391,39 | 50,18 → 46,43 |
| Sustinuta | 8 | 255,66 → 189,16 | 442,37 → 332,81 | 71,84 → 90,96 |
| Sustinuta inversata | 1 | 116,13 → 145,62 | 192,61 → 211,85 | 22,34 → 20,01 |
| Sustinuta inversata | 4 | 197,49 → 213,13 | 332,85 → 345,02 | 51,11 → 48,85 |
| Sustinuta inversata | 8 | 382,76 → 311,21 | 691,96 → 543,38 | 55,96 → 64,59 |
| Dupa repaus | 1 | 197,17 → 189,27 | 434,10 → 292,18 | 13,09 → 13,25 |
| Dupa repaus | 4 | 306,53 → 208,31 | 712,52 → 892,29 | 34,49 → 38,35 |
| Dupa repaus | 8 | 659,19 → 575,56 | 1612,36 → 620,58 | 38,50 → 52,64 |
| Confirmare | 4 | 174,11 → 194,95 | 479,70 → 393,62 | 45,11 → 45,50 |
| Index comun | 1 | 144,15 → 122,86 | 309,00 → 243,95 | 16,46 → 18,71 |
| Index comun | 4 | 176,35 → 216,04 | 344,64 → 380,62 | 52,48 → 46,25 |
| Index comun | 8 | 267,12 → 295,48 | 429,42 → 516,79 | 68,77 → 65,06 |
| Index comun inversat | 1 | 69,96 → 64,64 | 158,51 → 163,06 | 33,97 → 35,03 |
| Index comun inversat | 4 | 119,38 → 110,30 | 221,60 → 208,49 | 82,00 → 84,92 |
| Index comun inversat | 8 | 174,42 → 179,23 | 326,67 → 308,19 | 107,03 → 110,25 |

La patru clienti, cresterea p99 dupa repaus (+25,2%) nu s-a repetat
in confirmarea de 24 de perechi (−17,9%). In confirmare, p95 agregat
a crescut cu 12%, desi p95 a scazut in 16 dintre cele 24 de perechi.
Cateva blocuri lente pot influenta mult valorile agregate.

In cele 32 de perechi scurte pe nivel, am calculat variatia procentuala
in fiecare pereche, apoi mediana. Un procent pozitiv indica o crestere
a valorii masurate. Timpul CPU pe cerere provine din seria scurta
cu ordinea inversata si include timpul utilizator si nucleu al serverului.

| Clienti | p95 | p99 | Cereri/s | CPU/cerere (ms) |
|---:|---:|---:|---:|---:|
| 1 | −10,43% | −9,58% | +5,23% | 22,84 → 22,57 |
| 4 | +0,09% | −3,01% | +0,04% | 17,83 → 18,25 |
| 8 | +1,65% | −2,19% | −1,11% | 16,83 → 16,68 |

**Problema sub sarcina sustinuta.** In toate cele patru perechi de
cate un minut pe nivel, p95 a crescut la 1 si 4 clienti si a scazut
la 8. La un client, debitul a scazut in fiecare pereche. Cele 116.028
de apeluri din aceasta prima evaluare raman separat in raport.
Pe doua treceri consecutive cu instrumentare, evaluarea candidatilor
a consumat in medie 12,64 din 27,37 ms si 11,76 din 26,34 ms pe apel.

**Reutilizarea respingerilor.** Pentru aceeasi cerere si aceeasi
generatie Tantivy, pastram calea si numarul de octeti pentru cel mult
160 de respingeri pe cerere si 256 de cereri pe index. O cale de peste
256 de octeti nu intra in aceasta lista. Reutilizarea evita citirea
documentului stocat si pastreaza verificarea politicii de cale.
Nominalizarile compacte si pozitiile adaugate dupa fereastra de baza
si perechile de termeni urmeaza evaluarea completa. Pentru paginile goale
verificam in continuare existenta unui fisier respins inainte de a
suprima completarea structurala.

**Rezultate dupa optimizare (`1aeb69f4`).** Am repetat validarea
fata de `9052e845`. Primele sase rezultate si fragmentele lor au trecut
aceleasi verificari. Celelalte 498 de pagini Docdex si toate cele 44
de pagini Tokio au ramas identice cu referinta. Cele doua serii
sustinute folosesc acelasi protocol ca prima varianta. Pentru blocurile
scurte am pornit referinta prima, cu 16 perechi pe nivel si copii
private ale indexului ei. Timpul CPU pe cerere provine din procesele
serverelor si exclude clientii. Nu am masurat CPU la pornirile noi.

| Serie | Clienti | p95 (ms) | p99 (ms) | Cereri/s | CPU/cerere (ms) |
|---|---:|---:|---:|---:|---:|
| Sustinuta | 1 | 66,23 → 54,64 | 119,17 → 111,78 | 37,66 → 39,47 | 21,82 → 20,15 |
| Sustinuta | 4 | 137,93 → 221,76 | 237,16 → 572,46 | 77,47 → 55,13 | 18,26 → 17,19 |
| Sustinuta | 8 | 192,95 → 178,42 | 320,70 → 279,10 | 95,62 → 106,61 | 17,70 → 16,27 |
| Inversata | 1 | 49,33 → 52,99 | 90,87 → 96,70 | 41,01 → 39,71 | 21,08 → 20,29 |
| Inversata | 4 | 61,39 → 56,52 | 117,22 → 98,41 | 131,80 → 139,52 | 16,78 → 15,72 |
| Inversata | 8 | 108,03 → 101,98 | 184,33 → 182,85 | 165,30 → 182,81 | 16,13 → 14,95 |
| Dupa repaus | 1 | 47,67 → 50,09 | 70,97 → 73,85 | 37,31 → 37,81 | — |
| Dupa repaus | 4 | 87,77 → 92,24 | 160,07 → 131,92 | 92,71 → 91,54 | — |
| Dupa repaus | 8 | 147,81 → 145,40 | 374,43 → 299,90 | 107,01 → 105,58 | — |
| Index comun | 1 | 37,75 → 32,15 | 65,15 → 49,19 | 50,92 → 55,40 | 20,88 → 19,20 |
| Index comun | 4 | 58,21 → 55,75 | 104,01 → 120,70 | 137,66 → 138,87 | 16,70 → 15,88 |
| Index comun | 8 | 104,28 → 93,75 | 219,84 → 206,41 | 167,14 → 174,96 | 15,77 → 14,98 |
| Index comun inversat | 4 | 48,03 → 46,17 | 77,25 → 75,54 | 149,62 → 162,53 | 16,57 → 15,67 |

**Interpretare.** Cele 206.404 apeluri includ toate blocurile. La opt
clienti, in blocul scurt cu seed 61 al candidatului nu a inceput niciun
apel in treimea din mijloc. P95 pentru acea treime este `null`. P99 pe
bloc a fost 2.216,71 ms si numarul mediu de cereri in curs a fost 7,96.

Timpul CPU pe cerere a scazut la toate nivelurile in ambele serii
sustinute (3,7–8,1%). La opt clienti, debitul a crescut cu 11,5% si 10,6%.
La un client, p95 a scazut cu 17,5% in prima serie si a crescut cu 7,4%
in seria inversata. La patru clienti, p99 a crescut cu 141,4% in prima
serie si a scazut cu 16,0% in seria inversata. Debitul referintei la acel
nivel a variat intre 77,47 si 131,80 cereri/s.

Cu index comun, p95 a scazut si debitul a crescut la toate nivelurile.
La patru clienti, p99 agregat a crescut cu 16,0%, desi p99 pe bloc a
scazut in 10 din 16 perechi. Am repetat independent cu 32 de perechi
la patru clienti, pornind candidatul primul si copiind indexul lui.
P95 a scazut cu 3,9%, p99 cu 2,2% si timpul CPU pe cerere cu 5,4%.
Debitul a crescut cu 8,6%. Dupa repaus, p95 a crescut cu 5,1% la 1 si
4 clienti si debitul a scazut cu 1,3% la 4 si 8 clienti.

**Decizie.** Precizia masurata s-a pastrat. Reducerea de CPU se repeta,
iar variatiile de latenta si debit depind de serie. Pastram `off`
implicit. Pentru activare mai avem nevoie de o masina dedicata, negative
reale confirmate si masurarea costului pentru cereri noi care declanseaza
recuperarea.

### C4 si numele publice MCP

**Proba exploratorie din 27 decembrie 2026.** La `64b6b09`, am ales cele 19 operatii consecutive din [rutarea MCP](../../src/mcp_server.rs#L1533) pana la [exportul DAG](../../src/mcp_server.rs#L2190). Pentru fiecare am urmarit apelul direct si am verificat definitia cu `docdex_symbols`. Tinta este fisierul care defineste functia apelata. Cele 57 de cautari individuale au folosit aceeasi generatie de index, cu `repo_only=true`, `compact=true` si limita 5.

| Cerere pentru fiecare operatie | Fisier pe primul loc | Fisier in Top 5 |
|---|---:|---:|
| Numele public | 0/19 | 0/19 |
| `where is <nume public> implemented` | 0/19 | 0/19 |
| Numele intern al functiei, control cu raspuns cunoscut | 16/19 | 18/19 |

Setul acopera patru fisiere dintr-un singur proiect. Modul de clasare al daemonului nu a fost stabilit. Pastram proba separat de cele 114 cereri istorice si de comparatia `off` cu `focused`.

**Urmatoarea masurare.** In C4, eticheteaza separat intentia de a gasi implementarea si intentia de a citi documentatia. Daca reapare o ratare, identifica etapa la care dispare tinta. Pentru [T53](13-implementation-backlog.md#estimarea-extensiilor), repeta proba cu si fara legaturile verificate pe aceeasi revizie. Raporteaza separat rangul fisierului, definitia corecta cu linie, citirile suplimentare si p95. Verifica si alte operatii, inclusiv nume interne fara prefix previzibil, aliasuri, omonime si rute dinamice. O cerere despre utilizare trebuie sa pastreze documentatia relevanta.

### C4 la opt clienti pe e215fdb

**30 decembrie 2026.** [Raportul agregat](evidence/c4-e215fdb.json)
foloseste [executabilul Windows din CI](https://github.com/catalinux/docdex/actions/runs/52735602278)
cu SHA-256 `5d5fb226…`. Am pastrat `off` implicit.

**Negative reale.** Am refacut auditul celor 310 cereri pe cele 790 de
fisiere de la `4d00743`. Pentru fiecare dintre cele 196 fara verdict am
cautat termenii separati prin spatii in caile si continutul din Git,
independent de rezultate. Am omis termenii de un caracter si am aplicat
normalizarea ASCII din [audit](../../scripts/evaluation/c4_negative_audit.py).
La 114 cereri, toti termenii apar in cel putin un fisier comun. La 64
apar in fisiere diferite. La 18 lipseste cel putin un termen. Aceasta
triere nu stabileste relevanta. Am pastrat toate etichetele originale.

Pe acelasi index, 189 de cereri au primit rezultate in ambele moduri,
iar sapte numai in `focused`. Pentru toate sapte am verificat ca primul
fisier corespunde unei surse plauzibile identificate in analiza anterioara.
O cerere ambigua despre testare ramane fara verdict.

Separat, am examinat 117 cereri distincte ulterioare, excluzand probele
de evaluare dintre candidati. Am selectat un identificator exact dintr-o
dependinta. Definitia exista in dependinta locala. In corpus lipsesc
definitia, apelurile si aliasurile, iar cele trei constructii ale cititorului
folosesc valoarea implicita. Verdictul priveste cautarea exacta in proiect.
Istoricul MCP include agenti si nu stabileste intentia autorului.

In [protocolul strict](../../scripts/evaluation/c4_negatives.md) am combinat
acest caz cu cele 114 tinte istorice. Ambele moduri au intors pagina goala
pentru negativ. Cele trei repetari verifica stabilitatea aceluiasi caz.
Un singur caz nu permite estimarea ratei de fals pozitive. In valuri de opt
clienti, p95 a fost 63,29 ms in `off` si 68,64 ms in `focused`. In fiecare
mod s-au suprapus toate cele 42 de valuri complete.

**Sarcina sustinuta.** Am folosit `compare` din
[c4_sustained.py](../../scripts/evaluation/c4_sustained.py) cu doua
instante ale aceluiasi executabil, cate o copie privata a aceluiasi index
si opt clienti MCP independenti. Am intercalat cele 310 cereri istorice
cu cele 194 de controale Docdex. Dupa incalzire am rulat blocuri de
minimum 60 s in ordinea `off`, `focused`, `focused`, `off` cu seed 60
pentru prima pereche si 61 pentru a doua. Am verificat fiecare pagina
fata de raspunsul serial din modul respectiv. Toate cele 38.808 apeluri
au pastrat rezultatele. Am observat opt apeluri simultane in fiecare bloc.

| Istoric | Apeluri | p50 (ms) | p95 (ms) | p99 (ms) | Tinte Top 10 | Debit pe intregul amestec (cereri/s) |
|---|---:|---:|---:|---:|---:|---:|
| off | 12.400 | 35,06 | 120,91 | 205,53 | 97/114 | 164,18 |
| focused | 11.470 | 43,61 | 125,94 | 208,99 | 114/114 | 148,06 |

Percentilele includ transportul MCP si decodarea. Debitul include si
controalele si asteptarea ultimelor raspunsuri. Pe statia partajata,
utilizarea CPU la nivel de sistem a fost 99,4–99,8% pe bloc. P95 pe
istoric a crescut de la 101,63 la 115,70 ms in prima pereche si a scazut
de la 143,29 la 135,61 ms in a doua. Variatia intre blocuri depaseste
diferenta agregata de 4,2%.

**Tokio 1.50.0.** In aceasta serie am comparat doua versiuni, ambele in
`focused`, cu `--clients 8 --same-index --rounds 2 --seconds 60`. Am
verificat arhiva si executabilele prin SHA-256. Cele 56.320 de apeluri
au pastrat toate cele 44 de pagini, inclusiv 36/36 tinte in Top 10 si
opt controale negative goale.

| Executabil | p50 (ms) | p95 (ms) | p99 (ms) | Cereri/s |
|---|---:|---:|---:|---:|
| Referinta `1aeb69f4` | 29,80 | 79,85 | 137,21 | 216,18 |
| CI `5d5fb226` | 26,87 | 59,04 | 114,05 | 252,17 |

P95 al referintei a variat intre 97,30 si 59,88 ms, cel al versiunii
curente intre 59,66 si 58,17 ms. A doua pereche este aproape egala.
Pentru decizia de activare raman deschise repetarea pe o masina dedicata,
extinderea setului de negative reale si masurarea separata a cererilor
noi care declanseaza recuperarea.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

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
| `shadow` | Ambele cautari folosesc acelasi snapshot Tantivy. Livreaza varianta existenta si scrie in logul debug daca ordinea difera, impreuna cu `legacy_elapsed_us` si `generated_elapsed_us`. |
| `on` | Aplica noul ranking lexical inainte de top-k. Etapele ulterioare de ranking structural pot schimba ordinea. |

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

Pragul automat de 50 ms se aplica testului repo cu indexul de biblioteci prezent. Profilul suplimentar foloseste 16 documente identice, k=4, 20 de masuratori si 4.190.576 octeti in fereastra extinsa. SHA-256 masurat izolat a costat in medie 15,62 ms pe fereastra. Media izolata nu se poate scadea din p95 pentru a prezice o optimizare. Pastram `off` implicit. Inaintea activarii generale, evaluam amanarea construirii fragmentelor pana dupa selectia top-k si reutilizarea amprentelor calculate la ingestie, cu fallback pentru indexurile existente.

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

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

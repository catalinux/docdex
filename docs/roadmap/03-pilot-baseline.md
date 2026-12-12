# T01–T03 · Baseline local, 12 decembrie 2026

**Decizie:** avem un comparator offline pentru urmatoarele schimbari. Nu avem inca dovezi pentru activarea implicita a unui context compiler. Pe acest corpus, cautarea text si MCP au dus la acelasi numar de editari corecte. Cazul job ofera o regresie concreta pentru T08.

## Pilot v2 dupa review

Doua experimente independente pe acelasi binar si aceleasi 12 cazuri. Fiecare are 3 repetari, 216 masuratori si 144 marcaje de indisponibilitate. In ambele, A2 si A4 lipsesc. Fiecare metoda primeste acelasi text de cautare in cadrul experimentului. Niciun timeout in aceste rulari, deci mediile conditionate si cele penalizate coincid. Pentru fiecare combinatie masurata de metoda si cache au existat 33 interogari cu referinte si 3 cazuri de abstinere.

| Intrare | Metoda | Reusite rece / cald | MRR | Recall@10 | nDCG@10 | p50 rece / cald (ms) |
|---|---|---|---:|---:|---:|---:|
| Identificator | A1 | 33/36 · 33/36 | 0.864 | 0.955 | 0.871 | 20.157 / 8.436 |
| Identificator | A3 | 33/36 · 33/36 | 0.864 | 0.955 | 0.888 | 161.901 / 158.459 |
| Descriere | A1 | 3/36 · 3/36 | 0 | 0 | 0 | 18.052 / 7.574 |
| Descriere | A3 | 18/36 · 18/36 | 0.545 | 0.485 | 0.439 | 156.118 / 164.223 |

A1 cauta fraza intreaga literal. Cele 3 reusite cu descriere sunt abstineri. Diferenta A3 minus A1 pentru descrieri a fost +41.7 puncte procentuale, interval bootstrap descriptiv 95% [+16.7, +66.7]. Nu echivaleaza cu o comparatie intre agenti reali. Pentru A3, schimbarea interogarii a rezolvat cazul job, dar cautarea libera a pierdut alte rezultate. Analizati separat clasele de interogari in T12.

Referintele [hint](../../scripts/evaluation/baselines/hint.json) si [natural](../../scripts/evaluation/baselines/natural.json) fixeaza pragurile optionale pentru A3 la valorile masurate. Fiecare raport a fost regenerat identic din JSONL. Locatii si SHA-256 pentru verificare:

- Harness v2: 1c53061ff58c74f43d842dc67a7957ec82d8cdd27fca14221d36566ab9625476
- target/evaluation/8233ba4-v2-hint/runs.jsonl — 6f5ee49dc7bd452496a387ee0a8c889a2246fc027a401847a63accb51d7a38f7
- target/evaluation/8233ba4-v2-natural/runs.jsonl — bd678ee0effbb53a8bbf13158070bf6e98370078a274b49f24d29ae484b2ca45

## Observatii originale v1

| Varianta | Reusite la rece / la cald | MRR | Recall@10 | nDCG@10 | Apeluri medii | p50 rece / cald (ms) | p95 rece / cald (ms) |
|---|---|---:|---:|---:|---:|---:|---:|
| A0 fara cautare | 3/36 · 3/36 | 0 | 0 | 0 | 0 | 0.036 / 0.021 | 0.050 / 0.032 |
| A1 scanare text | 33/36 · 33/36 | 0.864 | 0.955 | 0.871 | 2.167 | 18.792 / 8.398 | 35.894 / 11.376 |
| A3 docdex_search | 33/36 · 33/36 | 0.864 | 0.955 | 0.888 | 2.167 | 158.106 / 155.047 | 207.356 / 245.238 |

12 cazuri sintetice, trei repetari, doua stari ale cache-ului, 360 randuri totale. 216 masuratori si 144 marcaje de indisponibilitate. Zero timeout-uri. A2 nu a avut client nativ controlabil. Binarul nu a anuntat docdex_task_context pentru A4. Nu sunt rezultate de CI sau de pe HEAD. A0 rezolva numai intrebarea fara rezultat. MRR foloseste primul fisier relevant inclusiv grade secundare. Cazul fara raspuns nu intra in mediile de ranking.

In toate cele sase cereri A3 pentru MissingJobKey, rangurile au fost 0, 3. Simulatorul a modificat prima aparitie in artifacts/report.json, in loc de worker/jobs.py. A1 are aceeasi eroare datorita ordinii alfabetice. Testul T08 ar trebui sa favorizeze sursa pentru acest task, pastrand accesul explicit la raport.

Diferenta medie A3 minus A1 la rece este +141.892 ms, interval descriptiv bootstrap 95% [130.132, 152.189]. La cald este +157.247 ms [147.550, 168.145]. Sunt incluse transportul pentru A3 si citirile locale, fara initializarea MCP. Indexarea separata a durat in medie 593.781 ms. Media memoriei rezidente dupa cererea calda a fost 43,298,702 bytes. A1 scaneaza doar 14 fisiere locale, deci nu extrapolam latenta la proiecte mari.

Estimarea diferentei de input a fost +0.333 unitati per caz [-2.250, 3.250] pentru ambele regimuri. Nu s-au rulat modele. Tokenii reali si costul sunt necunoscute. Un simulator cu instructiuni explicite de cautare si inlocuire nu estimeaza rata de succes a unui agent real.

## Reproducere

Urmeaza [instructiunile runnerului](../../scripts/evaluation/README.md). Protocolul de extindere este in [03](03-evaluation-framework.md). Rularea locala a folosit Windows 11 AMD64, Python 3.12.14, seed 42, buget 2000, timeout 10 s si simulator literal-edit-simulator-v1. Baza checkout-ului a fost 30e880d, cu harness-ul nou in working tree. Binarul auditului precede schimbarile de recuperare a sesiunilor MCP.

- Binar Docdex 0.2.103, commit 8233ba4316ead7f8380ffd892baaf528903781db, build 55ccd68b-f1f2-415d-a52c-ed8cc0fe22a8
- SHA-256 binar e99e6f2cb3621cddaf827a20b6ec889cfbd4e65f04a73aa6726511e124835406
- Digest harness 33d208fa3e9f78dfc0a89ad1d994f91b3e7535b5286d17ca539430e078b61d85
- Digest corpus 69ca547e652a42d0a826ae5bf66bb9237cb9ea2b7a58f276fd0eaf874f894495
- SHA-256 JSONL 321af06126a9411d8c878c3bc8e28eecf1e114f36dcb788d7cdaa44994e4f344

Datele brute locale si raportul complet sunt in target/evaluation/8233ba4-pilot, in afara Git. Regenerarea din runs.jsonl a produs acelasi SHA-256 pentru baseline.md si replay.md. Timpii si consumul vor varia la o noua executie. Verificarea workflow-urilor pe runner-ele gazduite ramane de efectuat.

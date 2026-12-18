# T13 · Împachetarea contextului sub buget

Raport istoric pentru prima implementare. Contractul corectat și dovezile noii validări sunt în [t13-remediation.md](t13-remediation.md).

## Contract verificat

În `POST /v1/chat/completions`, cererea de mai jos activează pachetul de fragmente locale. Fără `token_budget`, chat-ul păstrează răspunsul anterior.

```json
{
  "messages": [{"role":"user","content":"orchard"}],
  "docdex": {"compress_results":true,"max_web_results":0,"token_budget":256,"strict":true,"counter":"utf8_bytes"}
}
```

Bugetul acoperă JSON-ul serializat din `choices[0].message.content`, inclusiv `budget`, `evidence` și `dropped`. Pentru streaming se folosește conținutul reasamblat. Învelișul HTTP/OpenAI, cadrele SSE și estimările de utilizare ale chat-ului sunt separate. Pachetul selectează fragmentele din rezultatele căutării. Secțiunile opționale de profil, memorie, impact, simboluri și web ale formatului vechi nu intră în această reprezentare.

`utf8_bytes` numără fiecare octet UTF-8, iar `unicode_scalars` fiecare valoare scalară Unicode. Ambele sunt exacte pentru unitatea declarată. Nu reprezintă tokenizarea unui anumit LLM. Primul este implicit în absența modului strict. În mod strict trebuie specificat contorul. Erorile HTTP 400 sunt `unsupported_counter` pentru contor nesuportat sau absent în mod strict, `invalid_token_budget` pentru buget fără compresie și `budget_too_small` dacă nu încape structura obligatorie. Eroarea circulă în afara pachetului.

O apelare folosește rezultatele unei singure căutări. Gruparea cere aceeași cale și identitate de document, intervale valide și text comun identic pe liniile suprapuse. Sunt păstrate rangul cel mai bun și ordinea deterministă după cale, document, interval și text la egalitate. `lines` are capete inclusive și lipsește pentru rezumate sau coordonate neconfirmate. `truncated` indică scurtarea sursei sau a ferestrei. `dropped` numără ferestre omise integral după unire. O linie prea mare poate lăsa pachetul fără dovezi.

## Dovezi TDD

Politica folosită a fost `D:\work\tools\codex-skills\docs\test-driven-development.md`, SHA-256 `36310d2f19ef3d7fd7d6f4289d1c374e1267f42748b26d83ba40f164e4e14e8f`. Nu am modificat politica sau pragurile. Precondițiile au fost măsurate înainte de Red și sunt detaliate mai jos.

Toate rundele au folosit aceeași comandă prin `docdexd run-tests --repo D:/work/docdex`. Scriptul exact este în `test-command.txt` din arhiva locală. Fișierele JSON au numele rundelor și conțin comanda, codul de ieșire, stdout, stderr și durata în ms. Duratele includ compilarea.

```powershell
$env:CARGO_PROFILE_TEST_DEBUG='0'
$env:CARGO_PROFILE_DEV_DEBUG='0'
$env:CARGO_INCREMENTAL='1'
cargo test --offline --locked --lib -- api::v1::chat::tests orchestrator::budget_tests --nocapture
```

| Rundă | Secunde | Rezultat |
|---|---:|---|
| baseline | 503,905 | 14/14 în checkout înainte de schimbări |
| red1 | 50,336 | 14/15. Handlerul a emis 462 de octeți pentru limita 256 |
| green1 | 58,396 | E0277 la compilare, lipsea Debug pe Counter. Fără verdict funcțional |
| green1b | 115,689 | 15/15 cu aceleași aserțiuni. Fără refactorizare separată în acest ciclu |
| red2 | 47,331 | 16/18. Cinci ferestre în loc de două și coordonate absente în loc de [7,11]. Bugetul imposibil a trecut din prima ca efect al rezervării metadatelor, deci este caracterizare |
| green2 | 50,962 | 18/18 după unire și actualizarea intervalelor |
| refactor2 | 92,094 | 18/18 după extragerea unirii și căutare binară pe capetele de linie |
| red3 | 62,762 | 18/20. Intrarea null s-a oprit la deserializare. Probă insuficientă pentru modul strict |
| red3b | 48,810 | 18/20. Am omis câmpul absent și am repetat pe aceeași implementare. HTTP 200 în loc de 400 fără contor strict, 500 în loc de 400 pentru generare cu buget |
| green3 | 97,722 | 20/20 după validarea opțiunilor înainte de căutare |
| refactor3 | 45,527 | 20/20 după simplificarea citirii opțiunilor și formatare |

### Evaluarea funcționalității

Numărări independente pe 600 de linii cu CRLF, diacritice, emoji, ghilimele și backslash. Zero depășiri. Aceleași valori după refactorizare.

| Contor | 256 | 2.000 | 8.000 |
|---|---:|---:|---:|
| utf8_bytes | 245 | 1.989 | 7.996 |
| unicode_scalars | 256 | 1.996 | 7.981 |

Testul handlerului cu repo criptat verifică separat pachetul de pe ruta reală. Testele unitare verifică suprapuneri tranzitive, incluziune, permutarea intrării, documente distincte și coordonatele după trunchiere. Validarea este limitată la aceste suprafețe. Nu s-a rulat întreaga suită Rust.

### Evaluarea politicii

Ciclurile au separat eroarea de serializare de pierderea coordonatelor. Primul test pe handler a trecut după ce căutarea a furnizat un fragment scurt. Testul suplimentar cu 600 de linii a verificat efectiv reducerea sub buget. Repetarea Red după corectarea intrării a prevenit confundarea unei erori de deserializare cu răspunsul API dorit. Costul măsurabil este timpul rundelor, inclusiv compilarea și încercările nereușite. Nu există un experiment fără TDD care să permită estimarea costului incremental. Consumul și tariful agentului nu au fost disponibile.

Rundele Rust de la primul Red până la refactorizarea finală au durat în total 669,629 s. Cu baseline au fost 1.173,534 s. Comenzile de prevalidare și compilarea finală sunt separate. Timpii concurenți nu se adună pentru estimarea duratei sesiunii.

### Executabil final

`cargo build --offline --locked --bin docdexd` a reușit în 152,69 s, cu avertismente inclusiv copiere în loc de hard link în cache. Cu DOCDEX_TEST_BINARY setat la target/debug/docdexd.exe, `python -B -m unittest discover -s scripts/evaluation -p test_surfaces.py -v` a trecut 10/10 în 37,241 s. `python -B target/t13-audit/http_probe.py` a verificat opt cereri HTTP într-un repo temporar cu opt documente. La 256/2.000/8.000, pachetele au folosit 246/1.988/4.189 octeți și 256/1.980/3.618 valori scalare. Cele două cereri cu limita 1 au primit HTTP 400 și budget_too_small. SHA-256, build și generația sunt în http.json. Verificările rustfmt pe fișierele schimbate și git diff --check au trecut.

## Verificări înainte de implementare

15 decembrie 2026, Windows 11, Intel Family 6 Model 158, 8 procesoare logice. La pornire HEAD era 2052c15, cu cinci fișiere în staging (docs/http_api.md, scripts/evaluation/{daemon,test_surfaces}.py, src/index/documents.rs și src/search/mod.rs) și skill-ul local docdex-clean-builds neurmărit. În timpul măsurătorilor cele cinci fișiere au intrat în f39608b. Bugetele și chat-ul au rămas identice. Candidatul izolat rămâne 2052c15. T09 este prezent prin b99e4c6, inclusiv ranguri, motive și omisiuni verificate prin HTTP și MCP.

Sursele celor patru executabile provin din arhive Git curate. Comanda pentru fiecare a fost `cargo build --offline --locked --bin docdexd --manifest-path target/t13-audit/<rev>/Cargo.toml`, cu CARGO_TARGET_DIR setat la target absolut, CARGO_PROFILE_DEV_DEBUG=0, CARGO_INCREMENTAL=0. Durate în ordine 287,72 / 289,69 / 210,67 / 252,22 s. Fără instalare. Arhivele nu conțin .git, de aceea git_commit intern este indisponibil. Originalul nu are build-info sau ranking generat. Celelalte folosesc on. T08 și originalul nu raportează generația.

Date brute locale în `target/t13-audit/`. Pentru fiecare revizie, `python -B target/t13-audit/audit.py <rev>` folosește checkout.py și daemon.py din checkout, câte un index temporar pe proiect, web și memorie dezactivate. 60 de întrebări pe proiect, câte 15 pentru simbol, cale, stack trace și descriere. Fișierele *-cases.json păstrează selecția, `<rev>-<proiect>.json` conține ID, clasă, rang (0 pentru absent), latență și tokeni pentru fiecare caz. Amprentele Git tree identifică corpusurile curate. SHA-256 evaluator și versiuni de mai jos.


Evaluator 1644edda0e910cff2fbec94434a3f6f935e44662f08ecbec3c1d788b87fbf35e

-  9d7d88caef9da271c3a696288d8190ab9f78786a · SHA-256 4653d663f27ca97af1232ef133c6367c7d3d809d201e62c8f864c05015102300 · build absent

-  69f5690751d2a1a3f3c8723f826598b06ee804f1 · SHA-256 bcadace5094d88a5642b44544653f76162d851700c7ce2f709ff5287645343e7 · build ede74365-ffae-4686-a5ad-461ee32f8a13

-  b99e4c6fbd1380bbdcdd648689325d793393fc56 · SHA-256 9e8e67d0d5762474417108fd2906c9fa223491224435fedbdf3cf2ca76b285cf · build 95bf6c04-ea1d-414c-819d-f4a1ca5ae86c

-  2052c15865c30777db18e671470fd7838695b0f8 · SHA-256 94522ffbb2c0f283fb4c59dd6620db1195ad94f076fec753b135bd1923f684df · build f112e0b8-6a62-46a7-a983-90b2f1bced4a

### Rezultate

Latențe în ms, p50/p95/p99 prin rangul cel mai apropiat superior. Rece înseamnă prima trecere pentru fiecare k, cald înseamnă repetare în același daemon. Nu am golit cache-ul OS și k=10 urmează după k=8. Compilări și indexări concurente afectează timpii. CPU în secunde pentru indexare și daemon separat, RAM maximă în MiB din PeakWorkingSetSize. Tokenii reprezintă media pe sarcină a rezultatului MCP compact reserializat cu tokenizare pe octeți UTF-8, fără transport. Nu estimează factura unui model. Regresiile compară fiecare rang cu varianta precedentă la același k. Toate variantele au anunțat și returnat 10 rezultate pe cel puțin un caz.

#### Docdex

HEAD 2052c15865c30777db18e671470fd7838695b0f8 · tree b0d08175da9533e2c6c2e53fb8fa14e479954f08 · întrebări 0ecfe3f76c7c113500a4ec34a57fb2e8c7ebd2bdb9934910300f611463d3172a

| Versiune | Generație | Index s / MiB | CPU s | RAM MiB |
|---|---|---|---|---|
| 9d7d88c | — | 352.75 / 420.3 | 133.59 / 12.25 | 73.7 |
| 69f5690 | — | 385.21 / 420.3 | 130.48 / 33.88 | 91.1 |
| b99e4c6 | 2f4c1e29-77d2-41e6-a1f6-39a5e30affda | 648.32 / 420.3 | 131.78 / 21.22 | 77.1 |
| 2052c15 | 71297532-e42d-43e8-ac1e-dbee25c4dbb3 | 751.02 / 420.3 | 130.33 / 20.48 | 79.3 |

| Versiune | k | MRR | Regresii | Rece | Cald | Tokeni cald |
|---|---|---|---|---|---|---|
| 9d7d88c | 8 | 0.6734 | — | 71.1/293.5/440.0 | 66.6/171.7/202.5 | 14228 |
| 9d7d88c | 10 | 0.6749 | — | 69.3/415.0/517.4 | 95.9/433.5/542.4 | 16458 |
| 69f5690 | 8 | 0.7067 | 0 | 200.4/1469.1/2138.0 | 129.3/951.9/2679.0 | 10923 |
| 69f5690 | 10 | 0.7086 | 0 | 173.8/1064.8/2370.7 | 331.9/959.3/1140.7 | 12662 |
| b99e4c6 | 8 | 0.8732 | 0 | 157.8/665.9/5045.6 | 123.1/457.7/1507.0 | 12373 |
| b99e4c6 | 10 | 0.8732 | 0 | 150.8/934.2/8025.2 | 126.8/428.6/7466.2 | 14174 |
| 2052c15 | 8 | 0.8732 | 0 | 82.4/208.6/2703.3 | 79.3/164.7/934.2 | 13003 |
| 2052c15 | 10 | 0.8732 | 0 | 81.3/186.0/256.5 | 82.9/158.7/553.6 | 14857 |

Candidat, aceeași interogare în ms, implicit / verificare worktree / repetare cu cache, câte o observație 275.12 / 642.86 / 273.09 .

#### rm-refresh

HEAD 9001eff9707eb018fc2dcbbdb0e0ccc35c38a1bc · tree 888995191f38e669fb0a3b4c6bc99c00dc10c44f · întrebări 1305667b755e20ee2838bc475bd17d6bdcdb20832e934c6178bfc8e4465da8bf

| Versiune | Generație | Index s / MiB | CPU s | RAM MiB |
|---|---|---|---|---|
| 9d7d88c | — | 485.8 / 397.2 | 96.69 / 16.12 | 92.8 |
| 69f5690 | — | 706.62 / 397.7 | 96.58 / 36.75 | 100.9 |
| b99e4c6 | aab3e50d-2eef-48ad-9dfe-7fe33a30958e | 510.59 / 397.9 | 91.66 / 19.05 | 101.0 |
| 2052c15 | fe6f3f3b-e1aa-40db-b5c0-c67133a9bc1e | 313.19 / 399.4 | 82.61 / 20.88 | 102.3 |

| Versiune | k | MRR | Regresii | Rece | Cald | Tokeni cald |
|---|---|---|---|---|---|---|
| 9d7d88c | 8 | 0.4742 | — | 52.5/306.2/1460.0 | 92.2/306.6/1158.3 | 16698 |
| 9d7d88c | 10 | 0.476 | — | 80.8/367.9/1200.8 | 75.4/343.3/678.8 | 19418 |
| 69f5690 | 8 | 0.5587 | 0 | 108.7/923.5/6597.7 | 106.9/710.6/967.5 | 13135 |
| 69f5690 | 10 | 0.5603 | 1 | 125.2/1142.2/6810.3 | 111.0/878.6/5409.6 | 15445 |
| b99e4c6 | 8 | 0.7595 | 0 | 74.6/161.8/721.1 | 63.2/142.7/784.0 | 14578 |
| b99e4c6 | 10 | 0.7595 | 0 | 69.9/153.8/942.9 | 69.9/137.6/912.4 | 16958 |
| 2052c15 | 8 | 0.7595 | 0 | 69.4/112.9/1174.8 | 68.9/164.5/685.2 | 15214 |
| 2052c15 | 10 | 0.7595 | 0 | 69.1/129.9/748.8 | 72.3/159.6/748.0 | 17656 |

Candidat, aceeași interogare în ms, implicit / verificare worktree / repetare cu cache, câte o observație 284.07 / 1782.17 / 227.21 .

### Validare izolată

- `python -B target/t13-audit/precision.py 9d7d88c 69f5690 b99e4c6 2052c15` a dat în fiecare variantă 1/1 simbol corect (orchardAlpha) și 1/1 muchie corectă (use.js → a/item.js, fără b/item.js). ./missing.js apare în diagnostics. Eșantionul minim verifică mecanismul. Fișierul asset.sqlite nu are parser, iar referința din note.md e literal_hint în validation.json.
- Cu DOCDEX_TEST_BINARY setat la candidatul izolat, `python -B -m unittest discover -s target/t13-audit/2052c15/scripts/evaluation -p test_surfaces.py -v` a trecut 9/9 în 69,656 s, inclusiv T09, editare locală, publicare parțială, CSV/TSV multilinie, coordonate și excluderi. Rularea directă a fișierului nu a executat teste.
- Două probe live au fost neconcludente pentru editarea cu dimensiune și timp păstrate. Prima a schimbat generația, a doua a întâlnit head_timeout și generation_changed. Am păstrat ambele în validation-watcher.json și validation.json. Pe arhiva candidatului, prin run-tests, `cargo test --offline --locked --manifest-path target/t13-audit/2052c15/Cargo.toml --lib -- same_timestamp_and_size_are_verified_without_watcher search_freshness_observes_head_after_publication interrupted_gitless_generation_stays_partial_until_rebuilt --nocapture` a trecut 3/3 în 384,749 s cu compilare. Aceste teste controlează publicarea și separă metadatele de verificarea octeților.

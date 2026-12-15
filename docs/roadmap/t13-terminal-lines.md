# T13 — linii goale terminale și benchmark BPE

Remedierea păstrează limitele tuturor liniilor complete, inclusiv cele goale de la sfârșitul fragmentului. Limita egală cu lungimea întregului fragment este exclusă deoarece candidatul integral a fost deja încercat. Intervalele LF și CRLF rămân corecte. Criteriile T13 din roadmap și politica TDD nu sunt modificate.

## Red → Green → Refactor

Testul `terminal_blank_lines_keep_a_fitting_complete_prefix` folosește un fragment cu `code` și 300 de linii goale terminale, în variante LF și CRLF, cu buget 256 și fiecare dintre cele patru contoare. Cere păstrarea unui prefix complet, interval corect, marcaj de trunchiere, zero ferestre eliminate și încadrarea JSON-ului în buget.

Red a fost executat înaintea modificării algoritmului. Testul a eșuat la `code prefix must be retained`, iar celelalte 28 de teste au trecut. Sursa inițială este păstrată în `target/t13-audit/terminal-before.rs`.

Green schimbă numai construirea limitelor candidate. Eliminarea tuturor separatorilor terminali prin `trim_end_matches` a fost înlocuită cu enumerarea liniilor și excluderea limitei integrale deja testate. Aceeași comandă și aceleași aserțiuni au trecut, 29/29.

După Green, măsurătorile selecției au primit contoare locale firului, exclusiv sub `cfg(test)`, și un modul separat de benchmark. Nu a fost justificată o altă schimbare a algoritmului. Reverificarea a trecut cu 29 de teste și un benchmark omis implicit. Benchmarkul este o caracterizare de performanță executată separat, fără prag nou de acceptare și fără un Red artificial.

Comanda comună pentru toate cele trei etape, prin `docdexd run-tests --repo D:/work/docdex`, este `cargo test --offline --locked --lib -- api::v1::chat::tests orchestrator::budget --nocapture`. Mediul și comenzile exacte sunt în arhiva de dovezi.

| Etapă | Rezultat | Durată ms, inclusiv compilare |
|---|---|---:|
| Red | 28 trecute, 1 eșuat relevant | 227447 |
| Green | 29 trecute | 64702 |
| Verificare după instrumentare | 29 trecute, 1 benchmark omis | 120308 |

## Benchmark

`src/orchestrator/budget_bench.rs` măsoară `pack_context`, cu tokenizatoarele reale `cl100k_base` și `o200k_base` din `tiktoken-rs =0.12.1`, plus comparatorul UTF-8. Matricea are 54 de cazuri, cu 1/8 fragmente, 16/64/200 linii per fragment și bugete 64/256/2000. Fiecare fragment conține linii scurte `x\n`; aceasta expune costul verificării mai multor prefixe. Benchmarkul nu reprezintă un corpus general de cod.

Fiecare caz are două apeluri de încălzire și 25 de probe cronometrate. Inițializarea tokenizatoarelor și verificările rezultatului sunt în afara intervalului cronometrat. Se păstrează fiecare durată, p50/p95, numărul de prefixe încercate, serializările și tokenizările per apel, cantitatea de context selectată, bugetul exact și hashurile surselor/datei de intrare. Rezultatul fiecărei probe trebuie să coincidă cu rezultatul de încălzire, iar numărul operațiilor trebuie să fie stabil.

Compilarea folosește profil optimizat cu `opt-level=3`, LTO dezactivat, 16 unități de generare și două joburi Cargo. Benchmarkul se execută cu un singur fir de test și `debug_assertions=false`. Instrumentarea adaugă cost și există zgomot de sistem. Valorile nu sunt latențe de producție sau măsurători ale întregului API; nu măsoară alocările ori RSS. Același buget numeric are unități diferite pentru UTF-8 și BPE, deci timpii trebuie citiți împreună cu rezultatul selectat.

Prima compilare optimizată a eșuat după 925872 ms cu `rustc-LLVM ERROR: IO failure on output stream: no space on device`. Aceasta este o eroare de mediu, fără clasificare Red/Green. Jurnalul este păstrat ca `terminal-bench-build-nospace.json`. Skill-ul `docdex-clean-builds` a verificat calea `D:\work\docdex\target\debug`, ignorarea Git, absența legăturilor și conținutul regenerabil. Verificarea proceselor pe gazdă a confirmat absența Cargo/rustc și daemonul instalat separat. Curățarea a eliberat 18,42 GiB, rămânând 18,42 GiB liberi imediat după operație. Dovezile din `target/t13-audit` și artefactele release au fost păstrate.

Reluarea compilării a reușit în 551483 ms. Executabilul este `target/release/deps/docdexd-4517f853ab5ba8d6.exe`, build ID `90087e8f-5d02-4e18-a73d-9f25ebd2bb67`, compilat din HEAD `7ca6eab297049923415d1720d9a8407dca498706` plus modificările locale. Hashul sursei `budget.rs` este `2869afde8b5e87790116a91320fc6884528f15464581bb2b9b70bf0dd6ae9dd3`; hashul benchmarkului este `fbcb0f891a5ad1ded19a009609175d6575af902895cad13ff44ac5480af2d9a4`.

Benchmarkul explicit a trecut, un test, în 29737 ms prin runner, cu 54 de cazuri și 1350 de probe. Verificarea ulterioară a confirmat dimensiunile matricei, 25 de probe pe caz, profilul optimizat, identitatea surselor, bugetele exacte și contoarele de operații. Mașina raportează Windows x86_64, opt procesoare logice, `Intel64 Family 6 Model 158 Stepping 13, GenuineIntel`, rustc 1.97.0.

Cele mai mari p95 observate pentru fiecare contor sunt toate la 8 fragmente × 200 de linii, buget 2000. Timpii sunt per apel `pack_context`, în milisecunde.

| Contor | p50 ms | p95 ms | Prefixe încercate | Serializări / tokenizări | Fragmente / linii păstrate | Buget folosit |
|---|---:|---:|---:|---|---|---:|
| cl100k_base | 289,555 | 319,185 | 659 | 669 / 669 | 5 / 938 | 2000 |
| o200k_base | 198,605 | 219,433 | 660 | 670 / 670 | 5 / 937 | 1999 |
| utf8_bytes | 0,787 | 0,828 | 54 | 192 / 0 | 3 / 575 | 1998 |

Măsurătorile confirmă un cost substanțial pentru selecția exhaustivă BPE pe această matrice. Ele nu stabilesc o limită generală pentru alte intrări. Strategia corectă în absența monotoniei este păstrată; optimizarea suplimentară nu face parte din această remediere.

Datele brute și tabelul tuturor cazurilor sunt în `target/t13-audit/terminal-benchmark.jsonl` și `terminal-benchmark.csv`; jurnalul runnerului este `terminal-benchmark.json`. Scripturile `terminal-bench-build.ps1`, `terminal-benchmark.ps1` și `terminal-summarize.py` păstrează comenzile exacte și verificarea datelor. Comanda executabilului este `--exact orchestrator::budget::bench::bpe_selection_benchmark --ignored --nocapture --test-threads=1`, cu `DOCDEX_T13_BENCH_SAMPLES=25`, prin `docdexd run-tests`.

Suma duratelor înregistrate pentru Red, Green, reverificare, cele două compilări optimizate și benchmark este 1919549 ms, adică 31 min 59,549 s. Include compilări și eșecul de disc; nu reprezintă timp CPU și nici timpul total al conversației. Costul monetar și consumul facturabil de tokeni ai asistentului nu sunt expuse. Nu sunt raportate economii din delegare.

Arhiva `T13-terminal-lines-evidence.zip` din directorul de vizualizări al sesiunii conține jurnalele, comenzile, probele brute, raportul, sursele finale, sursa de la Red, diferențele și manifestul SHA-256, inclusiv hashul executabilului. Executabilul mare rămâne local în `target/t13-audit/terminal-benchmark-tests.exe`.

## Evaluare separată

Funcționalitatea repară pierderea prefixului valid pentru fragmente cu linii goale terminale. Reverificarea include testele existente pentru ambele BPE, bugete 256/2000/8000, JSON final, SSE, multibyte și bugete imposibile. Întreaga suită Rust nu a fost executată.

Politica TDD a fost utilă pentru reproducerea pierderii de context înaintea schimbării și pentru verificarea remedierii minime. Costul ei observabil include cele trei rulări și compilările lor. Benchmarkul oferă o caracterizare suplimentară; nu dovedește o accelerare față de versiunea anterioară. Dovezile acestui ciclu nu repară retroactiv lacunele TDD documentate în rapoartele precedente.

Docdex a furnizat căutare, deschidere, simboluri, impact, diagnostice și trasă DAG pentru modulul existent. Fișierul nou de benchmark a avut inițial `missing_index`; ingestia țintită și citirea ulterioară a simbolurilor au reușit. Verificările `rustfmt --check` și `git diff --check` au trecut pentru fișierele Rust ale acestei remedieri. Politica păstrează SHA-256 `36310d2f19ef3d7fd7d6f4289d1c374e1267f42748b26d83ba40f164e4e14e8f`.

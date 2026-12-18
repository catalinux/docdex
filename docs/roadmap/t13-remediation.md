# T13 · Remedierea tokenizării și serializării finale

Observațiile rămase din review sunt tratate în [t13-followup.md](t13-followup.md), cu probele și costurile etapei ulterioare.

Validare din 15 decembrie 2026. Criteriile din 13-implementation-backlog.md și politica TDD externă rămân neschimbate. Raportul t13-validation.md descrie implementarea anterioară și măsurătorile ei istorice.

## Comportament

Codificările BPE cl100k_base și o200k_base folosesc tiktoken-rs fixat la 0.12.1, cu vocabularul inclus în bibliotecă și instanțe singleton. Nu necesită rețea la execuție. Testele folosesc instanțe construite separat și numără octeții returnați de handler.

token_budget limitează întregul corp JSON al răspunsului cu succes. Pentru stream=true limitează concatenarea tuturor cadrelor SSE, inclusiv metadata și marcajul DONE. Headerele HTTP nu fac parte din corp. Erorile budget_too_small circulă în afara pachetului. Se păstrează câmpurile obligatorii și se elimină linii complete sau ferestre întregi până când serializarea finală încape. Măsurarea și livrarea SSE folosesc aceeași funcție de serializare.

Contoarele utf8_bytes și unicode_scalars sunt păstrate pentru compatibilitate. Câmpul lor intern budget.used continuă să descrie pachetul intern. Pentru BPE acel câmp este omis, evitând un număr care își schimbă propria tokenizare. Garanția limitei vine din numărarea corpului final. Câmpul exterior usage rămâne estimarea istorică după whitespace și nu trebuie folosit ca măsurare BPE exactă.

## Dovezi TDD

Datele brute sunt în target/t13-audit/fix-*.json. Fiecare jurnal conține comanda reală, argumentele, codul de ieșire, durata, stdout și stderr. Rularea se face prin docdexd run-tests, cu cargo test --offline --locked --lib, filtrele api::v1::chat::tests și orchestrator::budget_tests, și --nocapture. Sunt folosite CARGO_PROFILE_TEST_DEBUG=0, CARGO_PROFILE_DEV_DEBUG=0 și CARGO_INCREMENTAL=1.

- fix-red1 a ajuns la handler. cl100k_base a primit HTTP 400 unsupported_counter în loc de 200.
- fix-red2 a demonstrat depășirea corpului exterior pentru limita 256. Testul vechi număra doar conținutul extras.
- fix-red3 și fix-red4 au repetat eșecul envelopei înainte de corecția ei, inclusiv după adaptarea testului vechi și trecerea la octeții efectiv livrați. BPE era deja verde.
- fix-green1 a trecut 22 de teste după aplicarea limitei corpului JSON complet.
- fix-stream-red și fix-stream-red2 au caracterizat cazuri SSE care încăpeau deja. Prima rulare a avut o eroare izolată de acces la fișier. Aceasta nu demonstrează Red și a dispărut la repetare.
- fix-stream-red3 a trecut cu fixture-ul de opt documente. Nici acesta nu este Red.
- fix-stream-red4 a folosit o fereastră lungă pe traseul de împachetare și livrare. A demonstrat 982 de octeți SSE pentru limita 800.
- fix-stream-green a trecut aceleași 25 de teste după măsurarea cadrelor finale.
- fix-refactor a trecut 25 de teste după extragerea reducerii ferestrei, redenumire și formatare.
- fix-final adaugă caracterizarea bugetelor BPE imposibile, 0 și 1, pentru ambele codificări. Comportamentul exista deja și nu este prezentat drept un ciclu Red nou.

Testele 256/2.000/8.000 sunt executate cu ambele codificări pe JSON și SSE. Fixture-urile includ emoji, diacritice, escaping și linii CRLF. Rangurile, unirea intervalelor și verificările existente de autorizare rămân în suita focalizată.

## Evaluare

Funcționalitatea măsoară acum reprezentarea livrată, inclusiv învelișul exterior. Pentru o envelopă obligatorie prea mare se răspunde explicit cu budget_too_small. Suitei complete Rust nu i se atribuie un rezultat din aceste filtre.

Politica TDD a fost utilă în separarea tokenizării, envelopei JSON și cadrelor SSE. Testele care au trecut din prima au fost păstrate drept caracterizare. Lacunele istorice de test-first rămân în raportul anterior și nu sunt rescrise retrospectiv. Nu există un experiment fără TDD care să permită estimarea costului său incremental.

Costurile disponibile sunt duratele comenzilor, inclusiv compilarea. Consumul și tariful modelului nu sunt expuse în sesiune. Dependența și actualizările tranzitive sunt fixate în Cargo.lock.

Împachetarea poate serializa repetat candidații și poate omite mai mult conținut decât un optimizator global. Nu există o garanție de utilizare maximă a bugetului sau un benchmark de producție. Limita exactă este verificată după selecție, fără a presupune monotonie pentru costul final BPE.

## Rezultatele comenzilor

Prima rulare fix-final a fost blocată de modulul concurent pdf_text încă absent. După crearea lui, fix-workspace-final a trecut 26/26 în checkout-ul curent. Separat, fix-isolated-final a trecut 26/26 pe HEAD 208df97cf6a78427a10200e0e2838a90deb74651 plus cele cinci fișiere T13. Hash-urile lor coincid. Toate duratele de mai jos includ compilarea și eventual așteptarea Cargo.

Verificările rustfmt și git diff --check pe fișierele T13 au trecut. Politica TDD păstrează SHA-256 36310d2f19ef3d7fd7d6f4289d1c374e1267f42748b26d83ba40f164e4e14e8f.

Ultima rulare a măsurat JSON cl100k_base 204/204/205 și o200k_base 197/201/200 tokeni la limitele 256/2.000/8.000. Pentru SSE s-au măsurat 232/958/958 și 227/872/872. ID-urile și timpii din metadata explică variațiile între rulari.

| Rundă | Cod | Durată ms |
|---|---:|---:|
| fix-final | 101 | 83622 |
| fix-green1 | 0 | 113808 |
| fix-isolated-final | 0 | 263379 |
| fix-red1 | 101 | 250674 |
| fix-red2 | 101 | 141277 |
| fix-red3 | 101 | 200371 |
| fix-red4 | 101 | 94796 |
| fix-refactor | 0 | 124818 |
| fix-stream-green | 0 | 163228 |
| fix-stream-red | 101 | 113107 |
| fix-stream-red2 | 0 | 110836 |
| fix-stream-red3 | 0 | 99786 |
| fix-stream-red4 | 101 | 112902 |
| fix-workspace-final | 0 | 434987 |

Suma duratelor comenzilor este 2307591 ms. Include compilări și așteptări, deci nu reprezintă timpul exclusiv CPU sau costul incremental al TDD.


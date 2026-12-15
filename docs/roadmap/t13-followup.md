# T13 · Observațiile rămase din review

Politica externă test-driven-development.md și criteriile din roadmap sunt păstrate. Această etapă tratează presupunerea de monotonie BPE, ramura vacuă din testul ferestrei lungi și duplicarea regulilor pachetului între orchestrator și chat.

## Caracterizare înaintea modificării

remaining-baseline.json a trecut 27/27 teste înaintea modificării selecției sau a transportului. Testul nou verifică exhaustiv toate capetele de linie pentru două codificări BPE, patru tipuri de text și 90 de bugete. Compară prefixul ales de implementare cu cel mai lung prefix care încape după serializare.

Testul ferestrei lungi cere acum explicit succesul pentru fiecare fixture, apoi numără întregul flux SSE. El nu mai poate trece prin omiterea aserțiunilor când împachetarea returnează false.

Ambele verificări au trecut din prima. Nu există un Red funcțional nou în aceste date. Politica permite caracterizarea înaintea unei refactorizări care păstrează comportamentul și interzice provocarea artificială a unui eșec. Dovezile sunt raportate ca atare.

## Izolare

Prima verificare a refactorizării a fost blocată de schimbări concurente din suportul CSS, care declarau un modul și o dependență încă indisponibile la compilare. Modificările concurente sunt păstrate.

Validarea continuă în target/t13-remaining-source, creat din HEAD 208df97cf6a78427a10200e0e2838a90deb74651, cu manifestul și lockfile-ul T13 salvate înaintea schimbărilor CSS și cu cele trei fișiere Rust T13 curente. Două încercări au pornit înainte de încheierea copierii și au eșuat la configurare. Aceste rezultate nu sunt Red sau Green și sunt păstrate în jurnalele de pregătire.

## Dovezi și costuri

Jurnalele target/t13-audit/remaining-*.json păstrează comanda, argumentele, codul de ieșire, durata, stdout și stderr. Runnerul este docdexd run-tests, cu cargo test --offline --locked --lib, filtrele api::v1::chat::tests și orchestrator::budget, și --nocapture. Copia izolată adaugă --manifest-path target/t13-remaining-source/Cargo.toml și CARGO_TARGET_DIR absolut.

Duratele includ compilarea și așteptările. Nu reprezintă timpul exclusiv CPU. Tariful modelului și consumul facturabil nu sunt disponibile.

## Rezultat

Selecția prefixelor BPE verifică limitele de linie de la cea mai lungă spre cea mai scurtă și se oprește la primul candidat care încape. Nu folosește un predicat presupus monoton. Căutarea binară rămâne exclusiv pentru octeți și scalari Unicode. Oracolul exhaustiv a trecut atât înainte, cât și după această refactorizare.

Pachetul are acum un singur model tipizat, cu deserializare, serializare și reducere în orchestrator. Chat-ul folosește același model și nu mai reproduce regulile prin indexarea unui serde_json::Value. Metadatele intervalelor și numărul ferestrelor eliminate sunt actualizate în același loc. Serializarea finală păstrează ordinea câmpurilor folosită anterior de reprezentarea Value.

Măsurarea unui candidat BPE intern folosește o singură tokenizare. Rendererul final BPE serializează pachetul fără să îi numere din nou separat tokenii. Verificarea bugetului numără întregul corp JSON sau toate cadrele SSE.

Testul nou de performanță a furnizat un Red autentic. Pentru o fereastră cu 1.024 de linii, epuizarea prin reduceri succesive necesita 1.024 de pași, peste limita internă de ceil(log2(L)) + 1 verificată de test. Celelalte 27 de teste au trecut în aceeași rundă. După schimbare sunt necesari 11 pași, deci cel mult 12 măsurări finale pentru epuizarea acelei ferestre. Această limită numără operații și nu introduce un prag de latență în criteriile roadmap-ului.

Reducerea finală păstrează jumătate din liniile ferestrei la fiecare pas și apoi verifică reprezentarea completă. Strategia poate păstra mai puțin context decât verificarea fiecărui prefix. Ea nu deduce costul candidaților netestați din costul unui alt candidat BPE. Se păstrează liniile complete, intervalele și ordinea ferestrelor. Selecția inițială a prefixului BPE rămâne exhaustivă în cel mai rău caz, deoarece verifică cel mai lung prefix care încape.

După refactorizarea modelului comun, prima rulare a avut o eroare izolată de acces la fișier. Repetarea cu același executabil compilat, SHA-256 f9c12e4d8b6da509b2ffda30227eb1d7678eafac32c0b0c04fe59e1072c08721, a trecut 27/27. Eroarea nu a fost clasificată drept Red funcțional. Verificarea finală după optimizarea reducerii a trecut 28/28, inclusiv bugetele 256/2.000/8.000 cu ambele BPE pe JSON și SSE.

Nu a fost necesară o refactorizare suplimentară după Green-ul optimizării. Logica se află deja în modelul comun. Politica cere un beneficiu concret înaintea unei refactorizări.

Sursele Rust T13 din checkout coincid prin SHA-256 cu cele testate în copia izolată. Verificările rustfmt și git diff --check au trecut pentru aceste fișiere. Modificările concurente CSS/PDF nu sunt incluse în această validare. Întreaga suită Rust nu a fost rulată. Fișierul politicii păstrează SHA-256 36310d2f19ef3d7fd7d6f4289d1c374e1267f42748b26d83ba40f164e4e14e8f, iar cele trei documente normative ale roadmap-ului nu au diferențe în această etapă.

## Rezultatele rundelor

| Rundă | Cod | Durată ms |
|---|---:|---:|
| remaining-baseline | 0 | 259855 |
| remaining-selection-refactor | 101 | 291703 |
| remaining-selection-isolated | 0 | 824240 |
| remaining-isolation-setup-failure | 101 | 1049 |
| remaining-isolation-setup-failure2 | 101 | 1728 |
| remaining-packet-refactor | 101 | 202577 |
| remaining-packet-repeat | 0 | 21341 |
| remaining-performance-red | 101 | 95237 |
| remaining-performance-green | 0 | 206378 |

Suma duratelor rundelor este 1.904.108 ms (31 min 44,108 s), incluzând compilări, erori de pregătire și așteptări Cargo. Compilările concurente împiedică atribuirea diferențelor de timp exclusiv algoritmului.

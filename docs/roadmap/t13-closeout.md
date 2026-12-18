# T13 — checklist de inchidere

## Stare

Observatia DES-01 privind documentatia HTTP este remediata in [contractul Chat](../http_api.md#exact-response-budgets). Criteriile normative si politica TDD externa sunt neschimbate. [Issue #2](https://github.com/catalinux/docdex/issues/2) si [PR draft #3](https://github.com/catalinux/docdex/pull/3) au fost create. PR-ul publica toate modificarile aprobate de utilizator, cu commituri T13 distincte. Merge-ul, CI complet si instalarea nu sunt prezentate drept finalizate.

| Cerinta din definitia comuna de finalizare | Stare | Dovada |
| --- | --- | --- |
| Stare repo, cautare, simboluri, impact si limitele grafului | Verificat | [Preconditii si comparatie izolata](t13-validation.md); verificarile Docdex ale remedierilor sunt descrise in [raportul recent](t13-terminal-lines.md). |
| Dependenta T09 | Verificata | Prevalidarea din t13-validation identifica b99e4c6 si testele HTTP/MCP pentru provenienta, ranguri si motive. |
| Manifestul candidatului si identificarea binarului | Pastrat | `terminal-manifest.json`, `terminal-rustc.txt`, `terminal-cargo.txt` si manifestul suplimentar `closure-manifest.json` din arhiva de inchidere. |
| Test pozitiv si negativ | Verificat | Cele 29 de teste focalizate, inclusiv bugetele 256/2000/8000 cu doua BPE, JSON/SSE si bugetele imposibile; jurnalele terminal-green/refactor si rapoartele precedente. |
| Inainte/dupa si Red → Green → Refactor | Pastrat, cu limite istorice explicite | Sursa de la Red, patchurile si jurnalele originale sunt pastrate. [Ultimul ciclu functional](t13-terminal-lines.md) are Red relevant, Green 29/29 si reverificare. Istoricul nu este redenumit retroactiv integral test-first. |
| Documentatia HTTP | Remediat | Exemplu parsabil, optiuni, contoare, domeniul masurarii, formatul pachetului si erori; testul `scripts/evaluation/test_chat_docs.py`. |
| Capabilitati | Aplicabilitate verificata | Aceasta etapa documenteaza optiunile endpointului Chat existent. Nu introduce un tool MCP sau un flux optional nou, deci nu adauga un flag de capabilitate. Valorile acceptate sunt enumerate in contractul HTTP. |
| Impact asupra compatibilitatii | Documentat | Sectiunea urmatoare. |
| Rollback | Plan documentat; neexecutat | Sectiunea Rollback. Nu s-a instalat sau activat un binar T13 in aceasta etapa. |
| Issue cu dovezile atasate sau legate | Publicat | [Issue #2](https://github.com/catalinux/docdex/issues/2), [manifest](evidence/t13/closure-manifest.json), [costuri](evidence/t13/closure-costs.json), [arhiva initiala](evidence/t13/T13-terminal-lines-evidence.zip), [arhiva suplimentara](evidence/t13/T13-closeout-evidence.zip). |
| PR cu baza si scope corecte | Publicat ca draft | [PR #3](https://github.com/catalinux/docdex/pull/3), head `cata-work/t13-closeout`, base `catalinux` la bf73bf2. Include explicit si commiturile anterioare, conform aprobarii utilizatorului. |

## Manifest si dovezi

Candidatul functional verificat este HEAD `7ca6eab297049923415d1720d9a8407dca498706` plus modificarile locale T13. Binarul benchmarkului are build ID `90087e8f-5d02-4e18-a73d-9f25ebd2bb67` si SHA-256 `5e34f1e02e190764de9652b26649db1d1e73e4d9316632212bea3f9b66ca9349`. Hashurile surselor Rust, manifestului Cargo si lockfile-ului trebuie sa coincida cu `terminal-manifest.json` inainte de reutilizarea rezultatelor. `closure-manifest.json` identifica suplimentar documentatia, testul nou si starea checklist-ului.

Rapoarte: [validare initiala](t13-validation.md), [tokenizatoare si raspuns final](t13-remediation.md), [monotonie BPE si fereastra lunga](t13-followup.md), [linii goale terminale si benchmark](t13-terminal-lines.md).

Arhiva initiala `T13-terminal-lines-evidence.zip` ramane neschimbata, SHA-256 `042cee84200e6585e58dc3ebdcfbc52e3649eabfe78176abbccb30b1fb33e7a8`. Arhiva suplimentara `T13-closeout-evidence.zip` contine documentatia, testul, checklist-ul, manifestele, jurnalele noi si corpurile issue/PR. Ambele arhive sunt publicate in `docs/roadmap/evidence/t13/`; hashurile lor sunt in `publication.json`. Costurile vechi raman in jurnalele originale, fara recalculare sau omiterea erorii de disc.

## Compatibilitate

- Fara `token_budget`, formatul anterior al raspunsului comprimat sau generat este pastrat. Cu buget, `compress_results` trebuie sa fie true; generarea obisnuita nu poate ignora in tacere limita.
- Byte/scalar raman contoare exacte in unitatile declarate. Cele doua BPE reale sunt extensii explicite. `strict: true` cere un contor explicit; nu garanteaza ca byte/scalar sunt tokeni ai unui LLM.
- Limita acopera acum corpul final, inclusiv envelope si escaping. O cerere care incapea numai ca pachet interior poate primi `budget_too_small` sau mai putine dovezi. Acesta este comportamentul cerut de T13.
- `budget.used` ramane numai pentru byte/scalar si masoara pachetul interior. Pentru BPE este omis. `usage` exterior ramane o estimare istorica; clientii nu il pot interpreta drept contor BPE exact.
- Serializarea SSE foloseste un corp complet bufferizat, inclusiv pentru cererile fara buget; nu promite emitere incrementala in timpul generarii. Benchmarkul existent masoara numai selectia, nu latenta completa HTTP sau memoria consumata.
- Nu exista migrari ale indexului sau memoriei. Nu se modifica schema persistenta, permisiunile sau criteriile roadmap-ului in aceasta etapa.

## Rollback

1. Inaintea unei instalari viitoare, inregistreaza calea, SHA-256 si build ID ale executabilului activ, configuratia si launcherul folosit. Pastreaza acel artefact verificat. Manifestul sursei nu inlocuieste identificarea binarului instalat.
2. Daca trebuie dezactivata numai folosirea noii optiuni, clientul omite `token_budget`, `strict` si `counter`. Revine astfel la formatul anterior si renunta explicit la garantia de buget exact. Aceasta este o retragere functionala a optiunii, nu validarea T13.
3. Pentru rollback de cod dupa merge, inverseaza documentatia/testul HTTP (`0d5a030c8fdd2dbb1a7ccb16c98fb547da9e21b0`), apoi implementarea T13 (`d22620608d28f2c5038fbe108a08df5d0f1a716e`), prin `git revert`. Actualizeaza checklist-ul si metadatele de inchidere in acelasi PR de rollback. Pastreaza commiturile T13 distincte la merge; un squash al intregului PR ar amesteca T13 cu PDF/CSS si ar necesita un revert selectiv verificat. Rezolva eventualele conflicte cu modificarile ulterioare. Nu restaura intregul checkout sau Cargo.lock dintr-o revizie veche peste alte task-uri.
4. Pentru rollback de executabil, foloseste artefactul anterior identificat la pasul 1 si procedura de release a proiectului. Verifica build-info, healthz si o cerere Chat fara buget inainte de reluarea traficului. Nu folosi un binar neidentificat din `target`.
5. Nu sunt necesare restaurari sau downgrade de baze de date pentru T13. Nu sterge indexul, memoria sau arhivele de validare. Rollback-ul operational nu a fost executat; aceasta etapa nu a modificat instalarea activa.

## Publicare issue/PR

La inceputul verificarii, `origin/catalinux` indica bf73bf2, iar HEAD includea sase commituri suplimentare, inclusiv PDF si CSS. Inaintea snapshot-ului s-a adaugat si commitul `6a758310898ac0ede8234cc8f1b1d8cf2d100cb2` cu documentatie/teste CSS-SCSS, fara schimbari Rust. Fetch-ul remote a confirmat baza `bf73bf2d42b9b8238df3f4ffc5c1b98b8b7ec866`. Utilizatorul a cerut explicit publicarea tuturor modificarilor. PR #3 include cele sapte commituri anterioare si commiturile separate T13/documentatie/skill/metadate. Branch-ul principal nu a fost modificat.

Issue-ul si PR-ul sunt legate reciproc, iar dovezile sunt versionate in acelasi branch. Crearea issue-ului a esuat initial cu HTTP 410 deoarece Issues era dezactivat; functia a fost activata pentru a indeplini publicarea ceruta, apoi issue-ul a fost creat. PR-ul ramane draft si issue-ul deschis. Verificarea focalizata, cu executabilul al carui hash este consemnat, a trecut din nou 29/29 inainte de publicare; testul documentatiei a trecut si in worktree-ul publicat. CI complet si merge-ul raman verificari ulterioare; nu sunt deduse din aceste rezultate locale.

## Politica TDD si costuri

Aceasta etapa corecteaza documentatia si pregatirea inchiderii. Testul nou a fost scris si rulat pe documentatia veche: a esuat cu `Chat needs a complete budgeted request example`. Dupa completarea contractului HTTP, aceeasi comanda si aceleasi asertiuni au trecut. Nu s-a modificat implementarea Rust si nu s-a justificat o refactorizare suplimentara. Verificarea de dupa Green pastreaza etapa Refactor drept inspectie fara schimbari ale comportamentului.

Comanda prin `docdexd run-tests --repo D:/work/docdex` ruleaza `python -B -m unittest discover -s scripts/evaluation -p test_chat_docs.py -v`. Jurnalele `closure-red.json`, `closure-green.json` si `closure-verify.json` pastreaza argumentele, codurile, duratele si rezultatele. Nu reprezinta o noua executie a suitei Rust. Compatibilitatea documentata a fost comparata cu sursa verificata anterior si cu manifestul ei.

Ultima etapa functionala a inregistrat 1919549 ms, inclusiv compilari si eroarea de disc. Noile durate sunt raportate separat in `closure-costs.json`, cu sursa fiecarui rezultat: Red 829 ms, Green 576 ms, reverificare 1264 ms, rerulare Rust focalizata 12975 ms si documentatia in worktree 555 ms, total 16199 ms. Sunt duratele runnerului, nu timpul total al conversatiei. Hook-ul pre-commit si `git diff --check` au fost folosite pentru fisierele staged; arhivele au verificare CRC si SHA-256. Costul monetar si tokenii facturabili nu sunt disponibili. Politica externa pastreaza SHA-256 `36310d2f19ef3d7fd7d6f4289d1c374e1267f42748b26d83ba40f164e4e14e8f`.

## Supliment CI

[Remedierea CI](t13-ci-remediation.md) păstrează blocajele, rezultatele complete Linux, corecția propagării erorilor Windows și costurile separate. Verdictul final pentru HEAD-ul publicat este consemnat în [issue #2](https://github.com/catalinux/docdex/issues/2) și [PR #3](https://github.com/catalinux/docdex/pull/3), după ambele workflow-uri. Rezultatele istorice de mai sus rămân legate de candidații lor.

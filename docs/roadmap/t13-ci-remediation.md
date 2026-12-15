# T13 — remedierea CI din PR #3

## Domeniu și criterii

PR [#3](https://github.com/catalinux/docdex/pull/3), issue [#2](https://github.com/catalinux/docdex/issues/2), branch `cata-work/t13-closeout`, base `catalinux` la `bf73bf2`. Criteriile T13 din roadmap și politica externă sunt neschimbate. Worktree-ul izolat păstrează separat modificările concurente din `D:/work/docdex`.

Blocajul inițial era infrastructura: run `49639168569` aștepta runnerul privat, iar API-ul repositoryului raporta zero runners. Aceasta nu este dovadă Red funcțională. Joburile Linux folosesc acum `ubuntu-24.04`; comenzile complete de format, Rust și Node rămân obligatorii. CI execută și contractele Python, HTTP/MCP, PDF și OCR cu un CLI construit din candidat. Simbolurile debug sunt dezactivate în profilurile CI de test/dev pentru spațiul runnerului; aserțiunile nu sunt dezactivate.

## Red → Green → Refactor

1. Configurația CI: testul `test_pr_jobs_do_not_require_private_runners` a eșuat înaintea modificării selectorilor, apoi aceeași comandă și aserțiuni au trecut. Cazul apropiat verifică păstrarea comenzilor obligatorii și absența `continue-on-error`. Revalidarea după completarea pipeline-ului a trecut.
2. Izolarea evaluatorului: testul existent `test_isolated_daemon_uses_selected_ranking_not_parent_env` a eșuat cu `KeyError: DOCDEX_GENERATED_RANKING`. Defaultul helperului `serve` a fost restaurat la `"off"`; opțiunea explicită `None` este păstrată. Aceeași suită a trecut, cu 12 teste de suprafață omise local pentru că binarul nu fusese construit. Omisiunile nu sunt Green pentru acele contracte; ele au fost executate ulterior în CI.
3. Format: run `49645296561` a eșuat la `cargo fmt --all -- --check`. Numai împărțirea unei expresii din `waterfall.rs` a fost corectată; aceeași comandă a trecut local. Este validare de format, nu Red funcțional.
4. Simboluri stale: run `49646160791`, job `152906105516`, a eșuat la testul existent `symbols_endpoint_returns_stale_on_parser_drift` (așteptat 409, observat 200). Inițializarea indexului repara starea înaintea verificării. `symbols_handler` verifică acum starea parserului după rezolvarea repo-ului și înaintea `ensure_repo_index_ready`. Testul și cazul apropiat `symbols_status_cli_reports_fields` au trecut în următoarea rulare completă, fără schimbarea aserțiunilor.
5. Propagarea erorilor Windows: jobul `152912373664` din run `49647918168` apărea verde, deși logul indica 220/225 teste Node trecute. Ultima comandă `doctor` masca exit code-ul testelor. Testul nou `test_windows_test_failure_cannot_be_masked_by_doctor` a eșuat relevant înaintea separării pașilor; aceeași comandă a trecut apoi și la reverificare. Jobul inițial verde nu este raportat ca suită trecută.

Cele cinci eșecuri Windows au fost reproduse local: lansare directă de batch `npm.cmd` în trei teste de packaging, fixture `.cmd` în testul versiunii și eroarea temporară EACCES recuperată corect de retry-ul Windows în testul de rollback. Lansarea batch este explicită numai în infrastructura testelor, iar rollback injectează EIO permanent. Aserțiunile de versiune, conținutul pachetului, rollback și cleanup sunt păstrate. Această corecție a fixturelor nu este prezentată ca Red funcțional al produsului: erorile de lansare nu atinseseră aserțiunile relevante. Aceleași nouă teste au trecut după corectare, apoi întreaga suită Windows a trecut 225/225, fără omisiuni. Nu s-a schimbat codul npm de producție.

După Green, inspecția nu a identificat un beneficiu concret pentru o refactorizare suplimentară. Nu s-a făcut o refactorizare artificială; testele au fost reverificate. Hook-ul pre-commit și `git diff --check` au trecut. O verificare auxiliară `git diff -w` a fost nepotrivită pentru împărțirea liniilor și a fost oprită; nu este clasificată ca Red funcțional.

## Verificări complete și limite

Run [49647918168](https://github.com/catalinux/docdex/actions/runs/49647918168), commit `edc0dbac41a25b3422e3f03569cb69664034e28c`, confirmă pe Linux:

- `cargo test --locked --all`: 1178 trecute, zero eșuate, cinci teste existente ignorate (profiling, microbenchmark BPE, latență, recall p95 și soak).
- Python: 28 contracte offline trecute; cele 12 contracte de suprafață au trecut separat după construirea CLI-ului și instalarea instrumentelor PDF/OCR. Sunt 40 verificări unice, nu 52.
- Node: 227/227 trecute.
- Testele existente pentru ambele tokenizatoare reale, JSON final, liniile goale terminale, răspuns stale_index și permisiunile Unix ale workspace-ului PDF au trecut.

Acest run precedă corectarea infrastructurii Node Windows din `218f815`. După publicarea acestei dovezi, verdictul pentru HEAD-ul final trebuie bazat pe ambele workflow-uri (`pull_request` și `push`), inclusiv buildul Windows release și contractele sale. Rezultatele finale, commitul și URL-urile vor fi consemnate în issue #2 și PR #3; acest raport nu anticipează succesul unei execuții în curs. Benchmarkul BPE explicit rămâne caracterizarea cu 54 cazuri și 1350 probe din [raportul precedent](t13-terminal-lines.md); ignorarea sa în suita uzuală nu este prezentată drept o nouă măsurătoare.

Docdex a furnizat căutare, simboluri, impact și diagnostice pentru sursele relevante. Sesiunea MCP este legată de checkout-ul principal, nu de worktree; sursele candidatului au fost citite local și comparate separat. YAML nu are graf de importuri complet, iar limitele/trunchierea grafului nu stabilesc siguranța; pașii și apelanții au fost verificați direct. Nu s-au încărcat surse într-un vector store cloud.

## Dovezi și costuri

Arhiva suplimentară `evidence/t13/T13-ci-remediation-evidence.zip` păstrează comenzile exacte, rezultatele locale, sursele anterioare, logurile CI reușite/eșuate și răspunsurile brute de timing. `ci-remediation-costs.json` separă duratele locale de cele GitHub. Include eșecurile și revalidările; nu presupune economii prin delegare. Costul monetar al asistentului și tokenii facturabili nu sunt disponibili și rămân `null`. Duratele joburilor paralele nu sunt însumate ca timp de perete al sesiunii.

Politica externă păstrează SHA-256 `36310d2f19ef3d7fd7d6f4289d1c374e1267f42748b26d83ba40f164e4e14e8f`. Arhivele și costurile etapelor anterioare rămân neschimbate. Lacunele istorice TDD documentate nu sunt reparate retroactiv de această remediere.

## Evaluare separată

Funcționalitatea T13 are verificări pentru rezerva envelope, fuziunea intervalelor, ordinea stabilă, UTF-8, bugete 256/2000/8000, `cl100k_base` și `o200k_base`, JSON/SSE final și buget imposibil. Documentația HTTP și checklist-ul issue/PR/rollback sunt legate în [checklist](t13-closeout.md). Merge-ul, instalarea și rollback-ul operațional nu au fost executate.

Politica TDD a fost utilă pentru a separa defectele funcționale de erorile mediului și pentru a verifica schimbările minime fără slăbirea aserțiunilor. Cele două regresii ale helperului/API-ului au folosit teste existente ca reproduceri Red. Testele configurației au fost scrise înaintea modificării ei. Aceasta susține conformitatea acestei remedieri; nu permite afirmația că întreaga istorie T13 a fost integral test-first.

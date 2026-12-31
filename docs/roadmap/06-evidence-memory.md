# 06 · Memorie verificabila

T47 si T26–T30. Separa ce era valabil in cod de ce stia sistemul la un moment dat. Nu copia conversatii intregi in memoria repo.

## T47 · Sprint 1

La `4d00743`, [proba F2](15-current-state-audit.md) pierdea versiunea curenta la k=1 si k=5. Primul test automat a reprodus esecul la k=1. In [MemoryStore](../../src/memory/db.rs), cautarea incepe cu k vecini. Daca fereastra este plina si contine versiuni inlocuite, o singura recitire sub acelasi lock adauga cel mult 128 de candidati si o pozitie de control. Pozitia de control detecteaza daca mai exista rezultate si nu intra in clasare. Plafonul ales limiteaza costul independent de lungimea istoricului.

| Citire | Comportament |
|---|---|
| Implicita, inclusiv `current_only=false` | Pastreaza istoricul eligibil, marcat cu `metadata.superseded=true` si penalizat cu factorul 0,1. Aplica limita finala dupa reordonare. |
| `current_only=true` pe HTTP/MCP sau `--current-only` in CLI | Elimina versiunile inlocuite inainte de limita finala. T28 verifica si sursa, starea declarata si intervalul de valabilitate. |
| [Context automat](../../src/orchestrator/waterfall.rs) | Foloseste citirea stricta. Vezi `memoryContext.prune_trace.partial` si observatia din DAG. |

Daca lipsesc rezultate curente si fereastra a fost trunchiata, `partial=true`. Daca s-a ajuns la finalul stocului, inclusiv atunci cand exista numai istoric, un raspuns strict poate fi gol si complet. HTTP si contextul automat semnaleaza si eliminarea rezultatelor cu repo nepotrivit. [Contractul HTTP](../http_api.md#repo-memory) descrie optiunile externe.

[Testele de stocare](../../src/memory/db.rs) verifica k=1/5, istoricul, baza goala, simularea compactarii octet cu octet si pragul cu 129 de versiuni inlocuite. [Testul de integrare](../../tests/mcp_conversation_memory_durable.rs) verifica HTTP, MCP, CLI si contextul cautarii cu un embedder simulat. Nu este necesara migrare. Pentru revenire, restaureaza binarul anterior si evita injectia automata a memoriei afectate.

## Contract de date propus

| Entitate | Cheie si continut minim | Restrictie |
|---|---|---|
| Fact | repo, fact_id, tip, afirmatie, autor, status | Preferintele globale raman in profil |
| Event | event_id, fact_id, actor, recorded_at, tip, motiv, idempotency_key | Repetarea unei cereri nu creeaza o noua versiune |
| Validity | valid_from, valid_to, revision, worktree | Timpul necunoscut ramane necunoscut |
| Evidence | snapshot, path, range, digest, lineage_id optional, tip sursa | Verifica dreptul si continutul la rezolvare |
| Relation | inlocuieste, contrazice sau confirma, plus motiv | Nu accepta cicluri de supersesiune |

Exemplu: luni s-a schimbat o regula, iar miercuri a fost observata. Pentru marti, interogarea cu informatia cunoscuta marti intoarce starea cunoscuta atunci. Interogarea pentru aceeasi marti facuta cu datele de joi include corectia de miercuri. Branch-urile divergente necesita si revizie, nu pot fi ordonate numai dupa ora.

## Scriere, citire si retragere

1. Valideaza repo si actor, extrage referintele si verifica hash-ul. Scrie evenimentul si actualizeaza proiectia locala intr-o tranzactie. Daca vectorizarea lipseste, pastreaza statutul proiectiei explicit. Profilul global ramane independent de optiunea memory.
2. Pentru fapte care descriu codul, fara dovada suficienta foloseste unverified. La invalidarea unei surse marcheaza needs_revalidation prin indexul invers. Un rename sigur permite reatasarea numai dupa verificarea continutului. O regula de proiect poate avea drept sursa o decizie explicita.
3. La recall curent filtreaza inainte de limita finala si verifica din nou la consum, inclusiv in wakeup. Daca fereastra e epuizata returneaza partial. Pastreaza vechiul comportament pentru clientii care nu au negociat modul strict.
4. Pentru conflict pastreaza ambele afirmatii ca disputed. Un timestamp mai nou nu rezolva singur conflictul. La decizie explicita treci in superseded sau retracted. Nu schimba regulile profilelor pe baza unui commit.
5. Compactarea incepe cu preview. Stergerea autorizata trebuie propagata la proiectii, vectori, KG, cache si capsule gestionate local. Nu promite revocarea copiilor deja exportate. Jurnalul nu pastreaza text sters printr-o copie ascunsa.

## T27 · Dovezi de cod

La scriere, adauga in metadata de exemplu `{"code_evidence":{"path":"src/lib.rs","symbol_id":"..."}}`. Omite `symbol_id` pentru fisierul intreg. Poti trimite digestul asteptat in `digest`. Serverul cere o cale relativa, permisa si sincronizata cu indexul, de cel mult 8 MiB. Respinge locatori neverificabili inainte de a inlocui alta afirmatie. Faptele fara locator raman compatibile. Tabela persistenta apare la prima scriere cu dovada. La citire, bazele fara legaturi folosesc o vedere temporara pentru a pastra identic manifestul de rollback. Verificarea compara octetii inainte si dupa recall si include proba de restaurare `daemon_stores_read_both_generations_and_keep_legacy_writes_compatible`.

[Implementarea](../../src/memory/evidence.rs) pastreaza in aceeasi tranzactie sursa verificata, proiectul, worktree-ul, generatia, digestul si, pentru simbol, intervalul si identitatea disponibila. Tabela aditiva `memory_evidence` are index invers pe cale si o cheie externa care elimina legatura la stergerea faptului. La publicarea indexului cu memoria activa, revede caile atinse inclusiv la stergere, sau toate legaturile la reconstructie. Urmareste mutarile demonstrate de T19. Fara identitate unica cere acelasi digest al fisierului. Un marcaj persistent este rezultatul ultimei verificari, nu o garantie la citire.

## T28 · Reverificare la consum

La recall, continutul de pe disc trebuie sa corespunda indexului si dovezii T27, inclusiv daca watcher-ul a ratat o editare. `current_only` si contextul automat exclud afirmatiile despre cod fara dovada (`kind=code`), sursele neverificabile, intervalele expirate sau viitoare, conflictele declarate prin `status=disputed` sau `contradictory` si retractarile. Citirea implicita pastreaza istoricul si explica excluderea prin `history_reason` sau marcajul de supersesiune. Faptele vechi fara indicii de cod raman eligibile.

Wakeup foloseste jurnalul si graful, fara cautare vectoriala. [Legatura explicita](../http_api.md#repo-memory) prin `metadata.code_memory_id` cere dovada valida in proiectul curent. In lipsa ei, episodul si faptele sau muchiile dependente nu intra in context. Se aplica si intervalele si invalidarile din graf. Istoricul brut ramane disponibil. Nu se deduc legaturi din text liber.

La verificarea T28, un fapt fara ID de episod revenea in context chiar daca sursa lui lipsea. [Testul de regresie](../../src/conversations/recall.rs) verifica si cazul in care mai multe fapte impart o sesiune. Wakeup verifica provenienta fiecarui fapt, muchia din care provine o trimitere catre un fisier si valabilitatea afirmatiei reproduse in rezumat. O afirmatie expirata ramane in istoricul interogabil, iar celelalte fapte valabile din sesiune raman disponibile.

## T29

La salvarea unui fapt de proiect, `metadata.memory_decision` poate contine `{"id":"review-17","action":"dispute","author":"reviewer","reason":"rezultate incompatibile","targets":["<UUID>"]}`. Autorul este declarat de client. ID-ul cererii este local bazei. La repetarea aceluiasi text si acelorasi metadate primesti ID-ul si ora initiala, chiar si dupa compactare. O cerere diferita cu acelasi ID este respinsa.

- `dispute` pastreaza afirmatiile in istoric si le exclude din vederea curenta. Dupa stergerea explicita a unui membru, disputa ramane deschisa. Decizia ulterioara trebuie sa includa toti membrii care mai exista si nu poate preceda deschiderea disputei, chiar daca a fost stearsa afirmatia care a deschis-o.
- `supersede` inchide tintele si introduce faptul ales. `retract` inchide tintele si pastreaza doar o nota istorica. Timpul deciziei da inceputul efectului. O revenire explicita afirma din nou faptul corect, fara rescrierea trecutului.
- Foloseste schema v2, fara interval manual ori supersedes simultan. Tintele inexistente, inchise ori mai noi decat decizia anuleaza tranzactia. Scrierea clasica ramane disponibila pentru fapte fara conflict deschis.
- Compactarea explicita poate elimina textul si vectorii faptelor inchise. Istoricul temporal al textelor eliminate nu se mai poate reconstrui. Tabela `memory_decisions` pastreaza cheia, digestul, ID-urile, autorul, motivul si ora, fara textul faptului. Nu include secrete in motiv. Disputele deschise sunt excluse de la compactare si curatarea automata. Propagarea in proiectiile externe apartine T30.

In acelasi proiect, o decizie salvata prin HTTP poate fi retrimisa prin MCP si invers. Se pastreaza ID-ul si ora scrierii initiale. La HTTP, o decizie invalida primeste 400, iar un conflict de continut pe aceeasi cheie sau o tinta care nu mai este eligibila primeste 409.

## Teste de blocare

Migrare cu metadata legacy, doua actualizari concurente, eroare intre jurnal si proiectie, reindexare dupa rename, sursa stearsa, query istoric si actual, repo B cu acelasi hash, profil fara embedder si memorie dezactivata. Prag propus: zero fapte expirate prezentate drept verificate in setul de mutatii controlate. Raporteaza separat afirmatiile valide omise, pentru a evita succesul trivial prin raspuns gol.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

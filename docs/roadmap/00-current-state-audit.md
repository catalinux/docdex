# 00 · Audit tehnic Docdex

> Audit istoric la `8233ba4`. Pentru starea F1–F6 si T01–T52 vezi [auditul Sprint 0](15-current-state-audit.md).

**12 decembrie 2026 · deep / module · 0.2.103 · 8233ba4316ead7f8380ffd892baaf528903781db**

## Domeniu si executie

Baza a fost checkout-ul curat, reverificat inainte de redactare. Am folosit raportul furnizat „Docdex: State of the Art, Emerging Technologies and Strategic Roadmap” drept lista de ipoteze si criterii propuse. Referintele externe din copia primita nu au fost reverificate. Auditul e transversal, pe fluxurile care sustin cele 48 de oportunitati. Inventarul Git include 271 fisiere in src, 118 in tests, 68 in npm, 39 in scripts si doua in benches. Cifrele descriu inventarul, nu numarul de teste sau o revizie linie cu linie.

Patru auditori cu contexte separate au terminat analiza de design, corectitudine, performanta si mentenabilitate. Primii trei au pornit in primul lot, ultimul dupa eliberarea unui loc. Maxim trei auditori simultan, patru agenti cu coordonatorul. Fara reincercari. Coordonatorul a reverificat mecanismele si a respins o ipoteza privind compactarea. Analiza statica, fara executie de proiect, teste, instalari, acces la servicii externe sau masuratori comparative.

Docdex a confirmat radacina D:/work/docdex si a raportat 671 documente. Am esantionat files, tree, search, open, symbols, AST si graf pentru src/impact/parser.rs. Impact direct raportat din src/impact.rs, fara iesiri sau diagnostice. Apelul real din index/mod.rs:2233 arata de ce un graf de importuri nu certifica lista apelantilor. Exportul DAG limitat la opt noduri pentru mcp-6 contine si evenimente anterioare. Ordinea planului deriva din dependintele verificate in sursa. Profilul si memoria repo au raspuns. Personal preferences a fost dezactivat la clone_directive, deci nu am primit reguli din acea extensie.

## Cum circula datele astazi

```mermaid
flowchart LR
  A["Client agent"] -->|stdio| B["Bridge npm"]
  B -->|IPC sau HTTP| C["MCP"]
  subgraph D["Docdex local"]
    CLI["CLI"] -->|pornire| S["Daemon"]
    S -->|expune| C
    C -->|search| W["Waterfall"]
    C -->|wakeup| H["Conversatii si KG"]
    W -->|cauta| I["Index lexical"]
    W -->|recall| M["Memorie repo si profil separat"]
    W -->|diff| G["Impact JSON"]
    F["Watcher"] -->|evenimente| X["Indexer"]
    X -->|text| I
    X -->|extractie| G
    X -->|AST| Y["Simboluri SQLite"]
  end
  R["Checkout Git"] -->|fisiere| X
  W -->|optional| E["Web si provideri"]
```

**Contracte.** Contractul operational cere scope explicit si profil global independent de memoria repo. Identitatea vine din [fingerprint](../../src/repo_manager/fingerprint.rs#L18), iar cand autorizarea e activa [authorize_repo_access](../../src/auth.rs#L740) primeste repo si operatie. Verificarea unui handler nu garanteaza acoperirea tuturor transporturilor. Formatul Hit conserva aliasul path si intervalele optionale [in index](../../src/index/mod.rs#L405). Muchiile au sursa, tinta si tip [in impact](../../src/impact.rs#L121). Un rezultat trunchiat nu demonstreaza absenta unui apelant. Validitatea temporala stricta si bugetul total de task sunt cerinte propuse pentru 1.0.

## Harta responsabilitatilor

| Zona | Responsabilitate observata si limita | Repere la revizia auditata |
|---|---|---|
| Distributie si runtime | Verificare binar, punte stdio, runtime Windows si oprire limitata. Nu am instalat pachetul. | npm/lib/install.js:1347,1861, npm/lib/mcp_stdio_bridge.js:136, src/main.rs:1–32, src/daemon.rs:281 |
| Contract MCP | Catalog, politici si rutare. Handlerul de cautare pregateste planul si trimite diff. | src/mcp_server.rs:5452, src/mcp_tool_policy.rs:202, src/mcp_server/search_tools.rs:93–135 |
| Intrari in index | Watcher si reconciliere. Corp protejat conditional, simboluri si impact au persistenta separata. | src/watcher.rs:58, src/index/mod.rs:1975,2231–2256, src/index/impact.rs:19 |
| Selectie | Provenienta, explicatii, rerank si bugete pentru chat, profil si memorie. Scriptul RRF este separat de calea Rust analizata. | src/index/mod.rs:405–449,532, src/api/v1/chat.rs:1182, src/mcp_server/search_tools.rs:222, scripts/c2llm_retrieval.py:49,137 |
| Simboluri si impact | ID fizic, detectare cicluri, graf de importuri, extensie din Git diff. | src/symbols.rs:1917, src/impact.rs:129, src/impact/traversal.rs:60, src/orchestrator/waterfall.rs:578 |
| Continuitate | Rutarea straturilor, inlocuire explicita, KG cu intervale si invalidari, wakeup si harta cache. | src/memory_layers.rs:139,173, src/knowledge/db.rs:963–965,1042, src/conversations/recall.rs:199, src/project_map/mod.rs:74 |
| Modele si iesiri | Tinte distincte repo/profil, selectie pe cost, validarea outputului, contabilizare si housekeeping. Economia neta ramane de masurat. | src/embeddings.rs:93,106, src/llm/delegation.rs:504,808,1139, src/mswarm_telemetry.rs:224,331 |
| Livrare | Suite Rust, smoke npm, integrare impact si artefact Windows cu build-info. Suita selectiva din fork difera de CI general. | .github/workflows/ci.yml:42,91, .github/workflows/vue-windows.yml:41–56,84,113–136, scripts/test_system_contracts.py:92 |
| Evaluare | Criterion pentru reindex 1k si memorie. Nu am identificat comparatie de taskuri cu cinci variante si oracol de patch. | benches/indexing_bench.rs:37, benches/conversation_memory_bench.rs:86–122, scripts/load_test_mcp.sh |

## Constatari prioritizate

Toate dovezile sunt **statice**. Ordinea este dupa consecinta, iar testele de mai jos sunt propuneri. Nu am confirmat defecte critice sau de severitate mare in aceste fluxuri.

### F1 · Mediu · defect de integritate a caii Git · T04

Incredere tehnica ridicata. Cerinta de produs nu se aplica, identitatea fisierului este contractul tehnic al [DiffFileChange](../../src/diff.rs#L14). [run_git_diff](../../src/diff.rs#L145) cere diff unificat. [parse_file_marker](../../src/diff.rs#L232) elimina succesiv b/ si a/. Pentru +++ b/a/x.ts ramane x.ts. Daca exista si x.ts, [expansiunea](../../src/orchestrator/waterfall.rs#L587) poate urmari alt fisier. Normalizarea argumentelor de intrare nu repara parserul de iesire. In plus, un marker /dev/null este ignorat si un rename fara +++ nu furnizeaza radacina. Aceste doua cazuri sunt limite pentru impactul viitor. Remediu minim pentru prima eroare: elimina o singura componenta Git. Test cu ambele cai si verificarea rezultatului MCP diff, apoi stergere si rename cu graful anterior.

### F2 · Mediu · risc de memorie veche · T47, T28

Incredere tehnica ridicata, cerinta de excludere stricta medie. [recall_candidates](../../src/memory/db.rs#L147) cere k rezultate inainte de [penalizarea cu 0.1](../../src/memory/ops.rs#L178) si [reordonare](../../src/memory/db.rs#L188). Cu k=1 si vechiul fapt primul, inlocuitorul de pe pozitia doi nu mai poate concura. [Waterfall](../../src/orchestrator/waterfall.rs#L870) poate cere mai multi candidati decat afiseaza, dar o fereastra plina de fapte vechi ramane posibila. Contractul curent descrie o penalizare, nu excludere. Testul ops.rs:436 porneste deja cu ambii candidati. Adauga test de store cu doua scoruri apropiate, apoi cu mai multi predecesori decat limita. Reumple limitat fereastra si declara rezultatul incomplet cand plafonul este atins.

### F3 · Mediu · risc de impact incomplet · T20, T21, T41

Incredere tehnica ridicata, prioritate de produs medie, derivata din raport. [Indexarea](../../src/index/mod.rs#L2231) conditioneaza extractia de simboluri si citirea reusita. Chiar cu ambele disponibile, [extract_import_edges](../../src/impact/parser.rs#L30) returneaza zero muchii si niciun diagnostic pentru Vue, PHP, C# si alte limbaje. JS/TS, Rust, Python, Go si SCSS au ramuri proprii. [Suportul Vue actual](../vue-fork.md) exclude explicit importurile. Nu este o regresie demonstrata. Introdu starea unsupported inainte de adaptoare. Testeaza Parent.vue care importa Child.vue, un fisier PHP si un fisier analizat fara importuri. Ultimul trebuie sa ramana distinct.

### F4 · Mediu · risc de index stale · T10, T11

Incredere tehnica ridicata, cerinta medie pentru reconciliere dupa eveniment pierdut. [FileStamp](../../src/index/mod.rs#L302) contine lungime si mtime. [Reconcilierea](../../src/index/mod.rs#L1975) compara doar stamp daca are manifest anterior. Compararea corpului acopera cazul fara stamp, iar watcher-ul poate acoperi o editare normala. Test: oprire, rescriere aceeasi lungime, restaurare timestamp, reluare cu manifest. Verifica digest la folosirea unei dovezi si reconciliaza periodic in loturi.

### F5 · Mediu · risc de scalare · T23

Incredere tehnica ridicata, SLO de produs neconfirmat. [Handlerul](../../src/api/v1/graph.rs#L258) citeste muchiile. [Cache-ul](../../src/impact/store.rs#L545) evita reparsarea JSON, dar [traversarea](../../src/impact/traversal.rs#L184) reface doua liste de adiacenta in O(E) inainte de limite. Compara 100 cereri pe aceeasi radacina cu depth 1 si 10 muchii la marimi diferite. Daca domina costul, reutilizeaza listele pana la schimbarea generatiei. Verifica si RAM la hibernare.

### F6 · Mic · risc de mentenabilitate · T05

Incredere tehnica ridicata, contract tehnic de paritate, fara regula business suplimentara. [Testul de politici](../../src/mcp_tool_policy.rs#L214) extrage nume din textul Rust intre doua semnaturi. Mutarea definitiilor sau schimbarea formatarii poate rupe verificarea fara schimbarea protocolului. Exista deja verificari de unicitate. Pastreaza-le si compara catalogul serializat pentru configuratii diferite.

## Decizii si limite

- Pastram formatul fizic al simbolului. O linie inserata schimba coordonatele, deci legaturile istorice au nevoie de identitate separata. Costul este o migrare si un index de aliasuri.
- Evitam dublarea stocarii temporale. Extindem KG unde semantica este compatibila, cu proiectie pentru faptele repo. Verificarea cheilor [ops.rs:6–8](../../src/memory/ops.rs#L6) respinge ipoteza ca simpla prezenta a supersedesAtMs ar face inlocuitorul eligibil pentru compactare. Cheia citita este supersededAtMs.
- **Decizii de produs deschise**: durata de retentie, limbajele garantate la GA si posibilitatea de a omite teste in CI. Pana la decizie, pastram retentia configurata, publicam suport pe niveluri si recomandam suita completa. Recall vechi ramane compatibil, modul curent strict se aplica noilor operatii.
- **Necunoscute**: frecventa cazurilor F1–F5, memoria maxima, semantica tuturor combinatiilor de configurare, date reale de CI si acoperirea versus alte unelte. Am inspectat selectiv testele de impact, buget, izolare si workflow-urile. Nu am validat binarul instalat, dependintele externe, serverele de productie, toate scripturile de deployment sau continutul vendor. Fara concluzii de securitate exhaustive. T01–T03, T34 si T43–T45 stabilesc probele necesare.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

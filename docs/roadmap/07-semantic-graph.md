# 07 · Identitate si graf semantic

T19–T25. Stocarea si raspunsul implicit pastreaza **v2**. [Migratorul](../../src/impact/store.rs) normalizeaza v1 si v2. [Graful tipizat](../../src/impact/typed.rs) se genereaza separat, la cerere.

## Identitate pe doua niveluri

- symbol_id continua sa localizeze definitia fizica intr-un fisier. Nu modifica raspunsurile existente.
- lineage_id leaga definitii intre revizii. Calculeaza candidati pe limbaj, container, semnatura normalizata, structura si dovezi de mutare Git. Pastreaza versiunea algoritmului si motivele alegerii.
- Daca doua clone sunt la fel de plauzibile, emite ambiguous cu candidati. Nu muta automat istoria sau memoria. Separa relatiile split si merge de identitate.

## Graful v3

Noduri pentru fisier, simbol, pachet, tinta de build, test si contract. O relatie are origine, destinatie, tip, metoda de extractie, locatie, generatie, versiune extractor si stare de rezolvare. Rezerva imports, defines, references, calls, builds, tests si observes pentru semantici distincte. Un import singur nu confirma un apel. Pastreaza si starea fisierelor fara muchii: complete_empty, unsupported, failed, partial sau stale.

| Nivel | Acoperire initiala | Proba de acceptare |
|---|---|---|
| Sintactic | JS/TS, Python, Go, Rust si SCSS existente. Vue prin blocurile SFC. | Interval in fisierul original, directie si diagnostic pentru dynamic import |
| Build | Workspace, alias TS, Cargo, module | Pachete omonime si dependinte conditionale cu stare explicita |
| SCIP | Import pilot TS, Python si C# | Compara referintele cu oracolul si refuza commitul gresit |
| LSP | TS si Rust la cerere | Deadline, anulare, raspuns intarziat si cleanup pe Windows |
| Framework | Extindere Vue template, Angular, PHP si C# dupa masurare | Publica nivelul efectiv pentru fiecare limbaj |

### T20 graf separat

API-ul Rust `ImpactGraphStore::migrate_v3` citeste un snapshot stabil fara a rescrie fisierul. Pastreaza inclusiv noduri izolate, diagnosticele si etichetele de import. Fara dovezi originale lasa necunoscute generatia relatiei, generatorul, intervalul si increderea. `ImpactGraphV3::from_json` verifica schema, capetele relatiilor si intervalul de incredere. `legacy_response` proiecteaza numai relatiile intre fisiere si aplica aceleasi controale ca v2.

`Indexer::typed_impact_graph(paths)` adauga pentru caile selectate definitii fizice, referinte si apeluri sintactice locale, inclusiv implementari Rust simple de trait. Foloseste simbolurile si AST-ul din aceeasi generatie. Pastreaza candidatii omonimi ca ambigui. Numai definitia are incredere numerica explicita. Un fisier schimbat fara reindexare are starea `stale`. Un AST trunchiat, o eroare sintactica sau depasirea bugetului de 50.000 de relatii deduse pe fisier marcheaza rezultatul partial.

Acoperirea este sintactica in fisierul selectat. Numele identice pot ascunde alte definitii. Nu rezolva tipuri intre module si nu confirma dinamic destinatarul unei metode. T25 ramane separat. Clientii HTTP, MCP si CLI pastreaza raspunsul existent.

## T21

Indexarea Vue urmareste blocurile script si script setup JS/TS, atributele src si directivele SCSS literale. In grafurile v3, locatia este prima aparitie verificata pentru perechea destinatie si tip de import. Liniile si coloanele in octeti incep la 1 in componenta originala. Expresiile dinamice necunoscute produc diagnostic cu linie, fara continutul expresiei. Dependintele nu atribuie simbolurile unui script extern componentei. Blocurile neacceptate ori invalide produc un diagnostic, iar legaturile din template si configuratiile de bundler nu sunt evaluate.

## T22

In v3, `belongs_to` leaga fisierul de pachet, pachetul de workspace si sursa de tinta Cargo. `builds` leaga pachetul de tinta. Identitatea foloseste calea manifestului. Pentru fisierele selectate, aceste legaturi sunt deduse din manifestele locale la citire. Dupa modificari de configuratie reindexeaza sursele pentru a actualiza importurile persistate.

Suportul include package.json cu workspaces ca lista sau packages, membri literali si * pe segment, tsconfig.json strict cu baseUrl si paths si Cargo.toml cu lib, bin si cai explicite pentru exemple, teste si benchmarkuri. Limite de 1 MiB per manifest si 4096 pasi pentru extinderea membrilor. Nu evaluam extends, exports conditionale, macro-uri sau feature-uri Cargo. O destinatie ambigua nu devine import.

Daca un alias din `paths` se potriveste dar niciuna dintre destinatii nu exista, cautarea continua prin `baseUrl` si pachetele workspace-ului curent.

## Navigare intre simboluri

T20 distinge definitia, referinta, implementarea si apelul. T35 foloseste aceste relatii pentru navigare. Pentru o selectie ambigua afiseaza candidatii cu ID, cale, semnatura si interval. Incarca la cerere doar corpul ales, dupa reverificarea accesului si a generatiei. T25 completeaza datele sintactice unde serverul de limbaj poate confirma implementarea. Verifica doua tipuri cu aceeasi metoda si o interfata cu mai multe implementari. [Serena](https://github.com/oraios/serena/blob/main/src/serena/tools/symbol_tools.py#L73) ofera un exemplu de selectie si extindere la cerere.

### T23 adiacenta

[ImpactGraphStore](../../src/impact/store.rs) partajeaza un snapshot imuabil pe calea de stare a proiectului si worktree-ului. Primul apel construieste listele ordonate de pozitii, cu o pozitie pentru bucla si doua pentru celelalte muchii. HTTP, CLI, MCP si extinderea unui diff refolosesc listele. Diagnosticul si traversarea unei radacini provin din acelasi snapshot. Traversarea directa pe un vector de muchii ramane referinta pentru comparatie.

O scriere inlocuieste snapshot-ul. Schimbarea generatiei elimina adiacenta deja folosita. La stergere, demontare sau hibernare se elibereaza intrarea din cache. Cititorii activi isi pot termina traversarea. Limita globala este de 32 de snapshot-uri, cu evacuarea celui folosit cel mai demult. Costul este proportional cu marimea grafurilor retinute. La modificari externe ale JSON-ului, mecanismul existent de detectie foloseste dimensiunea si data modificarii.

[Masuratorile si limitele probei](18-weekly-plan.md#t23-adiacenta-pe-snapshot) sunt locale. T43 ramane responsabil de memoria procesului pe proiecte mari.

## Ordinea integrarii

Incarca v1 prin migratorul existent, citeste v2, genereaza v3 separat, compara proiectia veche pe aceleasi radacini. Campurile de provenienta necunoscute nu primesc incredere artificiala. Foloseste adaptor semantic numai daca este activ, autorizat si la acelasi snapshot. Daca un resolver lipseste, conserva dovezile sintactice si declara lipsa. Cache-ul de adiacenta foloseste repo, overlay si generatie, cu evictie la revocare si hibernare.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

# 07 · Identitate si graf semantic

T19–T25. Schema curenta este **v2** in [impact.rs](../../src/impact.rs#L25), cu normalizare a versiunilor vechi in [store.rs](../../src/impact/store.rs#L660). Noul format v3 necesita o migratie explicita. Nu redenumi pur si simplu versiunea curenta.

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

## Navigare intre simboluri

T20 distinge definitia, referinta, implementarea si apelul. T35 foloseste aceste relatii pentru navigare. Pentru o selectie ambigua afiseaza candidatii cu ID, cale, semnatura si interval. Incarca la cerere doar corpul ales, dupa reverificarea accesului si a generatiei. T25 completeaza datele sintactice unde serverul de limbaj poate confirma implementarea. Verifica doua tipuri cu aceeasi metoda si o interfata cu mai multe implementari. [Serena](https://github.com/oraios/serena/blob/main/src/serena/tools/symbol_tools.py#L73) ofera un exemplu de selectie si extindere la cerere.

## Ordinea integrarii

Incarca v1 prin migratorul existent, citeste v2, genereaza v3 separat, compara proiectia veche pe aceleasi radacini. Campurile de provenienta necunoscute nu primesc incredere artificiala. Foloseste adaptor semantic numai daca este activ, autorizat si la acelasi snapshot. Daca un resolver lipseste, conserva dovezile sintactice si declara lipsa. Cache-ul de adiacenta foloseste repo, overlay si generatie, cu evictie la revocare si hibernare.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

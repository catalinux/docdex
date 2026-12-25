# 04 · Context compiler

> Sprint 0 · T13–T15 sunt implementate. Contractul de mai jos este propunerea initiala. Implementarea [MCP](../../src/mcp_server/task_context.rs) foloseste [cautarea locala](../../src/orchestrator/task_context.rs) si [limitele documentate](../mcp/tool_limits.md). Decizia T16 este [deschisa](16-consolidation-plan.md).

T09, T13–T16 si T35. Prima versiune este un serviciu de citire peste WaterfallRequest si primitivele deja disponibile. Evita apelurile web implicite. Nu acorda drepturi pe baza continutului primit.

## Contract propus

```json
{
  "project_root":"D:/example/shop",
  "task":"De ce se schimba totalul la discount?",
  "intent":"bugfix",
  "changed_files":["src/Invoice.vue"],
  "token_budget":2000,
  "allow_external":false
}
```

Exemplu schematic pentru un graf incomplet. Numerele ilustreaza campurile, fara valoare de benchmark.

```json
{
  "schema":1,"snapshot":"r1:w1:g8","status":"partial",
  "evidence":[{"id":"e1","path":"src/Invoice.vue","lines":[15,32],"digest":"fixture-h1","kind":"code","reason_selected":"changed_file","rank":1}],
  "missing":["vue_outgoing_edges"],"dropped":[{"reason":"duplicate","count":1}],
  "budget":{"limit":2000,"used":310,"counter":"estimate"}
}
```

In productie digestul si ID-ul sunt calculate. Expune modul estimat separat de numararea exacta. In modul strict fara contor potrivit, returneaza unsupported_counter. Nu prezenta o estimare drept garantie.

## Algoritm

1. Valideaza scope, cai relative, deadline si buget. Ingheata snapshotul. Daca lipseste spatiul pentru envelope returneaza budget_too_small in afara pachetului.
2. Rezerva loc pentru metadate si limite. Selecteaza mai intai caile confirmate si definitiile exacte. Adauga vecini cu motive si dovezi temporale verificate. In v0 omite memoria neancorata.
3. Uneste intervalele care se suprapun in acelasi document si snapshot. Pentru continut identic din alta cale pastreaza aliasurile daca au semnificatie. Nu elimina doua definitii omonime.
4. Alege fragmente dupa acoperire aditionala pe token. Departajeaza prin tip, cale canonica, interval si ID. Redu mai intai vecinii slabi, apoi contextul din jurul unei definitii. Pastreaza limite de linii.
5. Reserializeaza inclusiv motive si numaratori pana incape. Daca lipseste sursa esentiala livreaza partial cu motiv. Valideaza drepturile si digesturile inainte de livrare. O referinta expirata solicita recalculare.

## Probe pentru pilot

Pentru aceeasi intrare si generatie, continutul fara timing este identic. Testeaza buget mic, JSON cu escaping, emoji, diacritice, CRLF, index in schimbare si memorie dezactivata. Contorul exact are toleranta zero, mai strict decat propunerea de 2% din raport. Masoara separat eroarea estimarii. T35 adauga teste afectate si istoric doar dupa experimentul A.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

# 02 · Arhitectura tinta

**Decizie propusa.** Pastram daemonul Rust modular. Introducem un serviciu intern de asamblare de context peste primitivele actuale. Fiecare sursa raspunde cu referinte, stare si versiune. Agentul decide patch-ul si executia. Referintele la module noi din plan sunt orientative.

```mermaid
flowchart TD
  A["MCP / HTTP / IPC / CLI"] --> B["Validare si autorizare per operatie"]
  B --> C["Snapshot repo si worktree"]
  C --> D["Selectie dupa intentie"]
  D --> I["Text, diff si simboluri"]
  D --> G["Impact si teste"]
  D --> M["Fapte verificate si sesiuni"]
  I --> P["Unificare, buget, motive"]
  G --> P
  M --> P
  P --> V["Revalidare generatie si drepturi"]
  V --> R["Raspuns si manifest local"]
  R --> H["Evaluare redactata"]
  B --> E["Politica de iesire separata"]
  E -->|numai la cerere autorizata| X["Serviciu extern"]
```

## Reguli intre componente

1. Adapterul valideaza schema si limitele. Deriva repo_id din binding-ul autorizat. Nicio valoare din textul taskului nu poate schimba scope-ul sau activa web.
2. Snapshotul fixeaza repo, worktree, revision optional, overlay, generatie text, versiuni parser si starea celorlalte straturi. Un rezultat neverificat se marcheaza partial. Nu amestecam generatii pentru a umple bugetul.
3. Indexerul detine textul si digesturile. Symbols detine locatiile. Impact detine relatiile derivate. Memoria detine afirmatiile si sursele lor. Contextul pastreaza referinte reproductibile cu acces controlat.
4. Adaptoarele citesc datele existente prin interfete interne. Evitam bucle MCP interne, copii complete ale fisierelor si tranzactii globale peste SQLite, JSON si indexul lexical. Un manifest indica ultimul set publicat.
5. Inainte de raspuns, verifica revocarea accesului si inscrierea snapshotului in registru. La schimbare, reincearca o singura data in deadline sau returneaza snapshot_changed. Anularea elibereaza resursele.
6. Pastreaza un manifest local de trafic cu operatie, destinatie, categorii exacte de campuri, motiv, estimare, politica si rezultat. Preview-ul mascheaza valorile. Nu stoca prompturi, cai absolute sau cod in metrici. Fara incarcarea codului in baze vectoriale cloud.

## Suprafata optionala pentru agenti

| Operatie propusa | Reutilizare | Contract si eroare |
|---|---|---|
| docdex_understand | tree, stats, repo_inspect, project_map | topologie limitata si straturi disponibile, inclusiv index lipsa |
| docdex_task_context | waterfall, open, symbols, memory | pachet sub buget sau eroare explicita |
| docdex_explore | search, ast, symbols, graph | mod validat, paginare si trimiteri in snapshot |
| docdex_impact | diff, graph, diagnostics | dependenti, trasee, teste recomandate si incertitudini |
| docdex_resume | wakeup, KG si capsule | referinte reverificate si schimbari fata de sesiunea anterioara |
| docdex_remember | save, route, supersession | scriere explicita, idempotenta si autorizata separat |

Numele sunt propuneri. Clientii existenti pastreaza catalogul si schema curenta. Activeaza fatada prin capabilitate negociata, compara dimensiunea tools/list si apelurile per task. Daca nu ajuta, livreaza doar task_context si extensii compatibile. Autorizarea fiecarei primitive ramane obligatorie chiar daca se apeleaza printr-un singur mod.

## Cost si alternative

SQLite pentru relatii si evenimente noi este o optiune de pilot datorita mecanismelor deja prezente. Compara cu extinderea store-ului existent inainte de o migrare. Nu introducem un serviciu separat, vector DB obligatoriu, IDE sau orchestrator de agenti. Pastram delegarea actuala izolata si masuram inclusiv incercarile esuate. Daca memoria sau modelele sunt oprite, nucleul lexical, simbolurile disponibile si graful continua local.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

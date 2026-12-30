# Docdex 1.0 · Master plan

**Sprint 1 · 27 decembrie 2026 · 0.2.103** · [Audit Sprint 0 la `4d00743`](15-current-state-audit.md)

## Ce avem si ce urmeaza

**[30 decembrie · verificari locale](18-weekly-plan.md#actualizare-locala--30-decembrie-2026).** [T18](18-weekly-plan.md#t18-izolarea-worktree-urilor) verifica HEAD la conectarea bazei. T19 are probe integrate in index. Pilotul T16 la rece a trecut 7/7 cu context si 6/7 fara context. La T53, modul experimental `focused` a indicat definitia corecta pe primul loc in 19/19 cereri explicite de implementare pe proiectul complet. [T53 finalizat](18-weekly-plan.md#t53-operatii-independente) cu 6/6 operatii suplimentare. Costul masurat justifica pastrarea modului experimental.

**[C4 · calitatea cautarii](05-retrieval-engine.md#c4-trafic-mcp-si-concurenta)** a recuperat cele 12 ratari pe ruta individuala. `focused` gaseste 114/114 tinte istorice in Top 10 si pastreaza 222/222 tinte de regresie Docdex si Tokio. [La opt clienti](05-retrieval-engine.md#c4-la-opt-clienti-dupa-gruparea-scrierilor-dag), cele 548 de pagini au ramas identice dupa gruparea scrierilor DAG. Pastram `off` implicit pana la verificarea controalelor negative reale si a latentei pe o masina dedicata. T54, [T17](12-migration-strategy.md#t17--restaurare-verificata-pe-windows), T26 si [T11](16-consolidation-plan.md#t11-reconciliere-fara-watcher) sunt finalizate. T15 a fost reverificat. T19 are [primele rezultate](18-weekly-plan.md#progres-in-saptamana-2). Vezi [prioritatile](16-consolidation-plan.md#prioritati).

**[Validare C4 · 28 decembrie](05-retrieval-engine.md#c4-si-recuperarea-paginilor-goale).** La cele sase cereri ramase fara rezultat in [auditul initial](05-retrieval-engine.md#c4-la-1-4-si-8-clienti), `focused` aduce pe primul loc toate cele sase fisiere identificate la analiza. Celelalte 498 de pagini Docdex si toate cele 44 de pagini Tokio raman identice. Variatia p99 pe masina partajata cere verificare pe o masina dedicata. Modul implicit ramane `off`.

**Tinta cu trei sesiuni Codex este 28 februarie 2027 pentru decizia 1.0**, cu o saptamana de rezerva pana pe 7 martie. [Planul saptamanal](18-weekly-plan.md) incepe pe 28 decembrie cu trei lucrari independente. Pe 10 ianuarie verificam daca ritmul real sustine calendarul accelerat.

La ritmul observat pana acum, estimam 10–14 saptamani, cu reperul central in a doua jumatate a lui martie 2027. [Prognoza dupa ritmul din Git](16-consolidation-plan.md#prognoza-dupa-ritmul-din-git) foloseste livrabilele incheiate in ultima saptamana si include T54, T53 si T55. Ritmul poate varia la migrare si la validarile pe mai multe platforme.

[Efortul ramas](16-consolidation-plan.md#efort-ramas-pana-la-10) dupa T18 este de 61–112 zile-inginer, dintre care 57–106 pentru nucleu. Estimarea anterioara de 7–8 luni presupunea 15 zile efective pe luna, fara calibrare dupa livrarile din Git.

**56 de taskuri in backlog.** 22 finalizate, 11 partiale, 13 neincepute si 10 amanate. Cele [patru extensii](13-implementation-backlog.md#estimarea-extensiilor) adauga **17–28 zile-inginer**, incluse in etapele de mai jos. Cele 22 de taskuri deschise din nucleul initial raman separate de extensii.

- [15 · Audit si masuratori](15-current-state-audit.md) documenteaza fiecare T01–T52, probele si limitele verificarii. [13 · Backlog](13-implementation-backlog.md) pastreaza criteriile de acceptare si dependintele.
- [16 · Plan de consolidare](16-consolidation-plan.md) a inceput cu [T47](06-evidence-memory.md). Testele confirma recuperarea versiunii curente la k=1 si k=5. T06 acopera izolarea surselor si revocarea accesului la livrare. [T11](16-consolidation-plan.md#t11-reconciliere-fara-watcher) a trecut pe Windows, Linux si WSL 2.
- [17 · Pregatirea lansarii](17-release-readiness.md) recomanda amanarea versiunii 1.0 pana la demonstrarea corectitudinii, a migrarii reversibile si a compatibilitatii pe platformele asumate.

T13–T15 sunt implementate pentru context v0. [Decizia T16](18-weekly-plan.md#t16-decizia-pilotului) pastreaza contextul la cerere. In [pilotul sintetic](evidence/t16-pilot.json), A4 a trecut 21/21 probe si A3 a trecut 18/21. Pe [doua proiecte independente](evidence/t16-navigation.json), ambele variante au trecut cate 6/12 probe in fiecare regim. A4 a gasit mai multe implementari, dar a introdus regresii la cererile de documentatie.

Obiectivul 1.0 este ca un agent sa primeasca dovezi din revizia potrivita, sa vada ce lipseste si sa poata verifica de ce i s-a recomandat un fisier sau un test. Pastram executia locala si compatibilitatea cu utilizatorii actuali.

## Ce adauga comparatia cu proiectele GitHub

Prima directie este gasirea implementarii dupa numele public al unei operatii. In [proba locala](05-retrieval-engine.md#c4-si-numele-publice-mcp), fisierul corect apare in Top 5 pentru 18 din 19 nume interne si pentru niciunul dintre cele 19 nume publice. [T53–T56](13-implementation-backlog.md#estimarea-extensiilor) acopera aceasta legatura, compatibilitatea schemelor MCP, documentatia afectata si explorarea vizuala a grafului.

Am integrat restul ideilor in planul existent. [T20 si T25](07-semantic-graph.md#navigare-intre-simboluri) acopera navigarea intre simboluri, [T31–T34 si T41](08-change-intelligence.md#trasee-si-teste) explica apelurile, testele si rutele HTTP, iar [T37–T38](09-session-continuity.md#protocol) permit reluarea progresiva. [T48](14-context-intelligence.md#t48) evalueaza separat cautarea hibrida si ordonarea dupa fisierele active.

## Ordinea de implementare si estimarile actualizate

Dupa inchiderea **T54**, **T53** a trecut [validarea locala](18-weekly-plan.md#t53-operatii-independente). Dupa T31 urmeaza **T55**. Programam **T56** dupa lansarea 1.0. [Planul de consolidare](16-consolidation-plan.md#prioritati) arata ce poate avansa in paralel. Extensiile nu introduc conditii noi de lansare.

Intervalele includ lucrarile deja executate. Coloana Extensie arata contributia fiecarui task nou la totalul etapei.

| Etapa | Total zile-inginer | Extensie inclusa | Conditie de iesire |
|---|---:|---|---|
| E0 · Baseline si corectitudine | 21–35 | T54 · compatibilitate MCP · 3–5 | Baseline reproductibil, F1 si F2 acoperite, izolare pentru fluxurile noi |
| E1 · Context v0 | 25–44 | T53 · nume MCP → cod · 4–7 | Experiment A arata castig fara pierdere de calitate sau restrangem scope-ul |
| E2 · Index si identitate | 31–53 | — | Generatii coerente, worktrees izolate si identitate fara uniri ambigue |
| E3 · Memorie verificabila | 15–26 | — | Faptele expirate nu revin drept actuale in setul de control |
| E4 · Impact si context v1 | 24–40 | T55 · documentatie afectata · 4–6 | Compara cu ownership, valideaza contextul v1 si pastreaza suita completa |
| E5 · Continuitate si integrare | 17–30 | — | Reia sesiunea fara transfer de drepturi, publica nivelurile de suport |
| E6 · Stabilizare si lansare | 11–19 | — | Matrice semnata, downgrade repetat, decizie explicita de livrare |
| E7 · Cercetare si explorare vizuala | 22–42 | T56 · explorare vizuala · 6–10 | Compara experimentele cu varianta simpla si vizualizarea cu graful T31 |

**E0–E6 insumeaza 144–247 zile-inginer** pentru 50 de taskuri, inclusiv adaptoarele conditionale. La cele 133–229 zile din planul initial se adauga 11–18 zile pentru T54, T53 si T55. E7 cuprinde cele cinci experimente initiale si T56. Pentru toate cele 56 de taskuri, inclusiv E7, estimarea cumulata este de **166–289 zile-inginer**. Efortul ramas depinde de progresul taskurilor partiale si de suportul ales pentru 1.0.

## Dependinte de produs

```mermaid
flowchart TD
  A["E0 · Baseline si contracte"] --> B["E1 · Pilot context"]
  A -.-> M["T54 · Scheme MCP dupa T05"]
  B -.-> N["T53 · Nume MCP dupa T05, T10 si T12"]
  B --> C["E2 · Generatii si graf"]
  C --> D["E3 · Memorie verificabila"]
  C --> E["E4 · Impact si teste"]
  E -.-> P["T55 · Documentatie dupa T31"]
  E -.-> Q["T56 · Graf vizual dupa T31, planificat dupa 1.0"]
  D --> V["Context v1"]
  E --> V
  V --> F["E5 · Continuitate"]
  F --> G["E6 · Candidat 1.0"]
  B -.-> H["E7 · T48 dupa T16, optional"]
  G -.-> I["E7 · Alte experimente optionale"]
```

Etapele sunt puncte de control. Dependintele tehnice exacte sunt in backlog. Restaurarea T17 si schema temporala T26 au trecut verificarile din S1. Intreruperea pilotului impune replanificarea T35 si T38 si a criteriilor pentru release, fara a declara taskurile dependente finalizate.

## Documente de referinta

- [00 · Audit initial la 8233ba4](00-current-state-audit.md)
- [01 · Matricea celor 48 de oportunitati si 20 de issue-uri](01-gap-analysis.md)
- [02 · Arhitectura tinta si API](02-target-architecture.md)
- [03 · Evaluare si experimente](03-evaluation-framework.md)
- [03 · Rezultate pilot T01–T03](03-pilot-baseline.md)
- [04 · Context compiler](04-context-compiler.md)
- [05 · Retrieval](05-retrieval-engine.md)
- [06 · Memorie verificabila](06-evidence-memory.md)
- [07 · Graf semantic](07-semantic-graph.md)
- [08 · Impact si teste](08-change-intelligence.md)
- [09 · Continuitate](09-session-continuity.md)
- [10 · Invatare controlata](10-learning-system.md)
- [11 · Performanta](11-performance.md)
- [12 · Migrare si release](12-migration-strategy.md)
- [13 · Backlog complet](13-implementation-backlog.md)
- [14 · Context pentru agenti, cercetare si prioritati](14-context-intelligence.md)
- [15 · Audit Sprint 0](15-current-state-audit.md)
- [16 · Consolidare](16-consolidation-plan.md)
- [17 · Pregatirea lansarii](17-release-readiness.md)
- [18 · Plan saptamanal si lucru in paralel cu Codex](18-weekly-plan.md)

Documentele descriu directia propusa. Nicio functie noua, migratie sau publicare nu este activata prin acest plan.

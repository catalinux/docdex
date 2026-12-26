# Docdex 1.0 · Master plan

**Sprint 1 · 26 decembrie 2026 · 0.2.103** · [Audit Sprint 0 la `4d00743`](15-current-state-audit.md)

## Ce avem si ce urmeaza

**Acum lucram la [C4 · calitatea cautarii](05-retrieval-engine.md#c4).** [Modul experimental `focused`](05-retrieval-engine.md#c4-candidati-si-relevanta) a crescut Top 1 de la 5 la 11 din 16 cereri naturale. Toate tintele sunt in Top 10, iar cele patru controale negative au ramas fara rezultate. [Optimizarea](05-retrieval-engine.md#c4-performanta) a redus mediana pe cereri naturale de la 261 la 179 ms in comparatia directa, cu aceleasi rezultate si scoruri. Pastram setarea implicita. T17 poate incepe in paralel cu o proba de restaurare. T11 ramane deschis pe WSL si Linux. Dupa T11 si reverificarea T15, T16 decide daca extindem contextul automat. [Ordinea investitiilor](16-consolidation-plan.md#prioritati) pastreaza dependintele tehnice.

**15 taskuri finalizate, 15 partiale, 12 neincepute si 10 propuse pentru amanare.** Din cele 42 de baza raman 27 deschise. Propunerea de amanare acopera cinci extensii conditionale si cinci experimente. Aceste numere descriu livrabile cu dimensiuni diferite.

- [15 · Audit si masuratori](15-current-state-audit.md) documenteaza fiecare T01–T52, probele si limitele verificarii. [13 · Backlog](13-implementation-backlog.md) pastreaza criteriile de acceptare si dependintele.
- [16 · Plan de consolidare](16-consolidation-plan.md) a inceput cu [T47](06-evidence-memory.md). Testele confirma recuperarea versiunii curente la k=1 si k=5. T06 acopera izolarea surselor si revocarea accesului la livrare. [T11](16-consolidation-plan.md#t11-reconciliere-fara-watcher) a trecut pe Windows. Raman de verificat WSL si Linux.
- [17 · Pregatirea lansarii](17-release-readiness.md) recomanda amanarea versiunii 1.0 pana la demonstrarea corectitudinii, a migrarii reversibile si a compatibilitatii pe platformele asumate.

T13–T15 sunt implementate pentru context v0. Decizia ramasa este **T16**, evaluarea beneficiului pentru agent. In auditul Sprint 0, activarea clasarii a crescut Top 1 de la 30 la 49 din 60 de cazuri pereche. Doar 6 din 15 descrieri au dus la fisierul corect pe primul loc. Pastram contextul la cerere pana la comparatia A3/A4.

Obiectivul 1.0 este ca un agent sa primeasca dovezi din revizia potrivita, sa vada ce lipseste si sa poata verifica de ce i s-a recomandat un fisier sau un test. Pastram executia locala si compatibilitatea cu utilizatorii actuali.

## Planul initial si estimarile din 12 decembrie 2026

Intervalele de mai jos includ si lucrarile deja executate. Pentru ordinea lucrarilor ramase foloseste [planul de consolidare](16-consolidation-plan.md).

| Etapa | Zile-inginer | Conditie de iesire |
|---|---:|---|
| E0 · Baseline si corectitudine | 18–30 | Baseline reproductibil, F1 si F2 acoperite, izolare pentru fluxurile noi |
| E1 · Context v0 | 21–37 | Experiment A arata castig fara pierdere de calitate sau restrangem scope-ul |
| E2 · Index si identitate | 31–53 | Generatii coerente, worktrees izolate si identitate fara uniri ambigue |
| E3 · Memorie verificabila | 15–26 | Faptele expirate nu revin drept actuale in setul de control |
| E4 · Impact si context v1 | 20–34 | Compara cu ownership, valideaza contextul v1 si pastreaza suita completa |
| E5 · Continuitate si integrare | 17–30 | Reia sesiunea fara transfer de drepturi, publica nivelurile de suport |
| E6 · Stabilizare si lansare | 11–19 | Matrice semnata, downgrade repetat, decizie explicita de livrare |
| E7 · Cercetare optionala | 16–32 | Fiecare ipoteza se compara separat cu varianta simpla |

E0–E6 insumeaza **133–229 zile-inginer** pentru toate cele 47 de taskuri din planul de livrare, inclusiv adaptoarele conditionale. E7 adauga separat 16–32 zile pentru cinci experimente. Intervalele sunt estimari proprii rezultate din backlog. Nu sunt termene promise. La 15 zile efective de implementare pe luna, planul integral de livrare ocupa aproximativ 9–16 luni pentru un inginer. Reestimeaza dupa E0 si dupa pilot. Reducem mai intai adaptoarele optionale, pastram verificarile de izolare si revenire.

## Dependinte de produs

```mermaid
flowchart TD
  A["E0 · Baseline si contracte"] --> B["E1 · Pilot context"]
  B --> C["E2 · Generatii si graf"]
  C --> D["E3 · Memorie verificabila"]
  C --> E["E4 · Impact si teste"]
  D --> V["Context v1"]
  E --> V
  V --> F["E5 · Continuitate"]
  F --> G["E6 · Candidat 1.0"]
  B -.-> H["E7 · T48 dupa T16, optional"]
  G -.-> I["E7 · Alte experimente optionale"]
```

Etapele sunt puncte de control. Dependintele tehnice exacte sunt in backlog. Schema temporala poate incepe dupa T17. Intreruperea pilotului impune replanificarea T35 si T38 si a criteriilor pentru release, fara a declara taskurile dependente finalizate.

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

Documentele descriu directia propusa. Nicio functie noua, migratie sau publicare nu este activata prin acest plan.

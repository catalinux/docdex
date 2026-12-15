# Docdex 1.0 · Master plan

**Plan initial din 12 decembrie 2026 · audit la 8233ba4 · prioritati revizuite la 15 decembrie 2026**

## Urmatoarea livrare

[Revizia din 15 decembrie](14-context-intelligence.md) leaga cercetarea comparativa de backlog. Verifica mai intai ce versiune ruleaza si compara originalul cu fork-ul pe acelasi corpus. Prioritatea este un apel de context verificabil, cu buget masurat (T13–T16). Imediat dupa T16 programeaza experimentul optional T48 pentru descrieri in limbaj natural, in paralel cu E2. Decizia de a folosi un model depinde de rezultatele experimentului B.

Obiectivul 1.0 este ca un agent sa primeasca dovezi din revizia potrivita, sa vada ce lipseste si sa poata verifica de ce i s-a recomandat un fisier sau un test. Pastram executia locala si compatibilitatea cu utilizatorii actuali.

**Prima decizie este daca un singur apel de context imbunatateste rezolvarea taskurilor.** Incepem cu o comparatie reproductibila. Corectam identificarea fisierelor din diff si verificam cazurile in care memoria veche ocupa toate rezultatele. Daca pilotul nu ajuta, pastram corectiile si oprim extinderea automata a contextului.

## Secventa de livrare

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

## Planul initial pentru primele zece zile

- Zilele 1–3, T01. Fixeaza corpusul si oracolul. Foloseste un exemplu Git cu a/x.ts si un exemplu de memorie cu doua versiuni.
- Zilele 4–8, T02. Ruleaza fixture-uri offline si defineste raportul comun. Inregistreaza baseline-ul pe commitul initial inainte de a masura corectii.
- Zilele 9–10, incepe T03. Dupa baseline, T04, T47 si T05 se pot executa independent. T06 precede T07. Nu expune operatii noi inainte de aceste verificari.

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

## Documente

- [00 · Audit tehnic si constatari](00-current-state-audit.md)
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

Documentele descriu directia propusa. Nicio functie noua, migratie sau publicare nu este activata prin acest plan.

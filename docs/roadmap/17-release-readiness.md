# 17 · Pregatirea lansarii 1.0

**25 decembrie 2026 · NO-GO recomandat pentru 1.0 · baza `4d00743`**

[T47](06-evidence-memory.md) si [T06](16-consolidation-plan.md) au trecut testele locale in Sprint 1. Beneficiul contextului implicit ramane de demonstrat, iar matricea de instalare ramane incompleta. [T17](12-migration-strategy.md#t17--restaurare-verificata-pe-windows) a trecut proba offline pe Windows. Aceste constatari sunt suficiente pentru amanarea unui candidat. Acesta este un punct de control tehnic. T46 ramane decizia formala dupa evaluarea candidatului.

## Matrice de verificare

| Control | Stare dupa inceperea S2 | Proba ceruta pentru inchidere | Responsabil propus |
|---|---|---|---|
| Build si teste de baza | Partial · [Windows la `eaac73f`](18-weekly-plan.md#starea-primei-saptamani), 1.000 teste Rust de biblioteca, 9 de integrare si 162/162 de evaluare cu Python 3.13, PyMuPDF si Tesseract. Trei probe de performanta ignorate | Repeta suitele Rust si evaluarea pe fiecare platforma asumata, cu aceeasi revizie pentru binar, daemon si rezultate. Ataseaza omisiuni si justificari. | CI |
| Corectitudine T47, T11 | Verificat in S1 · T47 local, [T11 pe Windows, Linux si WSL 2](16-consolidation-plan.md#t11-reconciliere-fara-watcher) fara watcher la `f2fb0cf` | Teste k=1/5, istoric, rezultat partial, simulare fara scrieri, stergere si editare fara watcher pe cele trei medii | Memorie si index |
| Valoare T16, T34, T35 | Deschis · [pilot T16 la cald](evidence/t16-pilot.json), 18/21 probe reusite cu A3 si 21/21 cu A4. Intrarea totala cu cache ramane necunoscuta | Experimente A si C, v1 pe corpus separat si B doar daca intra modelul optional. Aplica pragurile din [03](03-evaluation-framework.md) sau restrange explicit produsul si actualizeaza dependintele. | Evaluare |
| Migrare T17–T20 si memorie T26–T30 | Partial · [T17 cu pachete instalate local](12-migration-strategy.md#t17--restaurare-verificata-pe-windows) pe Windows si T26 verificat in [CI pe Linux si Windows](https://github.com/catalinux/docdex/actions/runs/52138666007). Revenirea automata refuza o generatie modificata. [T18 si T19](18-weekly-plan.md#progres-in-saptamana-2) au probe izolate. Integrarea in index ramane deschisa. | Repeta [matricea RC](12-migration-strategy.md#matrice-rc) pe pachetele candidatului cu serviciul instalat. Verifica si proiectiile, permisiunile si izolarea dupa upgrade si revenire. | Stocare |
| Continuitate T36–T39 | Partial · graf de sesiune accesibil | Doua sesiuni si doi clienti refac aceeasi stare fara aprobari transferate. Verifica expirare, revocare si delta fata de manifestul intreg. | MCP |
| T43 · Performanta si recuperare | Deschis · fara profil complet | Pe 10k si 100k fisiere, minimum 3 porniri reci si 1000 cereri calde per profil. Publica p50/p95/p99, RSS, CPU, disc, handles, timp de actualizare si recuperare conform [11](11-performance.md). Nivelul 1M ramane exploratoriu. | Runtime |
| T44 · Confidentialitate | Partial · [manifest](07-egress-manifest.md) si teste locale T06 de izolare si revocare | Zero continut inter-repo, zero transmisii nepermise si zero secrete sintetice in loguri sau export. Confirma izolarea dupa revocare, retentia si stergerea inclusiv in cache. | Reviewer de confidentialitate |
| T45 · Candidat | Neinceput | Dupa T34/T36/T38/T39/T43/T44, pachet versionat, checksum, build_id, jurnal, instalare si restaurare repetata pe matricea de mai jos | Maintainer |
| T46 · Decizie | In asteptarea T45 | Completeaza [checklistul](12-migration-strategy.md#checklist-gono-go) cu nume, data, dovezi, exceptii, rollback si conditii de reluare. Publicarea cere o decizie separata. | Responsabil de lansare |

## Matrice minima pentru candidatul T45

| Mediu | Instalare curata | Upgrade 0.2.103 | Revenire dupa scrieri | CLI, MCP stdio, IPC si HTTP |
|---|---|---|---|---|
| Windows | De demonstrat | De demonstrat | De demonstrat | De demonstrat |
| Linux | De demonstrat | De demonstrat | De demonstrat | De demonstrat |
| macOS | De demonstrat | De demonstrat | De demonstrat | De demonstrat |

Pentru fiecare mediu, verifica un client existent si unul cu negociere de capabilitati. Include anulare, operatii necunoscute, repo lipsa, repo protejat si doua worktree-uri. Repeta offline, cu memoria repo activa/inactiva, profil global fara LLM si preferinte personale dezactivate. Pentru configuratia server aplica doar suportul declarat. Testul T11 in WSL este o verificare suplimentara.

Fiecare raport identifica revizia, build_id din artefact si daemon, SHA-256, sistemul, configuratia, datele de intrare, rezultatul asteptat si observat, durata, erorile si legatura la dovada redactata. O celula fara proba ramane deschisa. Rezultatele din [Sprint 0](15-current-state-audit.md) sunt referinta de dezvoltare.

## Oprire si revenire

1. Opreste extinderea la pierdere de date, acces neautorizat, incompatibilitate nedeclarata sau restaurare esuata. Dezactiveaza capabilitatea afectata si pastreaza jurnalul.
2. Opreste scrierile controlat. Conserva separat snapshot-ul consistent, WAL si modificarile aparute dupa upgrade. Verifica daca formatul anterior poate reprezenta datele noi.
3. Daca exista conversie inversa verificata, restaureaza intr-un spatiu izolat, compara datele si drepturile si comuta doar dupa validare. Daca lipseste, blocheaza downgrade-ul automat si reconciliaza explicit scrierile noi.
4. Redeschide evaluarea numai dupa ce cazul initial trece, restaurarea este repetabila si responsabilul a atasat dovezile. Completeaza T46 chiar daca decizia ramane amanarea.

[Master plan](README.md) · [Audit](15-current-state-audit.md) · [Plan de consolidare](16-consolidation-plan.md)

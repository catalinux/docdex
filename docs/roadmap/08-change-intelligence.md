# 08 · Impactul modificarilor si testele afectate

T04, T31–T34 si T40–T42. Punctul de plecare este [collect_impact_context](../../src/orchestrator/waterfall.rs#L578). Pastreaza compatibilitatea cautarii cu diff pentru working tree, staged si range.

## De la diff la recomandare

1. Separa identitatea fisierului de intervalele hunks. Deriva status, old_path si new_path din metadata Git delimitata fara ambiguitati. Coreleaza separat intervalele celor doua versiuni. Declara daca fisierele untracked sunt incluse.
2. Pentru stergere foloseste definitia si dependentii din snapshotul anterior. Pentru adaugare foloseste noua versiune. Pentru mutare evalueaza ambele. Daca lipseste baza, nu prezenta impactul drept complet.
3. Suprapune intervalele peste simboluri. Daca lipsesc, treci la fisier sau pachet. Parcurge muchiile inverse cu visited si limite de timp, adancime si volum. Separa ce consuma modulul de cine depinde de el.
4. Pentru fiecare test pastreaza motivul cel mai direct si traseele alternative compacte. Prioritizeaza dovezi de executie actuale, dependinte demonstrate si ownership. Co-modificarea istorica doar adauga candidati. Nu reduce suita pe baza unei simple corelatii.
5. Rezultatul include radacini, impact direct si indirect, teste, acoperire, muchii nerezolvate, motiv de fallback si necesitatea suitei complete. Nu executa automat comenzi din repo.

## Trasee si teste

T31 urmareste apelurile in sensul executiei intre doua simboluri si in sens invers pentru impact. Pentru fiecare pas arata tipul relatiei si linia sursa. Un traseu static ramane o posibilitate. Cand T40 este activ, raporteaza separat pasii confirmati de observatii pentru buildul analizat. La limita de adancime sau la un apel dinamic nerezolvat, marcheaza traseul partial.

Pentru T41, porneste de la un apel din clientul TS si rezolva metoda HTTP, calea normalizata, operatia OpenAPI si functia serverului. Verifica doua metode pe aceeasi cale si doua servicii cu aceeasi ruta. Pastreaza separat rezultatele ambigue. [GitNexus](https://github.com/nxpatterns/gitnexus/blob/main/docs/mcp-reference.md) descrie navigarea intre simboluri si harta rutelor.

T33 foloseste acelasi traseu pentru a explica recomandarea unui test. T34 compara cu suita completa pe acelasi istoric si publica testele omise grupate dupa veriga lipsa. Pentru [T55](13-implementation-backlog.md#estimarea-extensiilor), foloseste aceleasi radacini din diff si raporteaza separat sectiunile de documentatie de revizuit. O mentiune in documentatie nu intra in calculul dependentilor executabili.

## Exemplu de fixture

Parent.vue foloseste Child.vue. Child.vue importa money.ts, iar checkout.spec.ts incarca Parent.vue. Modificarea unui export din money.ts trebuie sa explice traseul invers pana la test. Daca importul este dinamic necunoscut, pastreaza ce este demonstrat si recomanda pachetul complet. Daca money.ts dispare, compara cu graful parinte.

## Gate de produs

Pe graful etichetat, minim 90% recall al dependentilor. Pe istoricul cu esecuri cunoscute, minim 95% recall in pilot si rezultat mai bun decat ownership la acelasi buget. Publica false positives, false negatives si cost. Pentru configuratii comune, lipsa de baseline, graf trunchiat sau limbaj nesuportat, recomanda suita completa. Chiar dupa pilot CI continua sa ruleze suita normala pana la o decizie distincta.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

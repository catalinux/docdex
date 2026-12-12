# 10 · Invatare controlata

T03, T32, T36 si T48–T52. In prima iteratie, imbunatatirea se face prin reguli versionate si date validate local. Nu activa colectare suplimentara sau antrenare prin simpla utilizare.

## Bucla de feedback

1. Cu opt-in inregistreaza identificatori locali, clasa taskului, referinte oferite, intervale utilizate, cost, rezultat de test si interventii. Continutul brut si preferintele globale sunt excluse.
2. Separa semnalele. Un fisier citit poate fi irelevant. Un patch aplicat poate fi incorect. O cauza confirmata necesita regresie inainte si verificare dupa sau confirmare explicita consemnata.
3. Pentru debugging pastreaza eroare normalizata, mediu, versiune, incercari, cauza, remediu, test si conditii de aplicare. Trateaza matching-ul istoric ca sugestie. Invalideaza referintele la schimbari de cod.
4. Ruleaza offline pe un split temporal si un set de repo-uri nefolosite pentru reglare. Pastreaza configuratia veche pentru revenire. Schimbarea rankingului necesita comparatie pereche.
5. La stergerea unei observatii, invalideaza agregatele sau modelele dependente. Daca nu poti respecta retragerea, nu antrena un model persistent.

## Portofoliu dupa nucleul 1.0

| Ipoteza | Comparator | Motiv sa oprim |
|---|---|---|
| Reranker, embedding sau PPR imbunatatesc cautarea | lexical + simboluri, pe clase | Sub pragul B sau prea multa memorie |
| Teste si trasee de executie identifica dovezi mai bune | graf static | Beneficiu dependent de viitor sau acoperire rara |
| Modelul poate estima cand sa se abtina | regula de acoperire | Calibrare slaba, mai multe raspunsuri eronate |
| Istoricul prezice riscul | ownership | Nu generalizeaza temporal sau intre limbaje |
| Legaturi intre proiecte private | contract local publicat explicit | Lipsa autorizarii bilaterale sau revocare incompleta |

Pentru delegarea deja existenta, masoara costul complet inclusiv pregatire, verificare, retry si escaladare. Separa estimarea din preturi de costul observat. Nu atribui economii unei rulari fara comparator.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

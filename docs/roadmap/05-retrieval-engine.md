# 05 · Retrieval si calitatea indexului

T08–T12, T15 si T48. Obiectivul imediat este ca prima pagina sa contina dovezi utile pentru intentia utilizatorului. In sesiunea initiala, toate cele patru rezultate pentru affected tests au fost rapoarte JSON din artifacts/tests. Observatia nu este un benchmark repetat si nu justifica excluderea tuturor JSON-urilor.

| Caz | Regula propusa | Contraexemplu de test |
|---|---|---|
| Cale explicita | Rezolva direct in scope, pastreaza excluderile ferme | Un raport indexat cerut explicit ramane accesibil |
| Simbol | Exact inainte de alias, apoi definitii si referinte | Doua clase cu acelasi nume in pachete diferite |
| Stack trace | Extrage cale, linie, mesaj si apoi vecini | Cale Windows si mesaj in log generat |
| Cerere libera | Lexical cu vocabular local si fuziune optionala | Acronim comun mai multor module |
| Investigatie CI | Permite rapoarte si teste cu eticheta de origine | Un raport nu trebuie eliminat pentru ca este generat |

## Ordinea schimbarii

1. Pastreaza politica de includere din index/ignore_rules. Pentru fisiere admise calculeaza separat semnale generated, vendor, minified, repetitie si tip. Nicio exceptie de ranking nu readuce fisiere excluse.
2. Aplica retrogradarea inainte de taierea finala top-k, altfel rezultate bune pot ramane in afara ferestrei. Limiteaza candidatii intermediari si raporteaza truncarea. Schimbarea ponderilor nu necesita reindexare daca semnalele sunt disponibile.
3. Afiseaza motiv, scor pe semnal cand exista, rang initial si final, origine si interval. Pastreaza explicatiile scurte din Hit. Urmareste doar valori agregate implicit.
4. Testeaza un corpus cu cod scris manual, lockfile, bundle, fixture JSON, snapshot, fisier generat dar editabil si manifest de build. Publica false positives si false negatives pe fiecare clasa.
5. Activeaza reguli noi intai in comparatie paralela fara a modifica rezultatul livrat. Revino la rankingul vechi prin configuratie daca scade calitatea. Evalueaza scriptul C2LLM separat, fara sa presupui ca strategia lui este deja activa in search.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

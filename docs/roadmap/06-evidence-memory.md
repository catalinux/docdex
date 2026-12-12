# 06 · Memorie verificabila

T47 si T26–T30. Separa ce era valabil in cod de ce stia sistemul la un moment dat. Nu copia conversatii intregi in memoria repo.

## Contract de date propus

| Entitate | Cheie si continut minim | Restrictie |
|---|---|---|
| Fact | repo, fact_id, tip, afirmatie, autor, status | Preferintele globale raman in profil |
| Event | event_id, fact_id, actor, recorded_at, tip, motiv, idempotency_key | Repetarea unei cereri nu creeaza o noua versiune |
| Validity | valid_from, valid_to, revision, worktree | Timpul necunoscut ramane necunoscut |
| Evidence | snapshot, path, range, digest, lineage_id optional, tip sursa | Verifica dreptul si continutul la rezolvare |
| Relation | inlocuieste, contrazice sau confirma, plus motiv | Nu accepta cicluri de supersesiune |

Exemplu: luni s-a schimbat o regula, iar miercuri a fost observata. Pentru marti, interogarea cu informatia cunoscuta marti intoarce starea cunoscuta atunci. Interogarea pentru aceeasi marti facuta cu datele de joi include corectia de miercuri. Branch-urile divergente necesita si revizie, nu pot fi ordonate numai dupa ora.

## Scriere, citire si retragere

1. Valideaza repo si actor, extrage referintele si verifica hash-ul. Scrie evenimentul si actualizeaza proiectia locala intr-o tranzactie. Daca vectorizarea lipseste, pastreaza statutul proiectiei explicit. Profilul global ramane independent de optiunea memory.
2. Pentru fapte care descriu codul, fara dovada suficienta foloseste unverified. La invalidarea unei surse marcheaza needs_revalidation prin indexul invers. Un rename sigur permite reatasarea numai dupa verificarea continutului. O regula de proiect poate avea drept sursa o decizie explicita.
3. La recall curent filtreaza inainte de limita finala si verifica din nou la consum, inclusiv in wakeup. Daca fereastra e epuizata returneaza partial. Pastreaza vechiul comportament pentru clientii care nu au negociat modul strict.
4. Pentru conflict pastreaza ambele afirmatii ca disputed. Un timestamp mai nou nu rezolva singur conflictul. La decizie explicita treci in superseded sau retracted. Nu schimba regulile profilelor pe baza unui commit.
5. Compactarea incepe cu preview. Stergerea autorizata trebuie propagata la proiectii, vectori, KG, cache si capsule gestionate local. Nu promite revocarea copiilor deja exportate. Jurnalul nu pastreaza text sters printr-o copie ascunsa.

## Teste de blocare

Migrare cu metadata legacy, doua actualizari concurente, eroare intre jurnal si proiectie, reindexare dupa rename, sursa stearsa, query istoric si actual, repo B cu acelasi hash, profil fara embedder si memorie dezactivata. Prag propus: zero fapte expirate prezentate drept verificate in setul de mutatii controlate. Raporteaza separat afirmatiile valide omise, pentru a evita succesul trivial prin raspuns gol.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

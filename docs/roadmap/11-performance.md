# 11 · Performanta si fiabilitate

T10, T11, T18, T23 si T43. Tabelul reproduce tintele de cercetare pentru validare. Valorile nu sunt rezultate Docdex. Nivelul de un milion de fisiere este exploratoriu pana cand exista date si hardware adecvat.

| Corpus | Indexare rece metadata + lexical | p95 cautare calda exacta/BM25 | Actualizare sintaxa / semantic | RAM rezident |
|---|---:|---:|---:|---:|
| 10k fisiere | <60 s | <50 ms | <300 ms / <2 s | <500 MB |
| 100k | <10 min | <100 ms | <500 ms / <5 s | <1.5 GB |
| 1M | <90 min | <250 ms | <1 s / amanat | <4 GB activ |

## Protocol

1. Extinde benches/indexing_bench.rs cu distributie controlata de marimi, limbaje, adancimi, fan-out si fisiere generate. Publica numarul admis si exclus, bytes si cardinalitatea grafului. Include un corpus real autorizat.
2. Inregistreaza model CPU, RAM, sistem de fisiere, SSD, versiune OS, build_id, configuratie si concurenta. Incepe pe Windows NVMe, repeta pe Linux si macOS Apple Silicon. Marcheaza lipsurile. Separa stocarea de retea si WSL.
3. Masoara separat initializare, prima interogare, cautare calda, scriere pana la rezultat vizibil si timpul pana la graful actualizat. Trei porniri la rece si minimum 1000 cereri calde per profil propus. Raporteaza p50/p95/p99 si maxime, CPU idle, RSS maxim, disc, numar de handles si esecuri.
4. Izoleaza F5 cu aceeasi radacina si 10 muchii cerute, apoi mareste graful distant. Compara constructii de adiacenta, RAM si latenta dupa invalidare. Un cache nou se justifica doar prin imbunatatire masurata.
5. Simuleaza evenimente duplicate si pierdute, timestamp conservat, branch switch, scriere partiala, disc plin, blocaj temporar si restart in timpul publicarii. Verifica ultimul snapshot coerent si reluarea fara dublari.

## Control de resurse

Cozile au limita, operatiile interactive au prioritate, verificarile de hash ruleaza incremental. Daca bugetul e depasit, evacueaza date derivate inactive si amana semantic. Nu elimina fapte durabile pentru a face loc unui cache. La inchidere verifica watcher, procese LSP, lock-uri si hibernare prin cicluri repetate.

La E0 fixeaza un plafon per platforma din baseline si documenteaza abaterile fata de tintele de mai sus. O regresie p95 mai mare de 10% pe acelasi profil cere investigatie si decizie inainte de release. Nu promova un nivel nemasurat.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

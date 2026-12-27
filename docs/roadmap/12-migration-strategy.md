# 12 · Migrare, compatibilitate si decizie de lansare

> Vezi [matricea din Sprint 0](17-release-readiness.md) pentru dovezile disponibile si verificarile inca deschise.

T17 si T43–T46. Prima migrare se repeta pe copii izolate. Nu folosi starea activa pentru exercitii de revenire. Versiunea npm singura nu identifica fork-ul. Compara build_id al artefactului cu /v1/build-info, conform [documentatiei fork-ului](../vue-fork.md).

**[Proba S1 pe Linux si Windows](https://github.com/catalinux/docdex/actions/runs/52134978769) la `bc7352e`.** [Procedura offline](../ops/offline-state-migration.md) din `007d8ca` foloseste o copie inghetata si un director privat separat. [Testele CLI](../../tests/migrate_state.rs) verifica restaurarea inaintea unei scrieri si refuzul dupa modificarea bazei. Chiar si un fisier nou, de exemplu `config.toml` creat de daemon, poate bloca revenirea automata. Pastreaza ambele generatii pentru reconciliere. Testul cu doua worktree-uri la acelasi HEAD a pastrat datele, registrul si permisiunile. Matricea RC cere separat verificarea pachetelor instalate. Conversia inversa a scrierilor noi ramane indisponibila.

## Ordinea schimbarii

| Pas | Actiune | La esec |
|---|---|---|
| 1. Inventar | Fixeaza versiuni, scope, spatiu, drepturi si manifest de integritate. Separa date regenerabile de fapte, profil si conversatii. | Refuza migrarea incompleta. Pastreaza citirea veche. |
| 2. Copie consistenta | Opreste scrierile controlat sau foloseste snapshot SQLite consistent inclusiv WAL. Pastreaza cheile separat si verifica restaurarea in mediu izolat. | Nu avansa daca restaurarea nu poate fi verificata. |
| 3. Construire paralela | Genereaza noile structuri in alt namespace cu jurnal idempotent. Converteste graf v1 prin v2, apoi v3. Marcheaza sursele istorice fara digest. | Reia de la ultima etapa verificata. Nu edita copia initiala. |
| 4. Comparatie | Ruleaza citiri vechi/noi pe acelasi manifest. Compara numar de entitati, relatii, permisiuni, Unicode, tombstones si raspunsuri. | Izoleaza diferentele neexplicate si blocheaza comutarea. |
| 5. Activare limitata | Schimba atomic referinta la generatie dupa ce toate straturile obligatorii sunt gata. Activeaza pe un singur repo voluntar. | Dezactiveaza capabilitatea si revino la ultima generatie compatibila. |
| 6. Scrieri dupa upgrade | Pastreaza jurnal de schimbari permis si proba de conversie inversa. Daca vechiul format nu reprezinta date noi, blocheaza downgrade-ul automat. | Ingheata scrierile si reconciliaza explicit inainte de restaurare. Nu suprascrie date noi cu backup vechi. |
| 7. Extindere | Activeaza gradual dupa testele de izolare si stabilitate. Curata spatiul vechi doar dupa expirarea ferestrei aprobate si preview. | Pastreaza backup-ul conform politicii si investigheaza. |

## Matrice RC

- Windows, Linux si macOS pe platformele declarate. Instalare noua si upgrade din 0.2.103. Compara binarul, checksum, manifestul si daemonul efectiv pornit.
- CLI, MCP prin bridge stdio, IPC si HTTP. Client legacy si client cu capabilitati negociate. Verifica operatii necunoscute, anulare, lipsa repo si credentiale invalide.
- Memorie repo activa/inactiva, profil global disponibil fara LLM, personal preferences dezactivate, instalare fara retea, repo protejat si doua worktree-uri. Exercita si configuratia server numai daca este declarata suportata.
- Extinde workflow-urile curente pentru suitele noi. Foloseste runner-ul Docdex cand acopera tinta si hook-ul pre-commit pentru staged. Pastreaza verificarile native de CI pentru suitele si platformele relevante. Inregistreaza exact ce a rulat.

## Checklist go/no-go

- [ ] Responsabilul tehnic ataseaza commit, build_id, jurnal de migrare, comparatie de date si restaurare demonstrata.
- [ ] Responsabilul de evaluare ataseaza A, B daca se livreaza ranking optional, C pentru selectia de teste si profilurile de performanta. Nivelele nevalidate raman experimentale.
- [ ] Reviewerul de confidentialitate confirma izolarea, traficul declarat, retentia, stergerea si lipsa secretelor din exporturi pe matricea verificata.
- [ ] Maintainerul valideaza smoke, instalare, documentatie, limitari si lista de modificari incompatibile. Orice pierdere de date, acces neautorizat, incompatibilitate nedeclarata sau restaurare esuata blocheaza livrarea.
- [ ] Decizia finala consemneaza responsabil, data, exceptii, rollback si criteriu de reluare. Aprobarea planului nu publica artefacte.

Un singur maintainer poate detine mai multe roluri. Fiecare verificare necesita dovada separata.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

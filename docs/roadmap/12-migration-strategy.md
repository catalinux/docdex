# 12 · Migrare, compatibilitate si decizie de lansare

> Vezi [matricea din Sprint 0](17-release-readiness.md) pentru dovezile disponibile si verificarile inca deschise.

T17 si T43–T46. Prima migrare se repeta pe copii izolate. Nu folosi starea activa pentru exercitii de revenire. Versiunea npm singura nu identifica fork-ul. Compara build_id al artefactului cu /v1/build-info, conform [documentatiei fork-ului](../vue-fork.md).

**[Proba S1 pe Linux si Windows](https://github.com/catalinux/docdex/actions/runs/52134978769) la `bc7352e`.** [Procedura offline](../ops/offline-state-migration.md) din `007d8ca` foloseste o copie inghetata si un director privat separat. [Testele CLI](../../tests/migrate_state.rs) verifica restaurarea inaintea unei scrieri si refuzul dupa modificarea bazei. Chiar si un fisier nou, de exemplu `config.toml` creat de daemon, poate bloca revenirea automata. Pastreaza ambele generatii pentru reconciliere. Testul cu doua worktree-uri la acelasi HEAD a pastrat datele, registrul si permisiunile. Conversia inversa a scrierilor noi ramane indisponibila.

## T17 · Restaurare verificata pe Windows

Am instalat in acelasi prefix npm temporar pachetele pregatite din tagul [v0.2.103](https://github.com/bekirdag/docdex/releases/tag/v0.2.103) si din `9384b10`, apoi am reinstalat versiunea initiala. Am folosit instalatorul local cu binare verificate si am dezactivat scripturile automate si configurarea serviciului. Ambele pachete afiseaza `0.2.103`. Pentru fork, `/v1/build-info` a confirmat commitul si identificatorul `b146776a-1d5a-4a83-85a5-8631063ee607` din [artefactul Windows](https://github.com/catalinux/docdex/actions/runs/52138666007/artifacts/17988282446).

| Executabil Windows x64 | SHA-256 |
|---|---|
| Original 0.2.103 | `ee14935b944dc146ccbea0c854bce573099fbf02062cef30d27e2223408286de` |
| Fork la `9384b10` | `a946086b1ea6350a3a78aa3f027532e592f55ccfc5fa20b3e7314b85414f3c19` |

1. Daemonul original a scris cate o memorie Unicode in doua repo-uri temporare cu acelasi nume, cu un serviciu local simulat pentru embeddings. Dupa oprire am copiat bazele si metadatele si am verificat doua migrari independente.
2. **Revenire curata.** Jurnalul a trecut din `Active` in `Restored`. Dupa reinstalare, daemonul original a recitit prin HTTP exact memoria fiecarui proiect, cu aceleasi ID-uri si schema v1. Cele noua fisiere sursa au pastrat aceleasi sume SHA-256.
3. **Revenire dupa scrieri.** Fork-ul a citit datele vechi fara sa le atribuie o valabilitate inventata. A scris si a regasit cate o memorie noua cu interval explicit. Revenirea s-a oprit la fisierul suplimentar `config.toml`, iar jurnalul a ramas `Active`. SQLite a confirmat schema v2 si ambele randuri in fiecare proiect. Separat, [proba CLI](../../scripts/evaluation/t17_migration_blackbox.py) a demonstrat refuzul la modificarea bazei fara acest fisier.

Aceasta proba acopera migrarea offline T17. Instalarea completa cu serviciu si celelalte platforme raman in matricea candidatului.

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

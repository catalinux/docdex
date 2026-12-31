# 09 · Continuitate intre sesiuni si agenti

T37–T39. Refoloseste [wakeup](../../src/mcp_server/conversation.rs#L868), harta de proiect si referintele de context. O capsula este un manifest exportabil la cerere. Nu copia automat arhiva de conversatii.

## Continut minim

| Camp | Regula |
|---|---|
| schema, repo, revision, overlay, generation | Identifica starea. O adresa absoluta locala nu este o identitate portabila. |
| task, decizii, incercari respinse | Texte concise, revizuibile, fara credentiale ori instructiuni cu autoritate implicita |
| evidence_refs si patch_digest | Referinte si digesturi implicite. Patch brut numai la cerere autorizata. |
| verificari | Comanda descrisa, build, rezultat, timp si scope. Separat planned, passed, failed, skipped |
| necunoscute, expirare si provenienta | Nicio aprobare istorica transferata. Politica actuala se reaplica la import. |

## Protocol

Exportul verifica fiecare referinta si arata previzualizarea redactata. Importul valideaza schema si repo-ul, rezolva digesturile si afiseaza ce s-a schimbat. Pentru un alt worktree fara patch-ul local, marcheaza baza incompleta. Nicio comanda nu ruleaza la import.

T37 permite reluarea in trei pasi, dupa exemplul [Claude-Mem](https://github.com/thedotmack/claude-mem/blob/main/plugin/skills/mem-search/SKILL.md#L8). Afiseaza intai un sumar cu ID, data, sursa, validitate si cost estimat in tokeni. La selectie arata evenimentele apropiate in timp. Incarca detaliile doar pentru ID-urile cerute. Refoloseste cautarea in conversatii, cronologia si citirea episoadelor. Reverifica accesul si actualitatea la fiecare pas, inclusiv daca o sursa dispare dupa afisarea sumarului.

Delta contine base_manifest_id, target_manifest_id, added, removed si replaced. Aplica atomic doar daca baza si drepturile coincid. Recalculeaza ID-ul dupa aplicare, iar la eroare cere manifest complet. Invalideaza proiectia daca drepturile sunt revocate sau o sursa a fost stearsa.

## T37

`docdex_wakeup` accepta optional `capsule` in scope-ul proiectului. Omiterea campului cere contextul obisnuit. Valoarea explicita `null` si bugetul `max_tokens=0` sunt invalide. Pregateste la importul conversatiei un obiect `metadata.handoff` cu un rezumat explicit. Datele obisnuite din transcript, profil, aprobari si metadatele alaturate nu intra in capsula. Un obiect `handoff` poate avea forma urmatoare.

```json
{
  "task": "Verifica schimbarea parserului",
  "events": [
    {"kind":"decision","at_ms":100,"text":"Pastram raspunsul v2"},
    {"kind":"rejected","at_ms":101,"text":"Varianta cu rescrierea indexului"},
    {"kind":"verification","at_ms":102,"command":"cargo test","build":"debug","scope":"parser","duration_ms":900,"result":"passed"},
    {"kind":"unknown","at_ms":103,"text":"Comportamentul pe macOS"}
  ]
}
```

Include in `evidence_refs` un obiect care asociaza caile relative cu digesturile SHA-256 ale fisierelor indexate. `patch_digest` este un digest declarat optional. Rezultatele acceptate sunt planned, passed, failed si skipped. Textul este informativ. Serverul nu executa comenzile si nu importa drepturi.

1. Cere `capsule={"operation":"export","session_id":"…"}` pentru manifestul de previzualizare. Include sarcina, identificatorii si rezultatele, fara corpurile evenimentelor.
2. Trimite acest obiect ca `manifest` impreuna cu `operation` la fiecare apel. `import` si `summary` arata starea curenta si costul estimat. `timeline` listeaza cronologic evenimentele. `details` cere suplimentar un vector `ids` cu identificatorii selectati.
3. [Implementarea](../../src/conversations/recall/capsule.rs) reconstruieste manifestul din arhiva locala si verifica politica sursei, revizia, generatia si continutul referintelor la fiecare pas. La schimbare, importul semnaleaza `incomplete` si celelalte etape refuza continuarea. Dupa stergere sau redactare trebuie refacuta sursa autorizata.

Limite locale de 7 zile de la importul conversatiei, 32 de evenimente, 12 fisiere de cel mult 2 MiB fiecare si 256 de octeti per text. Filtrele pentru credentiale si aprobari sunt euristice. Revizuieste rezumatul inainte de a-l introduce. O capsula depinde de accesul la aceeasi arhiva si nu poate restaura singura un alt checkout. T38 trateaza delta intre manifeste.

## Probe

Clientul A exporta o sesiune neterminata. Clientul B reia local aceeasi revizie, apoi o revizie cu rename si un test modificat. Verifica egalitatea referintelor in primul caz si retragerea rezultatului vechi in al doilea. Repeta cu un profil diferit, alta radacina, o capsula expirata si un secret sintetic. Compara cu wakeup curent la aceeasi sarcina. Masoara reluarile corecte, numarul de citiri si totalul tokenilor pana la prima actiune corecta, inclusiv detaliile deschise ulterior.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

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

## Probe

Clientul A exporta o sesiune neterminata. Clientul B reia local aceeasi revizie, apoi o revizie cu rename si un test modificat. Verifica egalitatea referintelor in primul caz si retragerea rezultatului vechi in al doilea. Repeta cu un profil diferit, alta radacina, o capsula expirata si un secret sintetic. Compara cu wakeup curent la aceeasi sarcina. Masoara reluarile corecte, numarul de citiri si totalul tokenilor pana la prima actiune corecta, inclusiv detaliile deschise ulterior.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

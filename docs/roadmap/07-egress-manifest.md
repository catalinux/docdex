# T07 · Manifest pentru trafic extern

API-ul Rust `egress::preview(&request, purpose, policy)` inspecteaza local o cerere
pregatita. Rezultatul se poate serializa cu `serde_json`. Campul `destination`
contine originea URL-ului, fara cale, parametri sau credentiale. `fields` enumera
numele parametrilor, antetelor explicite si cheilor JSON de la primul nivel.
Valorile sunt mascate. `body_bytes` si `query_bytes` masoara corpul si parametrii
codificati, fara antete adaugate de transport sau costul TLS.

## Inventar

| Scop | Destinatie | Date transmise | Conditie prealabila |
|---|---|---|---|
| Discovery | DuckDuckGo, proxy, SearXNG, Brave, Google CSE, Bing, Tavily, Exa, mswarm | Interogare, limite, categorii, optiuni de cautare, identificator de instrument si credentiale de furnizor unde sunt necesare | Web activ, furnizor selectat sau fallback configurat |
| AnswerCache | mswarm web answer-cache | query, provider, context, antet de autentificare | Web activ si cheie configurata |
| Inference | OpenAI compatibil, Zhipu, Ollama | Model, prompt sau mesaje, parametri de generare, extensii si antete configurate | Adaptor selectat |
| Embedding | Ollama HTTP si endpoint-uri compatibile OpenAI | Model, text de vectorizat si optional scopul vectorizarii | Endpoint configurat |
| Registration | mswarm free client | Client, produs, versiune, politica, momentul si tipurile consimtamantului | Inregistrare solicitata sau reinnoirea configuratiei de upload |
| Telemetry | mswarm package ingest | Metadate, identificatori, consimtamant, semnatura, checksum, evenimente si evaluari comprimate | Colectare ceruta, consimtamant acceptat si autentificare disponibila |

## Reguli si limite

- `Policy::default()` refuza accesul. `Purpose::Unclassified` ramane blocat chiar
  cu permisiune explicita. Un scop nou necesita includere explicita in lista
  din `Manifest::inspect`. Fiecare adaptor verifica in continuare propriile conditii.
- `DOCDEX_OFFLINE=1` blocheaza cererile externe acoperite si pastreaza inferenta
  si embedding-ul pe loopback. `DOCDEX_EGRESS_DENY=1` blocheaza si aceste cereri.
  Valorile goale, 0, false, no si off dezactiveaza fiecare comutator.
- Un preview nu acorda permisiune. `send_checked` construieste cererea o singura
  data si verifica aceeasi cerere inainte de transport, inclusiv la retry.
  Clientii HTTP acoperiti nu urmaresc automat redirect-uri.
- Inspectia verifica parametrii decodificati si continutul JSON imbricat.
  Pentru pachetele de telemetrie verifica si continutul gzip, inclusiv la retry.
  Pachetele invalide, sensibile sau mai mari de 64 MiB dupa decomprimare sunt
  marcate cu `quarantined` in metadatele din coada de esecuri. Sunt excluse
  din ciclurile ulterioare de upload si urmeaza retentia existenta de 30 zile.
  Offline sau refuzul global pastreaza pachetele disponibile pentru reluare.
  Antetele de autentificare si credentialele cerute de protocol sunt mascate.
  Detectia bazata pe tipare poate omite secrete necunoscute sau bloca exemple de cod.
- Ollama prin TCP verifica direct corpul serializat. Pentru Ollama CLI,
  `OLLAMA_HOST` absent sau loopback permite procesarea locala in modul offline.
  Alte destinatii urmeaza aceleasi verificari ca pentru Codex, OpenAI CLI,
  Gemini si Claude inainte de lansarea procesului. Refuzul global opreste
  inclusiv Ollama CLI local. Clasificarea foloseste destinatia configurata.
  Traficul intern al proceselor externe, navigarea browserului, descarcarea
  documentelor si alte operatii administrative nu sunt inventariate de acest API.

## Verificare

Testele din `src/egress.rs` compara manifestul cu cererea primita de un transport
simulat. Verifica zero apeluri la refuz, offline, scop necunoscut, secrete
sintetice sau pachet invalid. Politicile explicite din aceste teste sunt
independente de mediul procesului. Testele adaptoarelor folosesc servere locale
si procese de test separate pentru variabilele de mediu ale Ollama CLI.

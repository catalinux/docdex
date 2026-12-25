# Pilot local de context · 20 decembrie 2026

Aceasta este o verificare a simulatorului si a transportului, nu experimentul A
cu agenti reali si nu o decizie de activare pentru T16. Simulatorul primeste un
indiciu explicit, aplica o editare literala si nu foloseste un model. A3 cere
`docdex_search` compact; A4 cere `docdex_task_context` si poate folosi un
fragment inainte de a citi fisierul. Cele doua cai folosesc mecanisme de
retrieval diferite, deci diferenta nu izoleaza doar formatul pachetului.

Pe 12 cazuri sintetice, trei repetitii, fara web sau memorie, A3 si A4 au
obtinut fiecare 33/36 editari corecte atat la prima cerere cat si la reluare;
cazul `job` a esuat pentru ambele. Nu au existat timeout-uri. La prima cerere,
media estimata de input a fost 1063,583 pentru A3 si 343,583 pentru A4; acestea
sunt estimari de octeti/4, nu tokeni facturati. MRR a fost 0,864 pentru ambele,
iar nDCG@10 a fost 0,888 pentru A3 si 0,862 pentru A4. Nu extrapolam rezultatul
la agenti, proiecte reale sau costuri; lipsesc modelul real, setul independent,
validarea pe mai multe proiecte si comparatia cu toate filtrele din T16.

Rularea locala este in `target/evaluation/context-aware-compact-20261220-135313`;
acest director este generat si poate fi curatat. `runs.jsonl` are SHA-256
`29bd68387b81a929c887aa6f40bc4740f63bf7eac26d57dc89c2a7153c5960f0`.
Protocolul este `ae495960b6266e36fc184c06c02b5c17e49408d5cd69d7deb21109fbf63c99db`,
iar binarul folosit are SHA-256
`5587b3450481f2548e7d3eaf5757d27ce9386a1518c0e3f59a1cd6b9107c9435` si build ID
`e55f9bcf-4916-4719-9bde-0fa69e996792`. HEAD era `7fe1d4a` cu modificari
locale; manifestul inregistreaza si amprenta checkout-ului din momentul rularii.
Acea amprenta nu dovedeste singura sursele din care a fost construit binarul.

## Descrieri naturale si ranking structural

Un fixture separat a demonstrat ca interogarea `function` nu gasea o functie
Rust cand cuvantul nu aparea in sursa. A esuat inaintea conectarii T14 la
rankingul structural local si a trecut dupa aceea. Conectarea foloseste
aceeasi selectie locala cu refill si ranking structural ca suprafata search;
nu activeaza web sau documentatie de biblioteci. Filtrul ulterior din waterfall
nu este identic, deci A3 si A4 raman mecanisme distincte.

Pe aceleasi 12 cazuri sintetice, cu descrieri naturale, trei repetitii si
ranking generat `off`, comparatia candidatului cu varianta lexicala nu a aratat
regresii la succes, MRR, recall sau nDCG pentru A3 si A4. A4 a ramas la 33/36
succese, MRR 0,894, recall 0,955 si nDCG 0,809 la rece si la cald. Estimarea
medie de input A4 a crescut de la 424,000 la 455,750; p50 rece a crescut de la
23,584 la 36,584 ms, iar p95 rece de la 50,484 la 61,083 ms. Sunt masuratori
locale separate, nu un benchmark de performanta controlat sau un rezultat de
agent real. Calitatea pe set independent, modul cu indicii dupa aceasta schimbare
si costul complet pe proiecte mai mari raman de verificat.

Protocolul ambelor rulari este
`870bd554c17fc50b5d6ddd60b541b58e10039dca179f84cecff12b6db4fcd18a`.
Rularea lexicala locala este `target/evaluation/context-aware-natural-20261220-140135`
(JSONL SHA-256 `49b7f028456bae09047094bf0908f58b74cb78750fe7a85502591f4198d1bcba`,
binar `cf81fcb2df4bd03e854cba348626d0f5cb0f13e114b98192f1ab5db495e9dfd5`).
Candidatul este `target/evaluation/context-aware-natural-ranked-20261220-140712`
(JSONL SHA-256 `399913ff1474b44db36a7d3997787f9e7efdba3b1a8313813b8c3277a0269f16`,
binar `6b0346e3b1e307b0d67c310808c9ffdd54ca6c59930e5796eaf73c2b1d1c76bf`).
Directoarele din `target` sunt locale si pot fi curatate; manifestele identifica checkout-uri
cu modificari necomise si nu dovedesc singure sursele binarelor.

## Citiri repetate pentru graful T14

Un experiment local sintetic pe Windows a comparat doua binare pe cate 20 de
cereri alternate, dupa incalzire. Fixture-ul contine opt fisiere JavaScript
care importa un fisier comun de aproximativ 375 kB; toate cele opt muchii au
fost verificate pentru fiecare binar. Indexarea nu intra in timpi. Raspunsurile
complete au fost comparate dupa normalizarea snapshot-ului si a prefixelor
identificatorilor de simbol specifice depozitului; toate cele 40 au coincis.

Mediana a scazut de la 1008,907 la 650,304 ms, iar p95 de la 1042,712 la
691,237 ms. Aceasta masoara un singur scenariu sintetic local si nu stabileste
performanta generala. Optimizarea reutilizeaza digesturile in timpul asamblarii,
dar reciteste fiecare sursa distincta retinuta inainte de livrare; testul unitar
verifica respingerea unei surse modificate dupa citirea initiala.

Scriptul reproductibil este `scripts/evaluation/benchmark_context_cache.py`;
accepta ca argumente binarele initial si nou. Rezultatele si esantioanele sunt
in `target/evaluation/t14-cache-benchmark-final.json`, iar binarul initial local
este `target/evaluation/t14-pre-cache-6b0346.exe`; `target` poate fi curatat.
SHA-256 initial: `6b0346e3b1e307b0d67c310808c9ffdd54ca6c59930e5796eaf73c2b1d1c76bf`.
SHA-256 nou: `280a04126ca918beea16473eb2365ee9c18a338a467d457f5484940207d8b6f7`.
Aceste amprente identifica binarele, fara a demonstra provenienta surselor lor.

## Instructiuni imbricate

Un test MCP pe fixture izolat verifica selectia instructiunilor din radacina si
doi stramosi ai fisierului selectat, excluderea unui subarbore vecin, digestul
si eticheta de continut neprivilegiat. Verifica si lipsa instructiunilor fara
opt-in, respectarea unui buget strict de 1000 de octeti si faptul ca textul
adversarial din fixture nu creeaza fisierul cerut. Cele cinci teste MCP dedicate
`task_context` au trecut local pe Windows. Aceasta proba nu inlocuieste testele
de autorizare pe transporturi sau validarea completa a T15.

Un test MCP suplimentar ruleaza doua servere single-repo izolate, cu aceleasi
cai relative si continut diferit. Fiecare returneaza propriul continut, iar
cererea care indica radacina celuilalt primeste HTTP 404 fara continutul sau.
Toate cele sase teste MCP `task_context` au trecut local pe Windows. Aceasta
nu acopera doi principali pe acelasi daemon multi-repo sau toate transporturile.

Un test ulterior foloseste un singur daemon multi-repo si doua sesiuni MCP,
fiecare legata de alt depozit, cu aceleasi cai relative si continut diferit.
Fiecare sesiune vede doar continutul propriu, iar cererea care indica radacina
celeilalte este respinsa fara divulgarea continutului. Toate cele sapte teste
MCP `task_context` au trecut local pe Windows. Configuratia este necriptata,
fara identitati distincte; nu demonstreaza politica pentru doi principali.

## Rezolvarea dovezilor T14

Un fixture MCP JavaScript cu un import verifica pe o generatie neschimbata ca
fragmentele coincid cu `docdex_open`, simbolurile cu `docdex_symbols`, iar
digesturile capetelor relatiei cu fisierele locale. Muchia este prezenta si in
`docdex_impact_graph`, iar raspunsul declara ca graful static este incomplet.
Cele opt teste MCP `task_context` au trecut pe Windows. Aceasta verifica o
generatie stabila pe un fixture, nu demonstreaza atomicitate la modificari
concurente sau corectitudinea tuturor limbajelor si a tuturor muchiilor.

Un test unitar suplimentar solicita contextul intre doua actualizari ale unei
publicari reale de index. In faza partiala primeste `snapshot_changed`; dupa
publicare primeste noua generatie si continutul actualizat al ambelor fisiere.
Testul a trecut pe Windows. Aceasta intercalare determinista nu acopera toate
modificarile concurente posibile ale sistemului de fisiere.

Un test MCP cu 50 de potriviri verifica semnalarea paginii pline in modurile de
ranking `off` si `on`, lipsa semnalului pentru o singura potrivire si incadrarea
in bugetul strict. In modul `on`, motivele de omisiune returnate de pachet au
fost identice cu cele ale cautarii. Testul a esuat pe binarul anterior si a
trecut pe cel nou; toate cele 10 teste MCP `task_context` au trecut pe Windows.
SHA-256 al binarului local: `b58af99353105edf34048c30aa9a501fb5e28ad1f7885229e7278efae13654cb`.

Un test MCP compara si acoperirea extractorului si diagnosticele din pachet cu
`docdex_impact_graph`, pentru un import JavaScript nerezolvat si un fisier text
fara extractor. Testul a esuat pe binarul anterior, care nu expunea indicatorul,
si a trecut pe cel nou. Cele 12 teste MCP `task_context` au trecut pe Windows;
binarul de dezvoltare folosit are SHA-256
`fc0893b4babb5f94a06dd3667a0b3ff9381216a878ab4ba0598f7877ec1c5e72`.

Verificarea MCP a contorului `dropped` a esuat pe binarul anterior: un fisier
prezent atat in `changed_files`, cat si in rezultatele cautarii era numarat ca
omis. Dupa corectie, cele opt teste MCP au trecut pe binarul local cu SHA-256
`452b571d588aa1aed5b77f891fc86a5a7c13dd116d0b67ba0d72f9a14aa7563b`.
Acesta este un build de dezvoltare, nu o dovada de release sau de provenienta
completa a binarului.

Workflow-ul fork include acum si o rulare `--context-aware` cu o repetitie pe
Linux si Windows; verifica explicit ca A4 este disponibil si a apelat MCP.
Rularea locala Windows a produs 120 de randuri, dintre care 24 A4, toate cu
apel MCP; 22/24 au trecut oracolul simulatorului. Rezultatele sunt in
`target/evaluation/context-aware-ci-20261220/runs.jsonl` (SHA-256
`2626d51cb42d87419e2c990a773bafe56d16532d135fe401a72432aa81373265`).
Verificarea CI este un smoke test si nu impune pragul T16 sau executia unui
agent real; joburile GitHub Actions modificate nu au fost inca rulate.

## Eroarea `job` si rankingul artefactelor

In cazul sintetic `job`, raportul generat `artifacts/report.json` contine acelasi
text ca sursa. Cu rankingul generat `off`, raportul este primul, iar simulatorul
editeaza prima potrivire si esueaza. Cu rankingul `on`, `worker/jobs.py` este
primul si cazul trece in A3 si A4. Un test MCP verifica ordinea pentru cautare
si `task_context` cand acest mod este activ.

Pe cele 12 cazuri, o repetitie, la rece si la cald separat, A3 si A4 au trecut
de la 11/12 la 12/12; singura schimbare de succes a fost `job`. Estimarea medie
de input pe caz a fost 1063,583 -> 1076,667 pentru A3 si 342,833 -> 339,833
pentru A4. Comparatia foloseste acelasi binar si un corpus sintetic mic; nu este
o evaluare cu agent real sau un temei suficient pentru activare implicita.
Rularea `on` este in `target/evaluation/context-aware-ranked-on-20261220`;
SHA-256 pentru `runs.jsonl` este
`1b97d5f4534a7fc25223b7f132eee38a37027b2f6bf92d255c3c1fd96b9bb421`.
Rularea `off` si hash-ul ei sunt consemnate mai sus; directoarele `target` sunt
temporare si pot fi curatate.

## Cautare suplimentara in simulator

Politica simulatorului A4 permite acum o cautare A3 dupa epuizarea dovezilor
fara o potrivire literala si dupa un rezultat gol la o intrebare fara raspuns.
Apelul, raspunsul complet si citirile noi sunt contorizate in acelasi buget si
deadline. Oracolul nu este folosit pentru a decide reluarea dupa o editare
gresita. Protocolul este versionat separat; rapoartele v3 pot fi regenerate,
dar nu sunt comparate automat cu noua politica.

O rulare locala cu o repetitie si ranking `off` a avut 11/12 succese pentru
fiecare dintre A3 si A4, separat la rece si la cald. Estimarea medie de input a
fost 1063,583 pentru A3 si 427,250 pentru A4; cazul fara raspuns a folosit cate
doua apeluri MCP in A4. Nu sunt tokeni facturati sau rezultate ale unui agent
real. Rularea este `target/evaluation/context-fallback-20261220`, cu SHA-256
`926cbb06bcbe4b34306233ae475b10531f1c9eb92166f4de46b298c8c8d14c63`
pentru `runs.jsonl` si protocol
`1209827a30dd06f6b7d4e2707b77bcb080c1027bd7de973f2b75ab7022602517`.

## Disponibilitate model local

La 20 decembrie 2026, un serviciu Ollama temporar pe loopback, cu functiile
cloud si curatarea automata dezactivate, a recunoscut modelul local `qwen3.5:4b`.
O cerere minima fara date de proiect a returnat `OK`: 18 tokeni de intrare,
2 de iesire si 131,6 secunde la prima incarcare. Serviciul a fost oprit dupa
cerere; nu s-a descarcat un model. Aceasta verifica doar disponibilitatea unei
inferente, nu capabilitatea de agent, reproductibilitatea sau pragurile T16.

## Pilot cu agent local

Runnerul experimental `scripts/evaluation/local_agent_pilot.py` a rulat 12
cazuri sintetice, trei repetitii, pentru A3 si A4 cu `qwen3.5:4b`. Sunt prezente
toate cele 72 de rulari: A3 a trecut 34/36, cu doua esecuri `checkout`, iar A4
36/36. Modelul nu a apelat `task_context` in niciuna dintre cele 36 rulari A4;
aceste rezultate nu demonstreaza efectul instrumentului. Repetitiile aceluiasi
caz nu sunt cazuri independente.

Modelul a fost incalzit, testele de regresie nu au fost rulate, iar A0–A2,
ablatiile, cache-ul rece si un corpus independent lipsesc. Bugetul este verificat
dupa fiecare apel de model, iar tokenii din cache sunt necunoscuti. Timpii exclud
incalzirea modelului si pregatirea daemonului. Configuratia dezactiveaza cloud-ul,
dar nu constituie o izolare de retea la nivel de sistem. Aceasta nu este decizia
de lansare T16.

Datele locale sunt in `target/evaluation/agent-pilot-12x3-20261220`; SHA-256 al
`runs.jsonl` este `87c166bf6349da3bd80808da040635b54924bde648b07e3cc4f24fbe3be37785`.
Manifestul identifica binarul, modelul si amprentele checkout-ului si runnerului;
aceste amprente nu dovedesc singure provenienta binarului.

Cu optiunea experimentala `--prefetch-context`, A4 primeste pachetul initial
si apelul este contorizat. Pe o singura repetitie a cazului `rust`, ambele brate
au trecut oracolul; A4 a folosit un apel `task_context`. Providerul a raportat
1454 tokeni de intrare evaluati pentru A4 si 6023 pentru A3; tokenii din cache
raman necunoscuti. Acest exemplu nu stabileste eficienta generala sau pragul
T16. Rularea este in `target/evaluation/agent-prefetch-rust-20261220`.

Extinderea cu context initial la 12 cazuri si trei repetitii a produs toate
cele 72 de rulari: A3 a trecut 36/36, iar A4 33/36. Toate cele trei esecuri A4
au fost in cazul `job`; A4 a apelat `task_context` de 36 de ori. Providerul a
raportat 158581 tokeni de intrare evaluati pentru A3 si 68072 pentru A4; tokenii
din cache raman necunoscuti, deci acestea nu sunt costuri totale comparabile.
Repetitiile aceluiasi caz nu sunt independente. Rularea nu stabileste cauza
esecului si nu satisface singura T16: lipsesc testele de regresie, corpusul
independent, celelalte brate si ablatiile. Datele sunt in
`target/evaluation/agent-prefetch-12x3-20261220`, cu SHA-256 `runs.jsonl`
`e365fc086711f6e84d8d1a7f03208fa88341eec54d9c212853af0682d979479a`.

O investigatie separata a rulat numai `job` de trei ori cu rankingul artefactelor
`on`: A3 si A4 au trecut fiecare 3/3, iar A4 a apelat `task_context` de trei
ori. Cu ranking `off`, A4 esuase 3/3 in pilotul anterior. Fara transcripturi
nu putem demonstra ce dovada a determinat alegerea modelului; aceasta corelatie
nu stabileste sigur cauza si nu garanteaza lipsa regresiilor pe alte cazuri.
Providerul a raportat 2739 tokeni de intrare evaluati A3 si 6761 A4, cu cache
necunoscut. Datele sunt in `target/evaluation/agent-prefetch-job-ranked-20261220`;
SHA-256 `runs.jsonl`: `2a1d2ff33e075190dc7e88353642bbf9b14baa5dabb9dab91ff5c016923e3b6c`.

Extinderea pe toate cele 12 cazuri si trei repetitii, cu ranking `on` si context
initial, a produs toate cele 72 de rulari: A3 a trecut 33/36, iar A4 36/36.
Cele trei esecuri A3 au fost la `checkout` (doua `oracle`, unul `budget`); A4 a
apelat `task_context` de 36 de ori. Providerul a raportat 165641 tokeni de intrare
evaluati pentru A3 si 68133 pentru A4; cache-ul este necunoscut. In rularea
separata cu ranking `off`, A3 trecuse 36/36, iar A4 33/36, cu esecuri la `job`.
Rularile sunt separate, repetitiile aceluiasi caz nu sunt independente si nu
avem transcripturi pentru a stabili cauzalitatea. Nu exista inca dovada pentru
activare implicita sau pentru decizia T16.

Datele locale sunt in `target/evaluation/agent-prefetch-ranked-12x3-20261220`;
SHA-256 `runs.jsonl`: `4d2ab479b1991ce0c5c6c34b700341e18dfe2868a4c8ce9acd2af2429a41008e`.

O rerulare separata a cazului `job`, cu ranking `off` si urmarire redusa a
actiunilor, a trecut in ambele brate. A4 a primit contextul si a editat
`worker/jobs.py`; A3 a folosit cautarea text si a editat acelasi fisier. Aceasta
nu reproduce cele trei esecuri A4 anterioare si arata variatie intre rulari;
nu stabileste motivul esecurilor initiale. Urmarirea nu contine prompturi sau
cod; hash-urile cailor sintetice pot fi corelate cu lista fixture-ului. Datele
sunt in `target/evaluation/agent-job-trace-off-20261220`, cu SHA-256 `runs.jsonl`
`4465898a2f5208646fd7ca603550c48e9426b3c4a3cc3af9d94b2053042e5ef8`.

Trei repetitii suplimentare cu aceeasi politica si urmarire redusa au produs
A3 3/3 si A4 2/3. In esecul A4, agentul a editat `artifacts/report.json`, nu
`worker/jobs.py`; in celelalte doua rulari A4 a editat fisierul sursa. Aceasta
confirma fisierul gresit pentru esecul observat, fara a dezvalui rationamentul
modelului sau a explica retroactiv toate esecurile anterioare. Rularea este
`target/evaluation/agent-job-trace-3x-20261220`, cu SHA-256 `runs.jsonl`
`b7e909d23c15e83be7131183746d4a1b52b5583b11a8c92d28772d31b6faae3e`.

Trei repetitii separate ale cazului `checkout`, cu ranking `on` si urmarire
redusa, au produs A3 2/3 si A4 3/3. In esecul A3 observat, agentul a editat
`tests/cart.test.ts`; in rularile reusite ambele brate au editat
`billing/total.ts`. Nu avem textul editarii sau rationamentul si nu putem
explica retroactiv toate esecurile anterioare. Rularea este
`target/evaluation/agent-checkout-trace-3x-20261220`, cu SHA-256 `runs.jsonl`
`3b1833abdb53890d82dd8a3652cfeec00b2e7b9689497d90597966797e7211db`.

## Rutare dupa locatie · 21 decembrie 2026

Cu `--route-context`, pilotul A4 citeste un fragment scurt pentru o locatie
`fisier:linie` rezolvata si apeleaza `docdex_task_context` in celelalte cazuri.
Rularea pereche cu `qwen3.5:4b` si ranking `on` a folosit aceleasi 12 cazuri
sintetice, cate o data pentru A3 si A4. A4 a facut o citire directa si 11 apeluri
de context initial.

| Masura | A3 | A4 |
|---|---:|---:|
| Tokeni de intrare evaluati | 65.658 | 22.671 |
| Tokeni de iesire | 786 | 585 |
| Primul fisier ales corect | 10/11 | 11/11 |
| Prima editare acopera linia tinta | 10/11 | 11/11 |
| Simbol numit corect la prima editare, cu cale si interval corecte | 8/11 | 11/11 |
| Rezultat corect conform oracolului | 11/12 | 12/12 |

Apelul initial al driverului nu intra in masura alegerilor agentului. Cazul
fara tinta intra doar in rezultatul final. La `gateway`, citirea directa a
folosit 751 tokeni de intrare evaluati, fata de 6.160 in A3. Cache-ul ramane
necunoscut. O singura trecere pe cazuri sintetice, cu hint comun, nu stabileste
efectul general sau decizia T16.

Datele sunt in `target/evaluation/agent-routing-12x1`, cu SHA-256 pentru
`runs.jsonl` `23767c9f21260eee8aa4e1309ed44f8bdc387d1397b1d7edfc58711752d5d13a`.

## Rutare adaptiva pe cod real · 21 decembrie 2026

Pe revizia `7fe1d4a`, am reluat cele sase sarcini de navigare read-only cu
`qwen3.5:4b`, cate o data pe brat, fara hinturi. Ambele brate fac aceeasi
cautare compacta initiala folosind descrierea sarcinii. Bratul adaptiv cere
`task_context` doar daca al doilea fisier distinct are cel putin 85% din scorul
primului. Contextul valid, limitat la 4.000 de octeti UTF-8, inlocuieste lista
de cautare in prompt. Au fost cinci astfel de inlocuiri din sase.

| Masura | Cautare compacta | Rutare adaptiva |
|---|---:|---:|
| Tokeni de intrare evaluati | 22.720 | 26.014 |
| Tokeni de iesire | 321 | 317 |
| Primul fisier ales corect | 4/6 | 4/6 |
| Prima pereche fisier si simbol corecta | 1/6 | 1/6 |
| Erori HTTP sau opriri la buget | 0/6 | 0/6 |

Bratul adaptiv a folosit cu 14,5% mai multi tokeni de intrare fata de controlul
pereche, cu aceleasi alegeri corecte pe fiecare caz. Rularea istorica de
prefetch neconditionat a folosit 45.944 tokeni de intrare in alta configuratie
initiala si cu alt plafon de context. Tokenii din cache raman necunoscuti.

Datele sunt in `target/evaluation/agent-real-no-hint-adaptive-20261221`, cu
SHA-256 pentru `runs.jsonl`
`96eaf18edfddf8c4eb425b6b43e8705bc8bd954462f61c27784cfedf7e794d60`.

## Prag de ambiguitate de 95% · 21 decembrie 2026

Am repetat cele sase cazuri fara hinturi pe aceeasi revizie, cu acelasi model,
runner si buget. In implementarea rutei s-a schimbat doar pragul de la 85%
la 95%. Controlul de cautare compacta a reprodus aceleasi rezultate si aceiasi
tokeni evaluati.

| Masura | Cautare compacta | Prag 85% | Prag 95% |
|---|---:|---:|---:|
| Tokeni de intrare evaluati | 22.720 | 26.014 | 22.178 |
| Tokeni de iesire | 321 | 317 | 320 |
| Primul fisier ales corect | 4/6 | 4/6 | 4/6 |
| Prima pereche fisier si simbol corecta | 1/6 | 1/6 | 1/6 |
| Apeluri `docdex_task_context` | 0 | 5 | 1 |

Pragul de 95% a economisit 3.836 tokeni de intrare fata de 85% (14,75%) cu
aceleasi alegeri corecte pe fiecare caz. Singurul apel de context ramas a
fost la `delegated-replay`. Tokenii din cache raman necunoscuti. Masurarea
acopera navigarea read-only, sase sarcini si o rulare pe caz.

Comparatia este in `target/evaluation/agent-real-no-hint-adaptive95-20261221`,
cu SHA-256 pentru `runs.jsonl`
`9ae85eb2b21b3808d6c93a3aa6bc7a0504e7fb908001eec128ef46f1cb1181a1`.

## Definitii candidate in cautarea compacta · 21 decembrie 2026

Am repetat perechile read-only fara hinturi pe Docdex `7fe1d4a` (sase sarcini)
si Click `fd183b2` (12 sarcini), cu `qwen3.5:4b` si o rulare pe caz in fiecare
brat. Ambele brate folosesc cautare compacta. Bratul nou adauga numele si
linia unei definitii candidate din `docdex_symbols` la un hit de cod verificat.
Ordinea, fragmentele si plafonul de 4.000 de octeti pentru lista de rezultate
sunt comune. `task_context` este dezactivat in ambele brate ale comparatiei.

| Repo | Tokeni de intrare compact / cu definitii | Primul fisier | Prima pereche fisier si simbol |
|---|---:|---:|---:|
| Docdex | 15.871 / 27.797 | 4/6 / 3/6 | 1/6 / 1/6 |
| Click | 83.709 / 50.977 | 9/12 / 9/12 | 3/12 / 8/12 |
| Total | 99.580 / 78.774 | 13/18 / 12/18 | 4/18 / 9/18 |

Bratul nou a facut 104 apeluri `docdex_symbols` si a livrat 131 de adnotari.
Opririle la buget sunt incluse (doua in control si trei in bratul nou). Pe
Docdex, `delegated-replay` castiga simbolul corect, iar cazul LFS il pierde si
atinge bugetul. Pe Click, cinci cazuri castiga simbolul corect. Tokenii din
cache raman necunoscuti. Consumul controlului variaza fata de rularile vechi,
deci diferentele din tabel folosesc perechile din aceeasi rulare.

Raportul este in `target/evaluation/agent-definition-candidates-20261221`.
SHA-256 pentru `runs.jsonl` este
`0265901403f10e69b481b414132e641ba68fd1fa97ed0e789b31b08c72ab46e2` (Docdex) si
`bb01182cb2965e8352a9e2cd4f7923ef2fbeb9b84f81836fc9c666dfb759ef27` (Click).

## Diagnosticul adnotarilor pe Docdex · 21 decembrie 2026

Din cresterea initiala de 11.926 tokeni de intrare pe Docdex, cazul LFS a
adaugat 10.575 (3 → 6 cautari), iar `index-freshness` a adaugat 2.886
(2 → 3 cautari). `execution-activity` a compensat 1.722 prin oprire mai
devreme, fara pereche fisier si simbol corecta.

Am reluat patru cazuri pe `7fe1d4a` cu aceeasi configuratie si trei politici.
Politica selectiva afiseaza definitia numai daca declaratia este vizibila in
fragment sau daca sumarul de simboluri o identifica explicit. Jurnalul
consemneaza numele si liniile candidatilor, alegerile agentului si tokenii pe
apel, fara textul fragmentelor sau al prompturilor.

| Caz | Compact | Adnotat | Numai declaratii confirmate de rezultat |
|---|---:|---:|---:|
| LFS | 5.517, corect | 16.092, buget | 5.517, corect |
| Prospetimea indexului (`index-freshness`) | 5.605, gresit | 5.733, gresit | 2.871, gresit |
| `delegated-replay` | 2.507, gresit | 2.538, corect | 2.437, gresit |
| `execution-activity` | 2.770, gresit | 943, gresit | 2.770, gresit |

La LFS, primul apel a costat 892 tokeni in toate politicile. Adnotarile
ulterioare au afisat 15 candidati fara declaratie vizibila, inclusiv teste si
`maybe_update_symbols`. Fisierul corect a aparut la cautarea a sasea, insa
definitia `is_lfs_pointer` nu a fost afisata drept candidat. La
`index-freshness`, fisierul tinta a lipsit din rezultatele compacte ale
tuturor politicilor, iar diferenta initiala de cost nu s-a reprodus la aceeasi
marime. La `delegated-replay`, fragmentul se afla in corpul definitiei corecte,
`link_delegations`. Numele adaugat a reparat raspunsul in schimbul a 31 de
tokeni de intrare. Cerinta de declaratie vizibila a eliminat acest castig.

Acesta este un diagnostic pe patru cazuri selectate si o rulare pe caz.
Raportul este in `target/evaluation/agent-definition-diagnostics-20261221`.
SHA-256 pentru `runs.jsonl` este
`50455277326db1ffb1bc0c2d627fe4bc8338c72fdcde791147745417f21ff06c`.

## Definitie unica sustinuta de fragment · 21 decembrie 2026

Proiectia compacta ataseaza numele si linia unei definitii cand exact una
acopera liniile din fragment care potrivesc cel putin doi termeni distincti
din cautare. Se accepta un nume normalizat pentru o cautare cu un singur termen
si o semnatura unica intr-un sumar structural. Corpul unei definitii poate
sustine rezultatul chiar daca declaratia este in afara fragmentului.

Am repetat perechile fara hinturi pe Docdex `7fe1d4a` si Click `fd183b2`, cu
`qwen3.5:4b` si o rulare read-only per caz. Ambele brate folosesc cautare
compacta; `task_context` este dezactivat.

| Repo | Tokeni de intrare compact / filtrat | Primul fisier | Prima pereche fisier si simbol |
|---|---:|---:|---:|
| Docdex | 18.734 / 19.020 | 4/6 / 4/6 | 1/6 / 2/6 |
| Click | 71.359 / 56.734 | 8/12 / 9/12 | 4/12 / 8/12 |
| Total | 90.093 / 75.754 | 12/18 / 13/18 | 5/18 / 10/18 |

Bratul nou a facut 94 apeluri `docdex_symbols` si a livrat 81 adnotari.
Ambele brate au doua opriri la buget pe Click si zero pe Docdex. Cazul LFS
a trecut in ambele brate, iar `delegated-replay` si-a pastrat castigul de
simbol. Economia agregata este 14.339 tokeni de intrare (15,92%); pe Docdex
costul a crescut cu 286 tokeni (1,53%). Tokenii din cache sunt necunoscuti,
iar diferentele din tabel sunt fata de controlul pereche al acestei rulari.

Raportul este in `target/evaluation/agent-supported-definitions-20261221`.
SHA-256 pentru `runs.jsonl` este
`c2c725e9981aed9b001aa0b19347e61246cb466e80e4e32ebc81346590646d51` (Docdex) si
`2ad87c00d2132cdc23fa747fc04f19efb4f3caeeed39eaa46351b28d020e2a1d` (Click).

## Validare pe sarcini noi, cu regula inghetata · 21 decembrie 2026

Am inghetat versiunea regulii din comparatia precedenta (SHA-256
`0414c452cdeb53780276ae6e5cbfe6d1c4af4a2305728aa0b6ac6a0f306c7276`).
Setul contine cinci definitii noi din Docdex `7fe1d4a` si cinci din Click
`fd183b2`, alese din schimbari reale, fara hinturi si fara definitii repetate
din setul de reglaj. Cu `qwen3.5:4b` am rulat trei perechi pe caz, cu seedurile
42, 43 si 44. Fiecare brat a rulat primul in 15 dintre cele 30 de perechi.
Latența end-to-end include cautarea, apelurile de simboluri si inferenta;
indexarea si incalzirea modelului sunt in afara masuratorii.

| Masura | Cautare compacta | Cu definitii sustinute |
|---|---:|---:|
| Tokeni de intrare evaluati | 146.932 | 128.692 |
| Tokeni de iesire | 1.512 | 1.338 |
| Latența p50 | 1,67 s | 1,49 s |
| Latența p95 | 6,82 s | 8,09 s |
| Primul fisier corect | 18/30 | 16/30 |
| Prima pereche fisier si simbol corecta | 0/30 | 7/30 |
| Opriri la buget | 3 | 3 |

Bratul adnotat a facut 119 apeluri de simboluri in 2,02 s cumulate. Mediana
diferentelor de latența pe pereche (adnotat minus compact) a fost +76 ms.
Economia agregata de 18.240 tokeni de intrare (12,41%) este sensibila la cazul
CSV: cele trei rulari compacte se opresc la buget, iar cele trei rulari
adnotate aleg fisierul corect, insa simbolul ramane gresit. Excluderea acestui
caz din analiza de sensibilitate duce la +33,42% tokeni cu adnotari. Cele
sapte raspunsuri exacte noi vin din trei sarcini, deci repetarile nu sunt
rezultate independente. Raportul include rezultatele pe repo, toate cazurile,
intervale descriptive prin reesantionarea sarcinilor si analiza cu cate un
caz exclus. Tokenii din cache sunt necunoscuti.

Raportul, regula inghetata si cazurile folosite sunt in
`target/evaluation/agent-definition-holdout-20261221`.

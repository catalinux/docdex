# 03 · Evaluare reproductibila

T01–T03 produc prima baza de comparatie. T16, T34 si T35 decid daca investitia continua. Toate pragurile sunt **propuse**, fara rezultate masurate aici.

## Corpus si oracol

Porneste cu 12 cazuri locale, cate doua pentru localizare simbol, stack trace, bug descris liber, schimbare API, test → cod si reluare dupa editare. Include Vue/SCSS, TypeScript, Rust, Python, Unicode, rename si o intrebare fara raspuns. Compara doar repo-uri autorizate. La scara, tinteste 50–100 taskuri in 8–12 repo-uri. Daca lipsesc, eticheteaza rezultatul pilot si publica distributia efectiva.

Manifest per caz: id anonim, commit parinte, hash al starii dirty initiale, build_id, configuratie, limbaj, clasa, acces la retea, seminte, hardware, timeout, model si client exacte. Eticheteaza manual fisierele si intervalele relevante cu relevanta 0–3. Doua persoane sau doua treceri separate rezolva dezacordurile. Tine patch-ul final, istoricul ulterior si testele ascunse in afara checkout-ului indexabil. Pregateste copie izolata pentru fiecare rulare si curata doar sandbox-ul ei.

## Experiment A · Valoarea contextului

| Brat | Instrumente disponibile |
|---|---|
| A0 | Agent fara Docdex, numai datele initiale si operatiile minime de editare si validare |
| A1 | A0 plus cautare text si citire de fisiere |
| A2 | A1 plus indexarea nativa a clientului, daca poate fi controlata |
| A3 | A1 plus Docdex la baseline fixat |
| A4 | A3 plus task_context, cu aceleasi limite |

Foloseste acelasi model, prompt, revizie, token cap, timp si teste ascunse. Marcheaza un brat necontrolabil drept indisponibil. Contrabalanseaza ordinea, separa cache rece/cald si repeta de cel putin trei ori fiecare pereche fezabila. Controleaza contaminarea memoriei. Nu elimina timeout-urile. A4 versus A3 este comparatia principala.

O rulare reuseste daca trece oracolul si testele de regresie in buget fara ajutor manual. Raporteaza si rezultatul dupa interventii separat. Inregistreaza numarul de apeluri, input, cached input, output, cost net cu retry si validare, timp total, interventii si erori. Nu dubla tokenii cached. Daca pretul lipseste marcheaza cost necunoscut.

Defineste inainte de pilot metricul principal de eficienta, implicit tokeni input totali per caz pereche. Castig relativ = 1 − suma A4 / suma A3, cu numitor pozitiv. Gate v0: cel putin 10% castig fara scadere observata a ratei de succes sau cresterea regresiilor. Pentru v1 cere +5 puncte procentuale succes sau castig de eficienta de cel putin 10% la calitate mentinuta. Daca variatia e prea mare, extinde esantionul inainte de activare implicita. Daca lipseste beneficiul, pastreaza primitivele mai simple.

## Experiment B · Ce ajuta la cautare

Pe acelasi split compara lexical exact/BM25, apoi +simboluri, +graf, +embedding, +reranker si combinatia completa. Elimina cate un strat pe rand. Pastreaza aceleasi limite si separa cautari de cod, documente, teste si mesaje de eroare. Raporteaza Recall@10, MRR, nDCG@10, rata de rezultate generate nedorite, fragmente duplicate, latenta si cost de indexare. Nu calcula recall fara adevar de referinta. Pentru cazurile fara raspuns masoara abstinerea.

Selecteaza nDCG@10 drept criteriu inainte de test. Pentru un model optional cere crestere relativa de minimum 5% pe holdout, fara pierdere pe cai exacte sau depasirea profilului de resurse. Altfel pastreaza varianta lexicala si structurala. Un model nu intra in pachet doar pentru ca ruleaza local.

## Experiment C · Teste afectate

Foloseste 200–500 commituri istorice cu executii complete comparabile daca sunt disponibile. La momentul t foloseste doar graful parinte, diff-ul si date cunoscute anterior. Identifica teste care trec la parinte si esueaza dupa schimbare. Analizeaza flaky separat. Compara ownership de pachet, importuri, apoi date runtime.

Recall = teste relevante esuate selectate / toate testele relevante esuate. Reducere timp = 1 − durata selectata / durata completa pe aceeasi masina. Pentru zero esecuri, recall e nedefinit. Cere cel putin 95% recall in pilot si avantaj fata de ownership la buget de timp comparabil. Publica fiecare fals negativ. Nu autoriza omiterea suitei de CI prin acest prag.

## Artefacte si decizie

Un JSONL pe rulare cu schema versionata, manifest redactat, metrici brute si hash de oracol, apoi raport agregat. Exemplu de forma, fara masuratori:

```json
{"schema":1,"case":"vue-01","arm":"A4","run":1,"manifest":"fixture-01","success":null,"input_tokens":null,"cached_tokens":null,"output_tokens":null,"calls":null,"cost":null,"wall_ms":null,"failure":null}
```

Calculeaza diferente pereche si intervale bootstrap 95% prin reesantionarea repo-urilor si apoi a taskurilor. Repetarile aceluiasi caz nu sunt taskuri independente. Pentru putine proiecte publica si fiecare rezultat separat. In CI ruleaza fixture-uri deterministe fara provider. Comparatiile cu modele necesita configurare explicita. Raportul include decizie continua / restrange / opreste, motiv si commitul reproductibil.

[Master plan](README.md) · [Taskuri](13-implementation-backlog.md)

# Rapports

Un rapport est un fichier qu'un job joint à sa pipeline dans un format que FerrisGit sait lire : des résultats d'analyse, une couverture de code, une liste de dépendances, des résultats de tests. FerrisGit vérifie chaque rapport à son arrivée et le garde avec la pipeline. On les liste et on les télécharge depuis la page de la pipeline, avec `fgit` ou par l'API. Des rapports SARIF de `ferrisgit-scan`, FerrisGit tire aussi les [anomalies](#anomalies) du code. Les versions suivantes se serviront du reste pour afficher la couverture.

Un rapport n'est pas un [artefact](/docs/ci-cd/artefacts) : un artefact garde n'importe quels fichiers dans une archive qui expire, un rapport est un seul fichier d'un format connu, gardé aussi longtemps que la pipeline.

## Formats

| Format | Dans l'adresse | Contenu | Ce que FerrisGit vérifie |
|---|---|---|---|
| SARIF 2.1 | `sarif` | Résultats d'analyse statique ou de sécurité | Un objet JSON avec une `version` et un tableau `runs` |
| LCOV | `lcov` | Couverture de code, ligne par ligne | Un texte UTF-8 avec des lignes `SF:` et des `end_of_record` |
| Cobertura | `cobertura` | Couverture de code | Un XML dont l'élément racine est `<coverage>` |
| CycloneDX | `cyclonedx` | Liste des dépendances (SBOM) | Un JSON avec `"bomFormat": "CycloneDX"`, ou un XML dont la racine est `<bom>` |
| JUnit | `junit` | Résultats de tests | Un XML dont la racine est `<testsuites>` ou `<testsuite>` |

Un rapport XML ne peut pas contenir de `DOCTYPE` : aucune entité n'y est donc jamais résolue, par FerrisGit ou par ce qui le lira plus tard. Les outils courants n'en écrivent pas.

## Joindre un rapport

Le script du job envoie le fichier avec son jeton `CI_JOB_TOKEN`, à l'adresse `$CI_SERVER_URL/api/jobs/$CI_JOB_ID/reports/<format>` :

```yaml
jobs:
  test:
    stage: test
    image: rust:1
    script:
      - cargo install cargo-nextest cargo-llvm-cov
      - cargo llvm-cov nextest --lcov --output-path lcov.info
      - >
        curl --fail-with-body -H "Authorization: Bearer $CI_JOB_TOKEN"
        --data-binary @lcov.info "$CI_SERVER_URL/api/jobs/$CI_JOB_ID/reports/lcov?name=rust"
      - >
        curl --fail-with-body -H "Authorization: Bearer $CI_JOB_TOKEN"
        --data-binary @target/nextest/default/junit.xml "$CI_SERVER_URL/api/jobs/$CI_JOB_ID/reports/junit"
```

Dans une image Alpine, qui n'a pas `curl`, `wget` fait la même chose :

```sh
wget -q -O - --header "Authorization: Bearer $CI_JOB_TOKEN" \
  --post-file results.sarif "$CI_SERVER_URL/api/jobs/$CI_JOB_ID/reports/sarif"
```

- **Nom :** `?name=` distingue deux rapports du même format, comme `unit` et `e2e`. Il fait au plus 100 caractères, lettres, chiffres, `.`, `_` et `-`, et ne commence pas par un point. Sans lui, le rapport porte le nom de son format.
- **Remplacement :** un second envoi du même format et du même nom remplace le premier.
- **Limites :** un rapport fait au plus 50 Mio, et un job joint au plus 50 rapports.
- **Moment :** le job doit être en cours. Un rapport ne peut plus être joint une fois le job terminé, même par une relance : le job relancé est un nouveau job, avec son propre jeton.

Un rapport refusé l'est avec la raison : `this is not a valid JUnit report: its root element is <coverage>, not <testsuites> or <testsuite>`, par exemple. Avec `curl --fail-with-body`, la raison s'affiche dans le journal et le job échoue.

## Anomalies

`ferrisgit-scan`, le moteur d'analyse de FerrisGit, écrit ce qu'il trouve en SARIF et donne à chaque anomalie une empreinte, qui la reconnaît d'un commit à l'autre même quand le reste du fichier change. Quand un job joint ce rapport, FerrisGit enregistre l'analyse avec son commit et suit les anomalies. Les rapports SARIF d'autres outils restent de simples rapports : leurs résultats ne sont pas encore lus.

`ferrisgit-scan` n'est pas encore publié, et les anomalies se lisent pour l'instant [par l'API](/docs/api/ci-cd#anomalies) seulement.

| La pipeline porte sur | Comparée à | Effet |
|---|---|---|
| Une branche | La référence de cette branche, c'est-à-dire les anomalies de sa dernière analyse | La référence avance : une anomalie disparue est fermée, une anomalie qui revient est rouverte |
| Une demande de fusion | La référence de la branche cible, telle qu'elle était au départ de la pipeline | Seules les anomalies que la demande apporte sont listées ; la référence ne change pas |
| Un tag | Rien | Le nombre d'anomalies est gardé, sans plus |

- **Première analyse :** sans référence, rien n'est dit nouveau. Une demande de fusion liste alors tout ce que l'analyse trouve : analysez d'abord la branche cible.
- **Analyse incomplète :** une analyse qui a échoué en route, ou dont des résultats sont illisibles, ajoute des anomalies mais n'en ferme aucune. Elle garde la raison.
- **Ancien commit :** relancer la pipeline d'un ancien commit ne fait pas reculer la référence.
- **Plusieurs parties d'un dépôt :** deux jobs qui analysent deux dossiers donnent chacun un nom à leur rapport, comme `?name=serveur` et `?name=interface`. Sous le même nom, l'un fermerait les anomalies de l'autre.

Ce qui est gardé est borné :

| Donnée | Limite |
|---|---|
| Anomalies lues d'une analyse | 5 000 par analyseur ; au-delà, l'analyse est incomplète |
| Anomalies d'une branche, fermées comprises | 10 000 par analyseur et par nom de rapport |
| Anomalies fermées | 180 jours ; passé ce délai, une anomalie qui revient est nouvelle |
| Anomalies d'une demande de fusion | Celles de sa dernière analyse, jusqu'à 90 jours après sa fusion ou sa fermeture |
| Référence que rien n'analyse plus | 90 jours de retard sur la dernière analyse du dépôt |
| Nombre d'anomalies de chaque analyse | 365 jours |

## Le jeton du job

`CI_JOB_TOKEN` est une [variable prédéfinie](/docs/ci-cd/variables-et-secrets#variables-prédéfinies) que chaque job reçoit, avec les runners Docker comme avec Kubernetes. Il commence par `fgr_`.

- Il ne sert qu'à joindre des rapports, et seulement à son propre job : pas à un autre job de la même pipeline, ni à lire le dépôt ou l'API.
- Il ne vaut plus rien dès que le job se termine.
- Il est masqué dans le journal du job, comme une variable masquée : par le runner Docker ligne par ligne, et par le serveur sur le journal entier avec Kubernetes.

## Lire les rapports

- **Page de la pipeline :** la section **Rapports**, sous le résumé, liste chaque rapport avec son format, son nom, son job, sa taille et sa date, et un bouton pour le télécharger. Elle n'apparaît que si un job a joint un rapport, et se met à jour pendant que la pipeline tourne.
- **`fgit` :** `fgit pipeline reports` liste les rapports de la dernière pipeline, et `fgit pipeline reports --download junit/unit` en télécharge un. Voir [Commandes](/docs/ligne-de-commande/commandes).
- **API :** `GET /api/pipelines/{id}/reports` et `GET /api/pipelines/{id}/reports/{report_id}`. Voir [Pipelines et runners (API)](/docs/api/ci-cd#rapports).

Il faut pouvoir lire la pipeline, donc être au moins Lecteur·rice du dépôt. Un rapport se télécharge toujours comme un fichier, jamais affiché dans le navigateur. Les rapports d'un dépôt sont gardés sous `STORAGE_ROOT/job-reports/<dépôt>/` et supprimés avec lui.

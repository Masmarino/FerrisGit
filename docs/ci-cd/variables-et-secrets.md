# Variables et secrets

Un job reçoit des variables d'environnement de trois sources : celles que vous écrivez dans `.ferrisgit-ci.yml` (clé `variables`), les variables CI du dépôt, saisies dans l'interface et chiffrées, et les variables prédéfinies, qui disent au job sur quoi il tourne. Cette page dit lesquelles arrivent où, dans quel ordre, et ce que le masquage protège vraiment.


## Variables d'un job

Elles se déclarent dans le fichier de pipeline :

```yaml
jobs:
  build:
    stage: build
    image: node:24
    variables:
      NODE_ENV: production
      API_URL: https://api.example.com
    script:
      - echo "Cible = $API_URL"
```

- Les noms et les valeurs sont des chaînes. `PORT: 8080` donne la chaîne `8080`.
- Les valeurs sont transmises telles quelles : FerrisGit ne développe pas `$AUTRE` dans une valeur. Le développement a lieu dans le script, par le shell : `echo "$API_URL"`.
- Avec les runners Docker, chaque variable devient un `-e NOM=valeur` de la commande `docker run`. Avec Kubernetes, elle devient une variable d'environnement du conteneur du job.
- Ces variables sont écrites dans le dépôt, donc lisibles par tous ceux qui lisent le code. N'y mettez pas de secret.

## Variables prédéfinies

FerrisGit donne à chaque job, avec l'un ou l'autre moteur, des variables qui décrivent son commit, sa pipeline et son dépôt. Leurs noms sont ceux de GitLab CI quand elles veulent dire la même chose.

| Variable | Contenu | Présente |
|---|---|---|
| `CI`, `FERRISGIT_CI` | `true` | toujours |
| `CI_COMMIT_SHA` | Le commit sur lequel le job tourne. Pour une demande de fusion, le commit de fusion de la source dans la cible. | toujours |
| `CI_COMMIT_SHORT_SHA` | Ses 8 premiers caractères | toujours |
| `CI_COMMIT_REF_NAME` | La branche ou le tag. Pour une demande de fusion, sa branche source. | sauf pipeline créée avant cette version |
| `CI_COMMIT_BRANCH` | La branche | pipeline de branche |
| `CI_COMMIT_TAG` | Le tag | pipeline de tag |
| `CI_COMMIT_REF_PROTECTED` | `true` si le job reçoit les [variables protégées](#variables-protégées), sinon `false` | toujours |
| `CI_PIPELINE_ID`, `CI_PIPELINE_URL` | L'identifiant de la pipeline et l'adresse de sa page | toujours |
| `CI_PIPELINE_SOURCE` | `merge_request_event` pour une demande de fusion, `web` pour une pipeline lancée à la main, `schedule` pour une pipeline planifiée, sinon `push` | toujours |
| `CI_JOB_ID`, `CI_JOB_URL` | L'identifiant du job et l'adresse de sa page | toujours |
| `CI_JOB_NAME`, `CI_JOB_STAGE`, `CI_JOB_IMAGE` | Son nom, son étape et son image, tels que dans le fichier | toujours, sauf l'image d'un job [sans conteneur](/docs/ci-cd/runners-machine) |
| `CI_JOB_MANUAL` | `true` | [job à lancer à la main](/docs/ci-cd/premiers-pas#jobs-à-lancer-à-la-main) |
| `CI_JOB_TOKEN` | Le jeton du job : il [joint des rapports](/docs/ci-cd/rapports) à ce job, et rien d'autre, jusqu'à la fin du job. Masqué dans le journal. | toujours |
| `CI_PROJECT_ID`, `CI_PROJECT_NAME` | L'identifiant et le nom du dépôt | toujours |
| `CI_PROJECT_NAMESPACE` | Ce qui précède le nom : l'utilisateur·rice, ou le chemin du groupe | toujours |
| `CI_PROJECT_PATH`, `CI_PROJECT_URL` | Le chemin complet, et l'adresse du dépôt | toujours |
| `CI_SERVER_URL` | L'adresse du serveur (`PUBLIC_URL`) | toujours |
| `CI_MERGE_REQUEST_ID`, `CI_MERGE_REQUEST_TITLE` | L'identifiant et le titre de la demande | demande de fusion |
| `CI_MERGE_REQUEST_SOURCE_BRANCH_NAME`, `CI_MERGE_REQUEST_TARGET_BRANCH_NAME` | Ses deux branches | demande de fusion |
| `CI_MERGE_REQUEST_SOURCE_BRANCH_SHA` | Le commit de la branche source | demande de fusion |

Une variable qui ne s'applique pas est absente, pas vide. Une variable prédéfinie l'emporte toujours sur une variable du même nom, qu'elle vienne du fichier ou du dépôt.

```yaml
jobs:
  image:
    stage: build
    image: docker:29-cli
    script:
      - docker build -t "registry.example.com/$CI_PROJECT_PATH:$CI_COMMIT_SHORT_SHA" .
```

> **Attention** : un nom de branche ou de tag et le titre d'une demande de fusion sont choisis par ceux qui les créent. Écrivez toujours `"$CI_MERGE_REQUEST_TITLE"` entre guillemets doubles, et ne les passez jamais à `eval` ni à `sh -c`.

Le dossier `.git` est supprimé du dépôt cloné avant le lancement du job : `git rev-parse HEAD` ou `git describe` n'y fonctionnent pas. Utilisez `CI_COMMIT_SHA` et `CI_COMMIT_TAG`.

Quand un·e administrateur·rice a activé Docker dans les jobs, le conteneur reçoit aussi `DOCKER_HOST` et `DOCKER_CONFIG`.

## Variables CI du dépôt

Ce sont les secrets : jetons d'API, mots de passe de registre, URL privées. Hors de l'interface, [`fgit secret`](/docs/ligne-de-commande/commandes) et les [routes `ci-secrets`](/docs/api/ci-cd) les gèrent par leur nom. Une variable masquée et un secret sont la même chose.

### Les créer

1. Ouvrez le dépôt, puis **Réglages**, puis la section **Variables CI/CD**. Il faut le rôle Mainteneur·euse sur le dépôt.
2. Dans la carte **Ajouter une variable**, saisissez le **Nom** (par exemple `API_KEY`) et la **Valeur**.
3. Laissez **Protéger** activé, sauf si des jobs de n'importe quelle branche en ont besoin : voir [Variables protégées](#variables-protégées).
4. Cliquez sur **Ajouter la variable**. Le toast « Variable ajoutée. » confirme.

La liste **Variables** affiche chaque variable avec un badge **Masquée**. Sa valeur n'est plus jamais réaffichée, ni par l'interface ni par l'API : pour la changer, ajoutez une variable du même nom, qui remplace l'ancienne. Pour la retirer, cliquez sur l'icône de corbeille puis confirmez **Supprimer** ; les prochains jobs ne la recevront plus.

Le nom doit être celui d'une variable d'environnement : des lettres, des chiffres et `_`, sans commencer par un chiffre. FerrisGit refuse les autres. Une valeur fait au plus 64 Kio, et un dépôt a au plus 200 variables.

### Variables protégées

Chaque branche poussée exécute son propre fichier de pipeline. Sans limite, quiconque peut pousser une branche peut donc y écrire un script qui lit toutes les variables du dépôt. Une variable **protégée** n'est donnée qu'aux jobs dont le commit n'a pas pu être choisi ainsi :

| La pipeline tourne pour | Variables protégées |
|---|---|
| une branche qui correspond à une règle de **branche protégée** | oui |
| une autre branche | non |
| un tag créé par un·e Mainteneur·euse ou un Propriétaire, y compris par une release | oui |
| un tag créé par un·e Contributeur·rice | non |
| une demande de fusion, même vers une branche protégée | non : personne n'a encore relu ce qu'elle exécute |

- Une nouvelle variable est protégée par défaut. Dans la liste, un badge dit **Branches protégées** ou **Toutes les branches**, et le bouton à côté passe de l'un à l'autre sans ressaisir la valeur.
- Remplacer la valeur d'une variable par l'API ou `fgit` garde sa protection, sauf si vous en demandez une autre.
- Une pipeline [relancée](/docs/ci-cd/premiers-pas#annuler-relancer) ou [lancée à la main](/docs/ci-cd/premiers-pas#lancer-une-pipeline-à-la-main) suit les mêmes règles. Pour un tag, c'est la personne qui relance ou qui lance qui compte : un·e Contributeur·rice ne reçoit pas les variables protégées.
- Une pipeline [planifiée](/docs/ci-cd/premiers-pas#planifier-une-pipeline) tourne sur une branche : elle reçoit les variables protégées si cette branche est protégée. Seul·e un·e Mainteneur·euse peut programmer une branche protégée, et la planification cesse de tourner si son propriétaire perd ce rôle.
- Pour un [job à lancer à la main](/docs/ci-cd/premiers-pas#jobs-à-lancer-à-la-main) d'une pipeline de tag, la personne qui lance le job compte aussi, de même que celles qui ont lancé les jobs manuels dont il dépend : toutes doivent être Mainteneur·euses.
- La règle doit être remplie quand la pipeline est créée, et l'être encore quand le job démarre. Après avoir protégé une branche, lancez donc une nouvelle pipeline : celles d'avant ne reçoivent pas les variables protégées.
- Un job qui ne reçoit pas une variable la voit absente, donc vide dans un script. `CI_COMMIT_REF_PROTECTED` dit au job dans quel cas il est.
- Si le dépôt ne protège aucune branche, aucun job de branche ne reçoit les variables protégées, et l'interface l'indique.

Pour des tests qui ont besoin d'une variable sur toutes les branches, créez-en une non protégée, avec une valeur sans pouvoir : un compte de test, pas celui de production.

### Variables saisies au lancement

Une pipeline [lancée à la main](/docs/ci-cd/premiers-pas#lancer-une-pipeline-à-la-main) ou [planifiée](/docs/ci-cd/premiers-pas#planifier-une-pipeline) peut recevoir des variables, par exemple `DEPLOY_ENV=staging`. Ses jobs les reçoivent après les variables du fichier et celles du dépôt, qu'elles remplacent ; les [variables prédéfinies](#variables-prédéfinies) passent toujours en dernier.

- Elles s'affichent sur la page de la pipeline, pour quiconque peut la lire, et ne sont pas masquées dans les journaux : ce ne sont pas des secrets.
- Leur nom suit les mêmes règles que celui d'une variable du dépôt. Il ne peut pas être celui d'une variable protégée ou masquée du dépôt, ni commencer par `CI_` ou `FERRISGIT_`.
- 50 variables au plus, de 10 000 octets chacune au plus.
- Une pipeline relancée reprend les variables de celle qu'elle relance.
- Celles d'une planification sont vérifiées à son enregistrement puis à chaque exécution : une variable du dépôt créée depuis sous le même nom, protégée ou masquée, l'empêche de tourner jusqu'à ce qu'on la corrige.

### Chiffrement

Les valeurs sont chiffrées en base (AES-GCM) avec la clé `SETTINGS_ENCRYPTION_KEY` du serveur. Elles ne sont déchiffrées qu'au moment de confier un job à un runner ou de créer son Pod.

> **Attention** : si vous changez `SETTINGS_ENCRYPTION_KEY` sans donner l'ancienne clé au serveur, les variables déjà enregistrées deviennent illisibles et doivent être ressaisies. Voir [Changer la clé](/docs/administration/configuration#changer-la-clé).

### Précédence

L'environnement du job part des `variables` du job, puis reçoit les variables CI du dépôt, puis les variables prédéfinies. À nom égal, **la variable CI du dépôt l'emporte** sur celle du fichier de pipeline, et **la variable prédéfinie l'emporte** sur les deux, avec l'un ou l'autre moteur. Avec Kubernetes, les variables CI passent par un Secret créé pour le job et supprimé avec son Pod : elles n'apparaissent pas dans la description du Pod. Seules celles dont le nom est un nom de variable d'environnement valide sont transmises (lettres, chiffres et `_`, sans chiffre au début), ce que le serveur exige de toute nouvelle variable.

## Masquage dans les journaux

Avec les runners Docker, le runner remplace par `***` toute occurrence, dans une ligne de sortie du job, de la valeur d'une variable **masquée**, avant d'envoyer la ligne au serveur. Il fait la même chose pour son propre jeton. Les variables créées dans l'interface sont toujours masquées. (Par l'API, `POST /api/repositories/{id}/ci-variables` accepte `"masked": false` ; la liste affiche alors le badge **Visible dans les journaux**. Voir [Pipelines et runners (API)](/docs/api/ci-cd).)

Ce masquage est un garde-fou contre les fuites accidentelles, pas une protection :

- une valeur sur plusieurs lignes (une clé privée, par exemple) est masquée ligne par ligne, sauf ses lignes de moins de 8 caractères ;
- il ne reconnaît que la valeur exacte. Une version encodée (base64, URL), découpée ou transformée apparaît en clair ;
- une valeur vide n'est pas masquée ;
- l'ancienne valeur d'une variable remplacée ou supprimée reste masquée 7 jours sur Kubernetes, pour les jobs qui l'avaient reçue. Un runner ne masque que les valeurs données à son job.

> **Attention** : quiconque peut modifier le fichier de pipeline qui s'exécute peut écrire un script qui affiche ou envoie ailleurs les variables que son job reçoit. Gardez [protégés](#variables-protégées) les secrets de déploiement, protégez la branche qui déploie, et exigez une approbation avant d'y fusionner. Les runners reçoivent en clair les variables du dépôt dont ils exécutent un job : voir [Runners Docker](/docs/ci-cd/runners-docker#sécurité).

Avec Kubernetes, le serveur fait le même remplacement sur le journal du Pod, avant de l'enregistrer.

Le `CI_JOB_TOKEN` du job est masqué de la même façon, avec l'un ou l'autre moteur.

## Utiliser un secret dans un job

```yaml
jobs:
  publish:
    stage: deploy
    image: alpine:3.24
    script:
      - apk add --no-cache curl
      - 'curl -fsS -H "Authorization: Bearer $DEPLOY_TOKEN" https://deploy.example.com/hook'
```

Ici `DEPLOY_TOKEN` est une variable CI du dépôt, protégée : limitez le job aux branches protégées avec [`rules`](/docs/ci-cd/reference-yaml#rules), sinon il échouera sur les autres. Le fichier complet figure dans [Exemples de pipelines](/docs/ci-cd/exemples#déploiement-par-appel-http).

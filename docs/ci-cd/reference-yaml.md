# Référence de .ferrisgit-ci.yml

Cette page décrit tout ce que FerrisGit accepte dans un fichier de pipeline : les clés, leurs types, leurs valeurs par défaut, les erreurs de validation et la façon dont les jobs sont ordonnancés. Pour une prise en main, commencez par [Premiers pas](/docs/ci-cd/premiers-pas).

## Structure du fichier

Le fichier est un document YAML (un seul document). Il a deux clés de premier niveau obligatoires, `stages` et `jobs`, et trois facultatives, `name`, `on` et `inputs`, qui servent surtout aux [workflows](/docs/ci-cd/workflows).

```yaml ferrisgit-ci
stages: [build, test]

jobs:
  compile:
    stage: build
    image: rust:1
    script:
      - cargo build --release

  unit-tests:
    stage: test
    image: rust:1
    needs: [compile]
    variables:
      RUST_LOG: debug
    tags: [docker]
    cache: [cargo-target]
    script:
      - cargo test
```

> **Attention** : FerrisGit ignore sans message toute clé qu'il ne connaît pas, au premier niveau comme dans un job. Une faute de frappe (`scripts:`, `need:`) n'est pas signalée : la clé obligatoire manquante déclenche une erreur, mais une clé facultative mal orthographiée est simplement sans effet. Seule la table [`rules`](#rules) est stricte : une clé inconnue y est une erreur, car une condition mal orthographiée ferait tourner le job partout.

## Clés de premier niveau

| Clé | Type | Obligatoire | Description |
|---|---|---|---|
| `stages` | liste de chaînes | oui | Les étapes de la pipeline, dans l'ordre. |
| `jobs` | table `nom du job` vers définition | oui | Les jobs. Le nom du job est la clé de la table. |
| `name` | chaîne | non | Le nom affiché pour les pipelines de ce fichier. Voir [Workflows](/docs/ci-cd/workflows#où-les-mettre). |
| `on` | liste | non | Ce qui lance ce fichier : `push`, `tag`, `merge_request`, `schedule`, `manual`. Sans `on`, tout le lance. Voir [Ce qui lance un fichier](/docs/ci-cd/workflows#ce-qui-lance-un-fichier). |
| `inputs` | table | non | Ce qu'il faut remplir pour le lancer à la main. Voir [Entrées](/docs/ci-cd/workflows#entrées). |

`stages` peut être vide et `jobs` peut être vide. Sans aucun job à lancer, voir [Quand aucun job ne reste](#quand-aucun-job-ne-reste).

## Clés d'un job

| Clé | Type | Obligatoire | Valeur par défaut | Description |
|---|---|---|---|---|
| `stage` | chaîne | oui | aucune | Étape du job. Doit figurer dans `stages`. |
| `image` | chaîne | oui, sauf avec `tags` | aucune | Image de conteneur dans laquelle le script s'exécute. Sans elle, le job tourne [directement sur la machine d'un runner](/docs/ci-cd/runners-machine). |
| `script` | liste de chaînes | oui | aucune | Commandes à exécuter. |
| `variables` | table chaîne vers chaîne | non | table vide | Variables d'environnement du job. |
| `needs` | liste de noms de jobs | non | liste vide | Jobs qui doivent réussir avant celui-ci. |
| `tags` | liste de chaînes | non | liste vide | Étiquettes qu'un runner doit porter pour prendre le job. Ignoré si l'instance n'utilise que Kubernetes. |
| `cache` | liste de clés de cache | non | liste vide | Volumes de cache à monter (Kubernetes seulement). |
| `artifacts` | table | non | aucune | Les fichiers que le job garde une fois terminé : voir [artifacts](#artifacts). |
| `rules` | table de conditions | non | aucune | Les pipelines où le job existe : voir [rules](#rules). Sans `rules`, il est de toutes. |
| `workflow` | chaîne | non | aucune | Le workflow que ce job appelle : ses jobs prennent la place de celui-ci, qui n'a alors ni `image` ni `script`. Voir [Appeler un workflow](/docs/ci-cd/workflows#appeler-un-workflow-depuis-un-autre). |
| `with` | table chaîne vers chaîne | non | table vide | Les entrées du workflow appelé. Seulement avec `workflow`. |
| `secrets` | liste de noms de variables | non | liste vide | Les seules variables du dépôt que reçoivent les jobs du workflow appelé. Seulement avec `workflow`. |

Il n'y a pas d'autre clé de job. En particulier, FerrisGit n'a ni `before_script`, `after_script`, `services`, `only`, `except`, `when`, `allow_failure`, `retry`, `timeout`, `extends`, `include`, ni valeurs globales par défaut : ces clés, si vous les écrivez, sont ignorées.

### stages

Liste ordonnée des noms d'étapes. L'ordre sert à trois choses : afficher les étapes dans l'interface, valider les dépendances `needs` (une dépendance ne peut pas appartenir à une étape située après celle du job), et ordonnancer les jobs : une étape est une barrière. Les jobs d'une étape ne démarrent que lorsque **tous** les jobs de **toutes** les étapes précédentes ont réussi, sauf ceux qui déclarent `needs` (voir [Ordre de lancement](#ordre-de-lancement)). Une étape sans job est acceptée et n'a aucun effet.

### stage

Nom de l'étape du job. Si le nom n'est pas dans `stages`, le fichier est refusé (voir [Erreurs de validation](#erreurs-de-validation)).

### image

Nom de l'image de conteneur, par exemple `rust:1` ou `alpine:3.24`. FerrisGit ne vérifie pas son contenu : une image introuvable fait échouer le job au moment de son exécution.

- Runners Docker : le job est lancé par `docker run` ; le runner doit pouvoir télécharger l'image. Le point d'entrée (`ENTRYPOINT`) de l'image est conservé : le script est passé en arguments sous la forme `sh -c <script>`. Une image dont le point d'entrée n'est pas un shell ou un lanceur transparent ne conviendra pas.
- Kubernetes : la commande du conteneur est remplacée par `/bin/sh -c <script>`. L'image doit donc contenir `/bin/sh`.
- Sans `image`, un job qui déclare des `tags` tourne sans conteneur, sur la machine d'un [runner prévu pour](/docs/ci-cd/runners-machine) qui porte ces étiquettes. Une `image` écrite vide n'est pas la même chose : c'est une erreur, signalée comme telle.

### script

Liste de commandes. Chaque élément est une chaîne ; FerrisGit les joint avec ` && ` en une seule commande, exécutée par `sh -c`. Conséquences :

- la première commande qui échoue arrête le script et fait échouer le job ;
- aucune commande n'est exécutée après un échec ;
- un élément ne doit pas se terminer par `&` ou `;` (`cmd & && suite` est une erreur de syntaxe du shell) ;
- un élément peut contenir plusieurs lignes (bloc YAML `|`) ; il compte pour une seule commande dans l'enchaînement.

Le script s'exécute avec le shell `sh` de l'image : pas de `bash` garanti. Une liste vide (`script: []`) est acceptée et réussit immédiatement.

### variables

Table de variables d'environnement propres au job. Les noms et les valeurs sont des chaînes ; une valeur YAML écrite sans guillemets comme `8080`, `true` ou `1.0` est lue comme la chaîne `"8080"`, `"true"` ou `"1.0"`. FerrisGit ne fait aucune substitution dans les valeurs : `B: "$A-suite"` donne à `B` la valeur littérale `$A-suite`.

Les variables CI du dépôt et les [variables prédéfinies](/docs/ci-cd/variables-et-secrets#variables-prédéfinies) (`CI_COMMIT_SHA`, `CI_COMMIT_BRANCH`…) viennent s'ajouter. Voir [Variables et secrets](/docs/ci-cd/variables-et-secrets) pour la précédence.

### needs

Liste de noms de jobs de la même pipeline. Un job n'est lancé que lorsque tous les jobs de sa liste sont **Réussis**. Quand `needs` est présent, il remplace la barrière d'étape pour ce job : il n'attend que les jobs listés, pas toute l'étape précédente. Si l'un d'eux échoue ou est annulé, le job est **Ignoré** sans être exécuté, ainsi que tous les jobs qui en dépendent à leur tour.

### tags

Liste d'étiquettes. Avec les runners Docker, un job n'est donné qu'à un runner qui porte **toutes** ses étiquettes (comparaison exacte, sensible à la casse). Un job sans étiquette peut être pris par n'importe quel runner qui sert son dépôt ; un runner sans étiquette ne prend que des jobs sans étiquette. Quand l'instance n'utilise que Kubernetes, `tags` est ignoré ; quand elle utilise [Kubernetes et des runners](/docs/ci-cd/kubernetes#kubernetes-et-runners-à-la-fois), un job avec `tags` va sur un runner, et un job sans `tags` dans le cluster. Voir [Runners Docker](/docs/ci-cd/runners-docker#étiquettes).

### cache

Liste de clés de cache. Chaque clé doit être non vide et ne contenir que des lettres minuscules ASCII, des chiffres et des tirets (`^[a-z0-9-]+$`). Seul le moteur Kubernetes monte des caches ; avec les runners Docker, les clés sont validées puis ignorées. Voir [Caches](/docs/ci-cd/caches).

### artifacts

Les fichiers que le job garde une fois terminé, dans une archive téléchargeable depuis la page de la pipeline :

| Clé | Obligatoire | Valeur par défaut | Effet |
|---|---|---|---|
| `paths` | oui | aucune | Chemins relatifs au dossier du dépôt, 50 au plus. `*` et `?` s'y lisent comme dans le shell ; un dossier garde tout son contenu. |
| `expire_in` | non | `30 days` | Durée de conservation, d'une minute à 365 jours : `45 minutes`, `12h`, `30 days`, `1w`. |
| `when` | non | `on_success` | `on_success`, `on_failure` ou `always` : selon le résultat du job, il garde ou non ses fichiers. |

Un job qui [appelle un workflow](/docs/ci-cd/workflows#appeler-un-workflow-depuis-un-autre) n'a pas d'`artifacts`. Une clé inconnue dans `artifacts` fait refuser le fichier (`invalid YAML`). Voir [Artefacts](/docs/ci-cd/artefacts).

### rules

Décide dans quelles pipelines le job existe. Un job que ses règles écartent n'est pas créé : il n'apparaît pas dans la pipeline et n'a aucun statut, ce qui n'est pas la même chose qu'un job **Ignoré**.

| Clé | Type | Effet |
|---|---|---|
| `branches` | liste de motifs | Le job tourne dans les pipelines d'une branche dont le nom correspond. |
| `tags` | liste de motifs | Le job tourne dans les pipelines d'un tag dont le nom correspond. Il s'agit de tags Git, à ne pas confondre avec la clé [`tags`](#tags) du job, qui désigne des runners. |
| `merge_requests` | `true` | Le job tourne dans les pipelines de demande de fusion. |
| `schedules` | `true` | Le job tourne dans les [pipelines planifiées](/docs/ci-cd/premiers-pas#planifier-une-pipeline), quelle que soit leur branche. |
| `changes` | liste de motifs de chemins | Le job ne tourne que si l'un des fichiers modifiés correspond. |
| `manual` | `true` | Dans les pipelines où il existe, le job attend qu'on le lance : voir [Jobs à lancer à la main](#jobs-à-lancer-à-la-main). |

`branches`, `tags`, `merge_requests` et `schedules` nomment les pipelines du job et s'additionnent : il suffit d'une correspondance. Sans aucune de ces quatre clés, le job appartient à toutes les pipelines. Une pipeline planifiée est aussi une pipeline de sa branche : `branches: [main]` y retient le job quand la planification tourne sur `main`. `changes` s'ajoute à ces conditions : le job doit appartenir à la pipeline **et** un fichier modifié doit correspondre. Dans une pipeline [lancée à la main](/docs/ci-cd/premiers-pas#lancer-une-pipeline-à-la-main) ou [planifiée](/docs/ci-cd/premiers-pas#planifier-une-pipeline), rien n'a été poussé : `changes` est toujours rempli.

```yaml ferrisgit-ci
stages: [check, test, deploy]

jobs:
  lint:
    stage: check
    image: rust:1
    script:
      - cargo clippy

  site:
    stage: check
    image: node:24
    rules:
      changes: ["site/**", "*.md"]
    script:
      - npm --prefix site run build

  unit-tests:
    stage: test
    image: rust:1
    rules:
      branches: [main, "release/*"]
      merge_requests: true
    script:
      - cargo test

  publish:
    stage: deploy
    image: alpine:3.24
    rules:
      tags: ["v*"]
    script:
      - echo "publication"
```

Dans cet exemple, `lint` tourne partout. `site` tourne dans toute pipeline qui modifie le site ou un fichier Markdown à la racine. `unit-tests` tourne sur `main`, sur les branches `release/…` et dans les demandes de fusion. `publish` ne tourne que pour un tag `v…`.

Une pipeline de demande de fusion n'est pas une pipeline de branche : `branches: [main]` ne retient pas le job dans une demande de fusion qui vise `main`. La pipeline qui suit la fusion, elle, est une pipeline de la branche cible.

#### Motifs

Dans `branches` et `tags`, un motif est un nom, où `*` remplace n'importe quelle suite de caractères, `/` compris : `main`, `release/*`, `v*`, `*`. C'est la même syntaxe que les [branches protégées](/docs/utilisation/cloner-et-pousser#branches-protégées). Écrivez le nom court, sans `refs/heads/` ni `refs/tags/`.

Dans `changes`, un motif est un chemin depuis la racine du dépôt, comparé dossier par dossier en respectant la casse :

| Motif | Correspond à | Ne correspond pas à |
|---|---|---|
| `Cargo.lock` | `Cargo.lock` | `crates/api/Cargo.lock` |
| `*.md` | `README.md` | `docs/guide.md` |
| `src/*` | `src/main.rs` | `src/a/b.rs` |
| `src/**` | `src/main.rs`, `src/a/b.rs` | `srcs/a.rs` |
| `**/*.rs` | `main.rs`, `a/b/main.rs` | `a/b/main.ts` |

`*` reste à l'intérieur d'un nom ; `**`, seul entre deux barres obliques, remplace un nombre quelconque de dossiers, aucun compris. Il n'y a ni exclusion (`!`), ni `?`, ni `[…]` : ces caractères, sauf `!` en tête qui est refusé, se comparent tels quels.

#### Ce que `changes` compare

| Pipeline | Fichiers modifiés |
|---|---|
| Push sur une branche existante | Ce qui diffère entre l'ancienne et la nouvelle pointe de la branche, tous les commits du push compris. |
| Demande de fusion | Ce qui diffère entre la pointe de la branche cible et le commit de fusion : ce que la fusion apporterait, pas ce que la cible a fait de son côté. |
| Après la fusion d'une demande | Ce qui diffère entre la branche cible avant et après la fusion. |
| Nouvelle branche, ou tag | Rien à comparer : `changes` est considéré comme satisfait, et le job tourne. |

Un fichier supprimé compte comme modifié ; un fichier renommé compte sous son ancien et son nouveau nom. Un push qui ne change aucun fichier (`git commit --allow-empty`) ne satisfait aucun `changes`. Si la comparaison est impossible, par exemple parce que l'ancien commit n'existe plus, ou si plus de 10 000 fichiers ont changé, `changes` est considéré comme satisfait : mieux vaut lancer un job pour rien que d'en sauter un qui comptait.

#### Quand un job écarté est attendu par un autre

Un job qui déclare `needs` n'est lancé que lorsque tous les jobs de sa liste ont réussi. Si l'un d'eux est écarté par ses règles, cette promesse ne peut pas être tenue : **le job qui l'attend est écarté à son tour**, de proche en proche, même si ses propres règles le retiennent.

```yaml ferrisgit-ci
stages: [test, deploy]

jobs:
  unit-tests:
    stage: test
    image: rust:1
    rules:
      changes: ["src/**"]
    script:
      - cargo test

  deploy:
    stage: deploy
    image: alpine:3.24
    needs: [unit-tests]
    rules:
      branches: [main]
    script:
      - echo "déploiement"
```

Ici, un push sur `main` qui ne touche pas `src/` ne déploie rien : `unit-tests` est écarté, donc `deploy` aussi. Un déploiement ne part jamais sans les tests qu'il réclame. Pour qu'il parte quand même, retirez `needs` : `deploy` attend alors la barrière de son étape, qui ne porte que sur les jobs présents dans la pipeline, et démarre après ceux qui ont tourné, ou aussitôt s'il n'y en a aucun.

#### Quand aucun job ne reste

Les règles peuvent ne laisser aucun job :

- pour un **push** ou une **fusion**, aucune pipeline n'est créée, comme quand le fichier de pipeline est absent ;
- pour une **planification**, aucune pipeline n'est créée, et la planification affiche pourquoi dans les réglages ;
- pour une **demande de fusion**, FerrisGit enregistre une pipeline **Réussie** dès sa création, sans job. Elle apparaît dans la demande et dans sa chronologie, et satisfait la vérification `pipeline` : une demande qui ne touche que la documentation n'attend pas indéfiniment une pipeline exigée.

Une vérification requise qui nomme un job, comme `pipeline/unit-tests`, reste bloquante quand ce job a été écarté : elle exige que ce job ait tourné et réussi. Voir [Demandes de fusion](/docs/utilisation/merge-requests).

#### Règles refusées

Le fichier est refusé si `rules` contient une clé inconnue, n'est pas une table, ou est vide (`rules: {}`) ; si une liste est vide (`branches: []` ne pourrait jamais correspondre) ; si `merge_requests`, `schedules` ou `manual` vaut `false` (pour écarter les demandes de fusion ou les pipelines planifiées, listez `branches` ou `tags` ; un job tourne seul sans `manual`) ; si un motif de `branches` ou de `tags` ne peut pas être un nom (`refs/heads/main`, espaces…) ; ou si un motif de `changes` commence par `/`, `./` ou `!`, ou se termine par `/`. `rules: ~` revient à ne pas écrire `rules`.

## Erreurs de validation

FerrisGit valide le fichier au moment de créer la pipeline. Les contrôles s'arrêtent à la première erreur. La taille du fichier et le nombre de jobs viennent en premier. Les clés `name`, `on` et `inputs` viennent d'abord, puis les jobs, dans l'ordre alphabétique de leur nom ; pour chaque job, dans l'ordre : son appel à un workflow, son étape, puis chaque entrée de `needs`, puis chaque clé de `cache`, puis `artifacts`, puis `rules`.

| Cause | Message |
|---|---|
| Fichier non encodé en UTF-8 | `pipeline file is not valid UTF-8: <détail>` |
| Fichier de plus de 1 Mio | `the file is larger than 1 MiB` |
| YAML mal formé, clé obligatoire absente, mauvais type | `invalid YAML: <détail>` |
| Ancres YAML qui, une fois remplacées, donnent un fichier trop grand | `invalid YAML: <détail>`, par exemple `the file holds too much, its aliases included` |
| Trop de jobs, d'étapes ou de motifs `changes` (voir [Limites](#limites)) | `the pipeline has <n> jobs, and 500 is the most it can have` |
| Appel à un [workflow](/docs/ci-cd/workflows#appeler-un-workflow-depuis-un-autre) mal écrit | `job '<job>' can't call its workflow: <raison>` |
| Étape d'un job absente de `stages` | `job '<job>' references stage '<étape>' which is not declared in `stages`` |
| Entrée de `needs` qui n'est pas un job | `job '<job>' has a `needs` entry '<dépendance>' which is not a declared job` |
| Dépendance située dans une étape ultérieure | `job '<job>' needs '<dépendance>', but that job's stage does not come before '<job>''s own stage` |
| Clé de cache invalide | `job '<job>' declares cache key '<clé>', which is not valid: cache keys must be lowercase alphanumeric characters and hyphens only (matching `^[a-z0-9-]+$`)` |
| Image qui commence par `-`, que Docker lirait comme une option | `job '<job>' has an image that starts with `-`: Docker would read '<image>' as an option` |
| `artifacts` invalide : chemin hors du dossier du job, durée illisible ou liste vide | `job '<job>' has invalid `artifacts`: <raison>` |
| Règles qui ne peuvent rien vouloir dire (voir [Règles refusées](#règles-refusées)) | `job '<job>' has invalid `rules`: <raison>` |
| Cycle dans les `needs` | ``needs` form a cycle: <job> -> <job> -> <job>` |

Pour un cycle, le message cite les jobs du cycle dans l'ordre des dépendances, en reprenant le premier à la fin : `` `needs` form a cycle: a -> b -> a ``. Un job qui se déclare lui-même donne `` `needs` form a cycle: a -> a ``. La détection vient en dernier : elle n'a lieu que si l'étape, les `needs`, les clés de cache, les `artifacts` et les `rules` de tous les jobs sont valides.

Le `<détail>` de `invalid YAML` vient de l'analyseur YAML. Il indique le chemin de la clé fautive et, en général, la ligne et la colonne. Quelques exemples de forme :

- une clé obligatoire manque : `invalid YAML: jobs.compile: missing field `image`: only a job with `tags` can do without…`, ou `missing field `jobs`` quand c'est la racine ;
- un `script` donné comme une simple chaîne au lieu d'une liste : `invalid type: string "…", expected a sequence` ;
- une table à la place d'une chaîne, ou une liste à la place d'une table ;
- une clé inconnue dans `rules` : `invalid YAML: jobs.compile.rules: unknown field `branch`, expected one of `branches`, `tags`, `merge_requests`, `schedules`, `changes`, `manual``.

Si un job dépend d'un job dont l'étape n'est pas déclarée, l'erreur « references stage » est attribuée au job dépendance, pas au job qui l'exige.

Le push réussit toujours. Si le fichier est présent mais invalide, FerrisGit crée quand même une pipeline, **Échouée** dès sa création, sans aucun job, qui porte le message d'erreur : l'interface l'affiche dans l'encadré « Fichier de pipeline invalide » (liste et détail de la pipeline), et l'API le renvoie dans le champ `error`. La personne qui a poussé est notifiée comme pour toute pipeline échouée. Un fichier **absent** ne crée aucune pipeline. Voir [Dépannage](/docs/ci-cd/depannage#le-fichier-est-invalide).

## Règles sur le graphe de dépendances

- Une dépendance doit être dans la même étape que le job ou dans une étape antérieure de `stages`. Une dépendance dans la même étape est acceptée.
- Les cycles sont refusés à la validation : deux jobs de la même étape qui se déclarent mutuellement dans `needs`, un cycle plus long, ou un job qui se déclare lui-même (voir [Erreurs de validation](#erreurs-de-validation)).
- Les entrées dupliquées dans `needs` sont sans conséquence.
- Un job ne peut dépendre que de jobs de la même pipeline, désignés par leur nom exact.

#### Jobs à lancer à la main

Avec `manual: true`, le job est créé **À lancer** et ne démarre que quand quelqu'un le lance, depuis la page de la pipeline, l'[API](/docs/api/ci-cd) ou [`fgit pipeline play`](/docs/ligne-de-commande/commandes#pipeline). Il ne retient que les jobs qui le citent dans `needs`, directement ou par d'autres jobs : la barrière d'étape ne l'attend pas, ni eux.

```yaml ferrisgit-ci
stages: [build, deploy, report]

jobs:
  compile:
    stage: build
    image: rust:1
    script:
      - cargo build --release

  release:
    stage: deploy
    image: alpine:3.24
    script:
      - ./deploy.sh
    rules:
      tags: ["v*"]
      manual: true

  announce:
    stage: deploy
    image: alpine:3.24
    needs: [release]
    script:
      - ./announce.sh

  summary:
    stage: report
    image: alpine:3.24
    script:
      - echo "fini"
```

Sur un tag `v1.2.0`, `compile` puis `summary` tournent ; `release` attend, et `announce` avec lui. La pipeline est alors **Réussie**. Quand un·e Mainteneur·euse lance `release`, elle repasse **En cours** jusqu'à la fin de `release` et d'`announce`, puis prend leur résultat en compte. Sur une branche, `release` n'existe pas, et `announce`, qui en a besoin, non plus.

## Ordre de lancement

1. À la création de la pipeline, FerrisGit crée les jobs que leurs [`rules`](#rules) retiennent à l'état **En attente** (**À lancer** pour un [job à lancer à la main](#jobs-à-lancer-à-la-main)), dans l'ordre des étapes puis, dans une étape, dans l'ordre alphabétique des noms.
2. Un job devient disponible selon la première de ces règles qui s'applique à lui :
   - il déclare `needs` : dès que tous les jobs listés sont **Réussis** ;
   - sinon, il n'est pas dans la première étape : dès que **tous les jobs de toutes les étapes précédentes** présents dans la pipeline sont **Réussis** (une étape est une barrière), sauf les jobs à lancer à la main et ceux qui en ont besoin ;
   - sinon (première étape, sans `needs`) : immédiatement.
3. Les jobs d'une même étape qui n'ont pas de dépendance entre eux sont parallèles : ils sont disponibles en même temps.
4. Avec les runners Docker, chaque runner prend, à chaque interrogation, le plus ancien job disponible des dépôts qu'il sert dont les étiquettes conviennent, sauf s'il doit le laisser à [un runner plus proche](/docs/ci-cd/runners-docker#quel-runner-prend-un-job) (ordre de création : donc d'abord les pipelines les plus anciennes, puis l'ordre des étapes, puis l'ordre alphabétique). Un runner exécute un seul job à la fois ; le parallélisme est donné par le nombre de runners.
5. Avec Kubernetes, tous les jobs disponibles sont lancés ensemble, chacun dans son Pod, dès qu'ils le deviennent.

Les deux moteurs appliquent exactement la même règle, y compris quand une pipeline utilise les deux : c'est le serveur qui décide quels jobs sont disponibles.

```yaml ferrisgit-ci
stages: [build, test, deploy]

jobs:
  compile:
    stage: build
    image: rust:1
    script:
      - cargo build --release

  lint:
    stage: build
    image: rust:1
    script:
      - cargo clippy

  unit-tests:
    stage: test
    image: rust:1
    script:
      - cargo test

  smoke:
    stage: test
    image: rust:1
    needs: [compile]
    script:
      - ./target/release/app --check

  publish:
    stage: deploy
    image: alpine:3.24
    script:
      - echo "publication"
```

Dans cet exemple, `compile` et `lint` démarrent ensemble. `smoke` n'attend que `compile` ; `unit-tests`, qui n'a pas de `needs`, attend la fin de `compile` **et** de `lint`. `publish` attend la fin de tous les jobs de `build` et de `test`.

Les jobs d'une même pipeline ne partagent rien : chacun repart d'un dépôt fraîchement cloné. Les [artefacts](/docs/ci-cd/artefacts) d'un job se téléchargent, mais ne sont pas donnés aux jobs suivants.

## Statuts

Un job a l'un de ces statuts : **À lancer**, **En attente**, **En cours**, **Réussi**, **Échoué**, **Annulé**, **Ignoré**. Un job est **À lancer** tant que personne n'a lancé ce [job à lancer à la main](#jobs-à-lancer-à-la-main). Un job est **Ignoré** quand il ne peut plus jamais démarrer parce qu'un job dont il dépend (par `needs`, ou par la barrière d'étape) a échoué, a été annulé ou a lui-même été ignoré. Il ne s'exécute pas, n'a ni heure de début ni journal.

Une pipeline a l'un de ces statuts : **En attente**, **En cours**, **Réussie**, **Échouée**, **Annulée**.

- Il est **En attente** de sa création jusqu'à ce qu'un premier job démarre.
- Il passe à **En cours** dès qu'un de ses jobs démarre.
- Il se termine quand tous ses jobs sont terminés (réussi, échoué, annulé ou ignoré), comme décrit dans la section suivante. Un job à lancer à la main, et ceux qui en ont besoin, ne le retiennent pas tant que personne ne l'a lancé. Le lancer fait repasser la pipeline **En cours**.

## Comportement à l'échec

- Un job échoue quand son script retourne un code non nul, quand l'image ne peut pas être lancée, ou quand le clonage du dépôt échoue.
- Les jobs qui dépendent d'un job échoué ou annulé, par `needs` ou par la barrière d'étape, directement ou non, sont **Ignorés** : ils ne démarrent jamais. La pipeline ne reste donc pas en attente.
- Les jobs qui ne dépendent pas du job échoué continuent jusqu'au bout : ceux de la même étape, et ceux qui déclarent des `needs` satisfaits.
- Quand tous les jobs sont terminés, jobs à lancer à la main mis à part, la pipeline est **Échouée** si l'un d'eux a échoué, sinon **Annulée** si l'un d'eux a été annulé, sinon **Échouée** si l'un d'eux a été ignoré, sinon **Réussie**. À l'échec, la personne qui a déclenché la pipeline est notifiée.
- Il n'y a pas de nouvelle tentative automatique ni de délai maximal : voir [Limites](#limites).

## Limites

- Un job s'arrête et échoue après 6 heures, ou le délai réglé par l'administrateur·rice du [runner](/docs/ci-cd/runners-docker#configurer-et-lancer) ou du [serveur](/docs/administration/configuration#tableau-des-variables).
- Une pipeline a au plus 500 jobs, ceux des [workflows qu'elle appelle](/docs/ci-cd/workflows#appeler-un-workflow-depuis-un-autre) compris, 100 étapes, 1 000 motifs `changes` et 20 clés de cache différentes en tout. Le nom d'un job ou d'une étape a 100 caractères au plus.
- Une pipeline appelle au plus 20 workflows différents. Ses scripts, variables et `needs`, ceux des workflows appelés compris, prennent au plus 8 Mio.
- Un dépôt a au plus 500 pipelines en attente ou en cours. Au-delà, un push crée une pipeline **Échouée** qui le dit, et un lancement à la main ou une planification est refusé.
- Un fichier qui utilise des ancres YAML (`&nom`, `*nom`) est mesuré une fois celles-ci remplacées par ce qu'elles désignent : au plus 100 000 valeurs et 4 Mio de texte.
- Le journal d'un job s'arrête à 4 Mio, et une ligne à 256 Kio avec un runner. Une mention le signale ; le job, lui, continue.
- Un même push ne lance de pipelines que pour 20 branches et tags, et 20 demandes de fusion : ceux au-delà, dans l'ordre où le push les envoie, n'en reçoivent pas.
- Un job en attente d'un runner (étiquettes qu'aucun runner ne porte, aucun runner en ligne) reste en attente sans limite de temps.
- Le nombre de jobs simultanés des runners Docker peut être plafonné, pour les runners de l'instance, par un·e administrateur·rice (réglage **Jobs simultanés** dans **Administration > Réglages > Exécution**). Il ne s'applique pas au moteur Kubernetes.
- La taille d'un push est limitée par le réglage de l'instance (voir [Réglages de l'instance](/docs/administration/reglages)), pas par le fichier de pipeline.

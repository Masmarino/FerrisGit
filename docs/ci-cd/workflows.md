# Workflows

Un dépôt peut avoir plusieurs fichiers de pipeline : le fichier principal, `.ferrisgit-ci.yml`, et des **workflows** dans le dossier `.ferrisgit/workflows/`. Chacun a son nom, dit ce qui le lance, et donne sa propre pipeline. Un workflow lancé à la main peut demander des **entrées** ; un workflow peut aussi en appeler un autre comme une étape de sa pipeline, par exemple les tests avant une release.

Le fichier principal continue de fonctionner comme avant : sans les clés de cette page, rien ne change.

## Où les mettre

Chaque fichier `.ferrisgit/workflows/<clé>.yml` (ou `.yaml`) est un workflow. Sa **clé** est le nom du fichier sans l'extension : `release.yml` a la clé `release`. Une clé est faite de lettres minuscules, de chiffres, de `-` et de `_`, commence par une lettre ou un chiffre et fait 64 caractères au plus. Les fichiers dont le nom ne convient pas, et ceux qui ne finissent ni par `.yml` ni par `.yaml`, sont ignorés. Un dépôt lit au plus 20 workflows ; les sous-dossiers ne comptent pas.

Un workflow s'écrit comme le [fichier principal](/docs/ci-cd/reference-yaml), avec trois clés de premier niveau en plus, que le fichier principal accepte aussi :

| Clé | Type | Description |
|---|---|---|
| `name` | texte | Le nom affiché dans la liste des pipelines et dans la fenêtre de lancement. 100 caractères au plus. Sans `name`, c'est la clé qui s'affiche. |
| `on` | liste | Ce qui lance le fichier : `push`, `tag`, `merge_request`, `schedule`, `manual`. Sans `on`, tout le lance, comme le fichier principal jusqu'ici. |
| `inputs` | table | Ce qu'il faut remplir pour le lancer à la main. Voir [Entrées](#entrées). |

## Ce qui lance un fichier

| Valeur de `on` | Lance une pipeline… |
|---|---|
| `push` | à chaque push d'une branche, et après la fusion d'une demande. |
| `tag` | à chaque push d'un tag, et au tag d'une release. |
| `merge_request` | pour chaque nouveau commit d'une demande de fusion ouverte. |
| `schedule` | quand une [planification](/docs/ci-cd/premiers-pas#planifier-une-pipeline) le choisit. |
| `manual` | quand quelqu'un le lance à la main, depuis l'interface, l'API ou `fgit`. |

Un même push lance une pipeline par fichier dont `on` le liste. Dans chacune, les [`rules`](/docs/ci-cd/reference-yaml#rules) des jobs s'appliquent comme d'habitude.

## Entrées

Un workflow que l'on lance à la main peut déclarer ses entrées :

```yaml
name: Release
on: [manual]
inputs:
  version:
    description: La version à publier
    required: true
  dry_run:
    type: boolean
    default: true
  channel:
    type: choice
    options: [stable, beta]
    default: stable
stages: [build, publish]
jobs:
  build:
    stage: build
    image: alpine
    script: ["./release.sh build $version"]
  publish:
    stage: publish
    image: alpine
    script: ['[ "$dry_run" = true ] || ./release.sh publish $version $channel']
```

| Clé d'une entrée | Description |
|---|---|
| `type` | `string` (par défaut), `boolean` ou `choice`. |
| `description` | Ce que l'interface affiche sous le champ. |
| `required` | Il faut la remplir pour lancer. Une entrée obligatoire n'a pas de `default`. |
| `default` | La valeur quand on ne la donne pas : `true` ou `false` pour un booléen, l'une des `options` pour un choix. |
| `options` | Les valeurs d'un `choice`, et lui seul. |

Le nom d'une entrée suit la règle des [variables](/docs/ci-cd/variables-et-secrets) : lettres, chiffres et `_`, sans commencer par un chiffre, ni par `CI_` ou `FERRISGIT_`. Au plus 20 entrées par fichier.

Les jobs reçoivent chaque entrée comme une variable du même nom, toujours en texte : un booléen vaut `true` ou `false`. Comme les [variables saisies au lancement](/docs/ci-cd/variables-et-secrets#variables-saisies-au-lancement), elles s'affichent sur la page de la pipeline : n'y mettez pas de secret.

Un fichier qui déclare des entrées n'accepte qu'elles : un nom inconnu est refusé, une entrée obligatoire absente aussi, et une valeur doit convenir à son type. Un fichier sans `inputs` accepte toujours des variables libres. Lancé par autre chose qu'une personne (un push, une planification sans valeur), un workflow reçoit les valeurs par défaut de ses entrées ; celles qui n'en ont pas sont absentes.

## Lancer un workflow à la main

Dans la liste des pipelines, **Lancer une pipeline** propose, pour la branche ou le tag choisi, le fichier principal et les workflows dont `on` liste `manual`. Choisissez-en un, puis remplissez ses entrées. Il faut être Contributeur·rice, et Mainteneur·euse sur une branche protégée, comme pour une [pipeline lancée à la main](/docs/ci-cd/premiers-pas#lancer-une-pipeline-à-la-main).

Avec `fgit` :

```bash
fgit workflow list
fgit pipeline run release --ref main -f version=1.4.0 -f dry_run=false
```

Par l'API : [`POST /api/repositories/{id}/pipelines`](/docs/api/ci-cd#post-apirepositoriesrepository_idpipelines) avec `workflow`.

Une [planification](/docs/ci-cd/premiers-pas#planifier-une-pipeline) peut aussi lancer un workflow dont `on` liste `schedule`. Ses variables tiennent alors lieu d'entrées.

## Appeler un workflow depuis un autre

Un job qui a la clé `workflow` n'exécute rien lui-même : les jobs du workflow qu'il nomme prennent sa place dans la pipeline. C'est ainsi qu'une release lance d'abord les tests, et s'arrête avant de construire s'ils échouent :

```yaml
# .ferrisgit/workflows/release.yml
name: Release
on: [manual]
inputs:
  version: { required: true }
stages: [test, build, publish]
jobs:
  tests:
    stage: test
    workflow: tests
    with:
      SUITE: full
    secrets: [REGISTRY_TOKEN]
  build:
    stage: build
    image: rust:1
    script: ["cargo build --release"]
  publish:
    stage: publish
    image: alpine
    script: ["./publish.sh $version"]
```

| Clé du job qui appelle | Description |
|---|---|
| `workflow` | La clé du workflow appelé. Ce job n'a ni `image` ni `script`, ni `variables`, `tags` ou `cache`. |
| `with` | Les entrées du workflow appelé, vérifiées comme au lancement à la main. Ses valeurs par défaut s'appliquent. |
| `secrets` | Les seules [variables du dépôt](/docs/ci-cd/variables-et-secrets) que ses jobs reçoivent. Sans `secrets`, ils n'en reçoivent aucune. |
| `stage`, `needs`, `rules` | Comme pour un autre job : ils placent l'appel dans la pipeline. |

Dans la pipeline, les jobs appelés s'appellent `<job qui appelle>/<job>` : ici `tests/unit` et `tests/lint`. Ils gardent entre eux l'ordre de leurs étapes et leurs `needs`, se placent à l'étape de l'appel, et ceux qui attendaient l'appel attendent tous ses jobs. Leurs `rules` s'appliquent avec ce qui a lancé la pipeline ; le `on` du workflow appelé, lui, ne compte pas. Un appel qui ne garde aucun job est retiré, avec ce qui l'attendait.

Ce que reçoivent les jobs appelés :

- leurs propres `variables` et les valeurs de `with` ;
- les variables du dépôt nommées dans `secrets`, et seulement elles ; une variable [protégée](/docs/ci-cd/variables-et-secrets#variables-protégées) n'y est que si la pipeline y a droit ;
- les variables prédéfinies, comme tout job.

Ils ne reçoivent ni les entrées ni les variables de la pipeline qui les appelle. Toutes les valeurs masquées du dépôt restent masquées dans leurs journaux.

Un workflow appelé ne peut pas en appeler un autre : il n'y a qu'un niveau. Un fichier qui appelle un workflow n'a pas de `/` dans les noms de ses jobs.

## Quand un fichier est invalide

Un workflow invalide donne, comme le fichier principal, une pipeline en échec et sans job qui dit pourquoi, à chaque événement qui l'aurait lancé. Comme on ne peut pas lire son `on`, cela arrive pour tous. Un appel vers un workflow absent, invalide, ou qui en appelle lui-même un autre fait de même : `job 'tests' can't call its workflow: …`.

## Demandes de fusion

Chaque fichier dont `on` liste `merge_request` donne sa pipeline pour chaque commit de la demande. La vérification `pipeline` tient compte de toutes : elle réussit quand toutes réussissent, et prend sinon le pire de leurs états. Les jobs du fichier principal restent `pipeline/<job>` ; un workflow ajoute `workflow/<clé>` pour sa pipeline et `workflow/<clé>/<job>` pour ses jobs. Voir [Conditions de fusion](/docs/utilisation/merge-requests).

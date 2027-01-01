# Pipelines et runners

Cette page décrit les routes des pipelines et de leurs jobs, des variables CI d'un dépôt, des runners (côté administration) et l'API que `ferrisgit-runner` appelle sur le serveur. Pour la configuration d'une pipeline, voir [Référence de .ferrisgit-ci.yml](/docs/ci-cd/reference-yaml). Pour installer un runner, voir [Runners Docker](/docs/ci-cd/runners-docker).

Les routes de pipeline, de variables et d'administration demandent un JWT (voir [Authentification](/docs/api/authentification)). Un rôle insuffisant sur un dépôt répond 404 ; 403 est réservé aux pipelines d'une branche protégée, que seul·e un·e Mainteneur·euse peut lancer. Les routes `/api/runner/jobs/*` s'authentifient avec un jeton de runner (voir plus bas), et `POST /api/jobs/{job_id}/reports/{format}` avec le `CI_JOB_TOKEN` du job.

Une pipeline démarre quand un `git push` réussit, après la fusion d'une demande de fusion, quand une release crée son tag, et à la main avec `POST /api/repositories/{repository_id}/pipelines`.

## Pipelines et jobs

Les statuts d'une pipeline sont `pending`, `running`, `success`, `failed` et `canceled`. Ceux d'un job sont les mêmes, plus `skipped` : un job qui n'a jamais démarré parce qu'un job dont il dépend (par `needs` ou par une étape précédente) a échoué ou a été annulé ; et `manual` : un [job à lancer à la main](/docs/ci-cd/reference-yaml#jobs-à-lancer-à-la-main) que personne n'a encore lancé. Une pipeline se termine sans attendre ses jobs `manual`, ni ceux qui en ont besoin. Une pipeline est `pending` jusqu'à ce que son premier job démarre, puis `running` jusqu'à ce que tous ses jobs soient terminés. La pipeline d'une demande de fusion dont les [`rules`](/docs/ci-cd/reference-yaml#rules) ne laissent aucun job est `success` dès sa création, avec une liste de jobs vide.

### `GET /api/repositories/{repository_id}/pipelines`

Liste les pipelines du dépôt, de la plus récente à la plus ancienne. Rôle minimal : Lecteur·rice.

Réponse 200 :

```json
[
  {
    "id": "8f1a…",
    "commitSha": "9fceb02d…",
    "branch": "main",
    "tag": null,
    "status": "success",
    "createdAt": "2026-03-01T10:00:00Z",
    "finishedAt": "2026-03-01T10:03:12Z",
    "triggeredBy": { "id": "0b6c…", "username": "alice" },
    "commitMessage": "Corrige le menu",
    "error": null,
    "mergeRequestId": null,
    "sourceSha": null,
    "rerunOf": null,
    "source": "push",
    "schedule": null,
    "workflow": null
  }
]
```

`branch` ou `tag` nomme ce qui a été poussé. Les deux valent `null` pour une pipeline de demande de fusion, et pour une pipeline créée avant que FerrisGit ne l'enregistre.

`mergeRequestId` et `sourceSha` ne sont renseignés que pour une [pipeline de demande de fusion](/docs/ci-cd/premiers-pas#pipelines-des-demandes-de-fusion) : `commitSha` est alors le commit de fusion de la branche source dans la branche cible, et `sourceSha` le commit de la branche source dont il est issu.

`rerunOf` est l'identifiant de la pipeline que celle-ci relance, sinon `null`.

`source` dit d'où vient la pipeline : `push` (un push, une fusion, le tag d'une release), `merge_request_event` (une demande de fusion), `web` (lancée à la main) ou `schedule` (une [planification](#planifications)). C'est la valeur de `CI_PIPELINE_SOURCE` pour ses jobs ; une pipeline relancée garde celle de l'originale.

`schedule` vaut `{ "id", "description" }` pour une pipeline lancée par une planification, tant que celle-ci existe ; sinon `null`.

`workflow` vaut `{ "key", "name" }` pour la pipeline d'un [workflow](/docs/ci-cd/workflows), `name` étant `null` si son fichier n'en donne pas ; `null` pour le fichier principal.

`finishedAt` est `null` tant que la pipeline n'est pas terminée. `triggeredBy` est `null` si le compte a été supprimé. `commitMessage` n'est résolu que pour les 50 pipelines les plus récentes ; pour les autres, il vaut `null`.

`error` vaut `null` pour une pipeline normale. Quand le fichier de pipeline d'un push était présent mais invalide, FerrisGit crée tout de même une pipeline : `status` vaut `failed`, `finishedAt` est renseigné, elle n'a aucun job, et `error` contient le message de l'analyseur, par exemple :

```json
{
  "id": "c07d…",
  "commitSha": "41b8e3a0…",
  "status": "failed",
  "createdAt": "2026-03-01T11:00:00Z",
  "finishedAt": "2026-03-01T11:00:00Z",
  "triggeredBy": { "id": "0b6c…", "username": "alice" },
  "commitMessage": "Ajoute une étape",
  "error": "`needs` form a cycle: a -> b -> a"
}
```

Les messages possibles sont ceux de [Erreurs de validation](/docs/ci-cd/reference-yaml#erreurs-de-validation). Un fichier absent ne crée aucune pipeline.

### `GET /api/pipelines/{id}`

Renvoie une pipeline avec ses jobs et leurs journaux. Rôle minimal : Lecteur·rice sur le dépôt de la pipeline.

Réponse 200 : les mêmes champs que dans la liste (`commitMessage` est résolu tant que le commit existe, `error` est renseigné pour un fichier de pipeline invalide), plus `variables`, les variables saisies au lancement (`{}` s'il n'y en a pas), et un tableau `jobs` (vide pour un fichier de pipeline invalide) :

```json
{
  "id": "8f1a…",
  "commitSha": "9fceb02d…",
  "status": "running",
  "createdAt": "2026-03-01T10:00:00Z",
  "finishedAt": null,
  "triggeredBy": { "id": "0b6c…", "username": "alice" },
  "commitMessage": "Corrige le menu",
  "error": null,
  "variables": {},
  "jobs": [
    {
      "id": "a1b2…",
      "stage": "build",
      "name": "compile",
      "status": "success",
      "needs": [],
      "tags": ["docker"],
      "image": "rust:1",
      "logs": "Compiling…\n",
      "createdAt": "2026-03-01T10:00:00Z",
      "startedAt": "2026-03-01T10:00:05Z",
      "finishedAt": "2026-03-01T10:02:00Z",
      "manual": false,
      "startedBy": null,
      "artifactPaths": ["target/release/app"],
      "artifacts": {
        "sizeBytes": 4718592,
        "createdAt": "2026-03-01T10:02:00Z",
        "expiresAt": "2026-03-31T10:02:00Z"
      },
      "noMatchingRunner": false
    }
  ]
}
```

Les journaux de chaque job sont dans le champ `logs`, en un seul texte. Quand ceux d'une pipeline dépassent 32 Mio ensemble, les plus longs n'ont que leur fin, et leur première ligne le dit. Il n'y a pas de route séparée pour les journaux : relisez la pipeline pour suivre un job en cours. Quand la rétention des journaux de l'instance (`logRetentionDays`, voir [API d'administration](/docs/api/administration)) a effacé le journal d'un job terminé, `logs` est vide et `logsPurgedAt` donne la date de l'effacement ; il vaut `null` tant que le journal est intact. `needs` liste les jobs dont celui-ci dépend, `tags` les étiquettes de runner exigées. `image` vaut `null` pour un job qui tourne [sur la machine d'un runner](/docs/ci-cd/runners-machine). `manual` vaut `true` pour un job déclaré `rules: { manual: true }`, même après son lancement ; `startedBy` est la personne qui l'a lancé, `null` pour un job qui démarre seul, ou si le compte a été supprimé. `artifactPaths` reprend les `paths` des [artefacts](/docs/ci-cd/artefacts) du job (vide sans `artifacts`) ; `artifacts` décrit l'archive qu'il a gardée, `null` s'il n'en a pas ou qu'elle a expiré. `noMatchingRunner` vaut `true` pour un job `pending` qui attend un runner alors qu'aucun runner enregistré ne sert le dépôt avec toutes ses étiquettes, ou qu'aucun de ceux-là n'exécute ses jobs où il faut (dans un conteneur avec `image`, sur la machine sans). Erreur : 404 `pipeline`.

### `POST /api/repositories/{repository_id}/pipelines`

Lance une pipeline à la main, sur la dernière version d'une branche ou sur un tag, du fichier principal ou d'un [workflow](/docs/ci-cd/workflows). Rôle minimal : Contributeur·rice, ou Mainteneur·euse sur une branche protégée.

```json
{ "branch": "main", "variables": { "DEPLOY_ENV": "staging" } }
```

```json
{ "ref": "main", "workflow": "release", "variables": { "version": "1.4.0" } }
```

Donnez soit `branch`, soit `tag`, soit `ref`, qui est une branche, ou un tag si aucune branche ne porte ce nom. `workflow` est la clé du workflow à lancer ; sans lui, c'est le fichier principal. Le fichier doit lister `manual` dans son `on`. S'il déclare des [entrées](/docs/ci-cd/workflows#entrées), `variables` les donne ; sinon ce sont des variables libres. `variables` est facultatif : au plus 50 variables, de 10 000 octets chacune au plus. Elles sont visibles par quiconque lit la pipeline ; voir [Variables saisies au lancement](/docs/ci-cd/variables-et-secrets#variables-saisies-au-lancement).

Réponse 201 : la nouvelle pipeline, avec les champs de la liste et `source` à `web`.

Erreurs :

- 400 `give one of a branch, a tag or a ref to run the pipeline on` ;
- 400 `workflow '…' can't be started this way: its `on` doesn't list manual` ;
- 400 sur une entrée : `input '…' is required`, `'…' is not an input of this workflow, which takes …`, `input '…' is true or false, not '…'`, `input '…' is one of …, not '…'` ;
- 400 `CI is turned off for this repository`, 400 `there is no pipeline file '…' in this commit`, 400 `the pipeline file has no job for this branch or tag` ;
- 400 sur une variable : `a pipeline can be started with at most 50 variables`, `'…': a variable name is letters, digits and _, not starting with a digit`, `'…': names starting with CI_ or FERRISGIT_ are set by FerrisGit`, `'…' is a protected or masked variable of the repository and can't be set when starting a pipeline`, `'…': a value is at most 10000 bytes` ;
- 403 `branch '…' is protected: only a Maintainer can start its pipelines` ;
- 404 `repository`, 404 `branch '…'`, 404 `tag '…'`, 404 `branch or tag '…'`, 404 `workflow '…'`.

Un fichier de pipeline invalide ne renvoie pas d'erreur : la pipeline est créée `failed`, avec `error`, comme pour un push.

### `GET /api/repositories/{repository_id}/workflows`

Les fichiers de pipeline d'une branche ou d'un tag : le fichier principal, puis les [workflows](/docs/ci-cd/workflows) par clé. Rôle minimal : Lecteur·rice. Le paramètre `ref` nomme la branche, ou le tag si aucune branche ne porte ce nom ; sans lui, c'est la branche par défaut.

Réponse 200 :

```json
{
  "ref": "main",
  "workflows": [
    { "key": null, "path": ".ferrisgit-ci.yml", "name": null, "on": ["push", "tag", "merge_request", "schedule", "manual"], "inputs": {}, "error": null },
    {
      "key": "release",
      "path": ".ferrisgit/workflows/release.yml",
      "name": "Release",
      "on": ["manual"],
      "inputs": {
        "version": { "type": "string", "description": "La version à publier", "required": true, "default": null, "options": [] },
        "channel": { "type": "choice", "description": null, "required": false, "default": "stable", "options": ["stable", "beta"] }
      },
      "error": null
    }
  ]
}
```

`default` est toujours du texte, comme les jobs le reçoivent. Un fichier invalide a `error`, le message de l'analyseur, avec `on` et `inputs` vides.

Erreurs : 404 `repository`, 404 `branch or tag '…'`, 404 `default branch`.

### `POST /api/pipelines/{id}/jobs/{job_id}/play`

Lance un job `manual`. La pipeline repasse `running` si elle était terminée, et ses jobs qui attendaient celui-ci partent après lui. Rôle minimal : Contributeur·rice, ou Mainteneur·euse sur une branche protégée.

Réponse 200 : le job, avec les champs de `jobs` ci-dessus ; `status` vaut `pending`, `startedBy` est la personne qui l'a lancé et `logs` est vide.

Erreurs : 400 `only a manual job can be started by hand`, 403 `branch '…' is protected: only a Maintainer can start its jobs`, 404 `pipeline`, 404 `job`, 409 `the job isn't waiting to be started` (déjà lancé, ou pipeline annulée).

### `GET /api/pipelines/{id}/jobs/{job_id}/artifacts`

Télécharge l'archive `.tar.gz` des artefacts d'un job, jusqu'à son expiration. Rôle minimal : Lecteur·rice.

Réponse 200, `Content-Type: application/gzip`, avec `Content-Disposition: attachment; filename="<dépôt>-<job>-<8 premiers caractères de la pipeline>-artifacts.tar.gz"`.

Erreurs : 404 `pipeline`, 404 `job`, 404 `artifacts` (le job n'en a pas gardé, ou ils ont expiré).

### `POST /api/pipelines/{id}/cancel`

Annule une pipeline en cours : les jobs `pending`, `running` et `manual` passent à `canceled`. Rôle minimal : Contributeur·rice.

Réponse 204. Sur une pipeline déjà terminée, la route répond 204 sans rien changer : le résultat réel n'est pas écrasé. Un runner qui exécutait un job continue jusqu'au bout et son résultat est ignoré. Erreur : 404 `pipeline`.

### `POST /api/pipelines/{id}/rerun`

Relance une pipeline terminée : une nouvelle pipeline est créée sur le même commit, avec les mêmes jobs, les mêmes variables saisies au lancement et le moteur d'exécution actuel de l'instance. Ses jobs à lancer à la main attendent de nouveau. L'ancienne ne change pas. Rôle minimal : Contributeur·rice, ou Mainteneur·euse si la pipeline est celle d'une branche protégée.

Réponse 201 : la nouvelle pipeline, avec les champs de la liste. `rerunOf` y vaut `{id}`, et `triggeredBy` est la personne qui relance.

Erreurs : 400 `the pipeline has not finished`, 400 `the pipeline has no job to run again` (fichier invalide), 400 `CI is turned off for this repository`, 403 `branch '…' is protected: only a Maintainer can run its pipelines again`, 404 `pipeline`. Pour une pipeline de demande de fusion : 400 `merge request is not open`, 400 `the source branch has moved since this pipeline`, 409 `the merge request already has a pipeline running`.

### `POST /api/pipelines/{id}/jobs/{job_id}/rerun`

Relance un job `failed` d'une pipeline terminée, avec les jobs `skipped` qui l'attendaient. Les autres sont repris dans la nouvelle pipeline avec leur statut, leurs dates et leur journal, sous un nouvel identifiant. Un job qui attend aussi un autre job en échec reste `skipped`.

Rôles, réponse et erreurs : comme ci-dessus, plus 400 `only a failed job can be run again on its own` et 404 `job`.

## Rapports

Les rapports SARIF, LCOV, Cobertura, CycloneDX et JUnit qu'un job joint à sa pipeline. Voir [Rapports](/docs/ci-cd/rapports).

### `POST /api/jobs/{job_id}/reports/{format}`

Joint un rapport au job `job_id`, qui doit être en cours. Authentification : le `CI_JOB_TOKEN` de ce job, et lui seul (ni un jeton d'API, ni celui du runner, ni celui d'un autre job). `format` vaut `sarif`, `lcov`, `cobertura`, `cyclonedx` ou `junit`.

Paramètre de requête `name` (facultatif) : distingue deux rapports du même format ; par défaut, le nom du format. Corps : le fichier, 50 Mio au plus. Un rapport du même format et du même nom remplace le précédent, qui garde son identifiant.

Réponse 201 :

```json
{
  "id": "3f2a91c4-…",
  "jobId": "a1b2c3d4-…",
  "jobName": "test",
  "format": "junit",
  "name": "unit",
  "sizeBytes": 18432,
  "createdAt": "2026-03-01T10:02:00Z",
  "fileName": "test-unit.junit.xml"
}
```

Erreurs : 400 `unknown report format '<format>': use sarif, lcov, cobertura, cyclonedx or junit`, 400 `invalid report name '<name>': …`, 400 `this is not a valid <format> report: <raison>`, 400 `a job attaches 50 reports at most`, 503 `too many reports at once, try again later` avec un en-tête `Retry-After`, 401 `expected Bearer token`, 401 `invalid token` (jeton inconnu, ou job terminé), 404 `job` (jeton d'un autre job), 409 `the job is not running: it can't attach reports any more`, 413 `the report is larger than 50 MiB`.

### `GET /api/pipelines/{id}/reports`

Les rapports de la pipeline, du plus ancien au plus récent, sous la forme de la réponse ci-dessus. `jobName` est `null` si le job n'existe plus. Rôle minimal : Lecteur·rice. Erreur : 404 `pipeline`.

### `GET /api/pipelines/{id}/reports/{report_id}`

Télécharge un rapport. Rôle minimal : Lecteur·rice. Réponse 200 avec `Content-Type` `application/json`, `application/xml` ou `text/plain; charset=utf-8` selon le contenu, `Content-Disposition: attachment; filename="<fileName>"` et `X-Content-Type-Options: nosniff`.

Erreurs : 404 `pipeline`, 404 `report` (inconnu, ou d'une autre pipeline).

## Anomalies

Ce que `ferrisgit-scan` trouve dans le code, lu des rapports SARIF que les jobs joignent. Voir [Anomalies](/docs/ci-cd/rapports#anomalies). Rôle minimal : Lecteur·rice.

### `GET /api/pipelines/{id}/scans`

Les analyses de la pipeline : une par analyseur et par rapport.

Réponse 200 :

```json
[
  {
    "id": "7d0c…",
    "jobId": "a1b2c3d4-…",
    "source": "ferrisgit-scan/conflict-markers",
    "reportName": "sarif",
    "commitSha": "9f2c…",
    "problem": null,
    "total": 12,
    "newCount": 1,
    "closedCount": 2,
    "createdAt": "2026-03-01T10:02:00Z"
  }
]
```

- `problem` dit pourquoi il peut manquer des anomalies, et vaut `null` si l'analyse est complète.
- `newCount` vaut `null` quand il n'y avait rien à quoi comparer, et `closedCount` aussi quand l'analyse est incomplète.

Erreur : 404 `pipeline`.

### `GET /api/merge-requests/{id}/findings`

Ce que la demande de fusion apporte : la dernière analyse de chaque analyseur, sous la forme ci-dessus, avec `findings`. Si `newCount` est `null`, `findings` contient tout ce que l'analyse a trouvé. `commitSha` est le commit analysé, celui de la fusion des deux branches.

```json
"findings": [
  {
    "fingerprint": "5e1b…",
    "rule": {
      "id": "conflict-marker",
      "title": "Unresolved merge conflict",
      "help": "…",
      "url": null
    },
    "severity": "high",
    "message": "…",
    "path": "src/main.rs",
    "firstLine": 3,
    "lastLine": 5
  }
]
```

- `severity` vaut `info`, `low`, `medium`, `high` ou `critical`.
- `firstLine` et `lastLine` valent `null` quand l'anomalie porte sur le fichier entier.
- `rule.help` est du Markdown écrit par le rapport : à afficher comme tel, jamais comme du HTML.

Erreur : 404 `merge request`.

### `GET /api/repositories/{repository_id}/findings`

Les anomalies d'une branche, les plus graves d'abord.

| Paramètre | Effet |
|---|---|
| `branch` | La branche ; par défaut, celle du dépôt |
| `status` | `open` (par défaut) ou `closed` |
| `severity` | Une seule gravité |
| `source` | Un seul analyseur |
| `page` | La page, à partir de 1. Une page a 500 entrées, la dernière en a moins |

Réponse 200 :

```json
{
  "branch": "main",
  "baselines": [
    {
      "source": "ferrisgit-scan/conflict-markers",
      "reportName": "sarif",
      "commitSha": "9f2c…",
      "problem": null,
      "scannedAt": "2026-03-01T10:02:00Z",
      "openCount": 12
    }
  ],
  "findings": []
}
```

`baselines` dit où en est chaque analyseur, sans tenir compte des filtres. Chaque anomalie a les champs de la route précédente, plus `id`, `source`, `reportName`, `firstSeenAt`, `openedAt`, `openedCommit`, `closedAt` et `closedCommit`. `openedAt` est plus tard que `firstSeenAt` pour une anomalie qui a été fermée puis est revenue. `branch` vaut `null` dans un dépôt vide.

Erreurs : 404 `repository`, 400 `unknown status '<status>': use open or closed`, 400 `unknown severity '<severity>': use info, low, medium, high or critical`.

## Planifications

Une planification lance une pipeline sur une branche aux heures d'une expression cron. Toutes ces routes demandent le rôle Mainteneur·euse. Voir [Planifier une pipeline](/docs/ci-cd/premiers-pas#planifier-une-pipeline).

Une planification se présente ainsi :

```json
{
  "id": "5d0e…",
  "description": "Tests complets de la nuit",
  "cron": "30 2 * * *",
  "timezone": "Europe/Paris",
  "branch": "main",
  "workflow": null,
  "variables": { "SUITE": "full" },
  "active": true,
  "owner": { "id": "0b6c…", "username": "carol" },
  "nextRunAt": "2026-12-23T01:30:00Z",
  "lastRunAt": "2026-12-22T01:30:04Z",
  "lastError": null,
  "lastPipeline": { "id": "8f1a…", "status": "success" },
  "createdAt": "2026-12-01T09:00:00Z",
  "updatedAt": "2026-12-01T09:00:00Z"
}
```

- `owner` est la dernière personne qui l'a enregistrée : ses pipelines tournent avec ses droits. `null` si son compte a été supprimé.
- `nextRunAt` est `null` en pause, ou si l'expression ne peut plus être lue.
- `lastError` dit pourquoi la dernière exécution n'a lancé aucune pipeline, sinon `null`. `lastPipeline` est la dernière pipeline lancée, et reste après une exécution en échec.

### `GET /api/repositories/{repository_id}/pipeline-schedules`

Liste les planifications du dépôt, de la plus ancienne à la plus récente. Réponse 200 : un tableau de planifications.

### `POST /api/repositories/{repository_id}/pipeline-schedules`

Crée une planification, au nom de l'appelant. Au plus 20 par dépôt.

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `description` | texte | oui | 255 caractères au plus. |
| `cron` | texte | oui | Cinq champs : minute, heure, jour du mois, mois, jour de la semaine. Au plus une exécution toutes les 5 minutes. |
| `timezone` | texte | non | Nom IANA, comme `Europe/Paris`. Défaut : `UTC`. |
| `branch` | texte | oui | Une branche existante. |
| `workflow` | texte | non | La clé du [workflow](/docs/ci-cd/workflows) à lancer, dont `on` liste `schedule`. Sans lui, le fichier principal. |
| `variables` | objet | non | Comme pour [lancer une pipeline](#post-apirepositoriesrepository_idpipelines). |
| `active` | booléen | non | Défaut : `true`. |

Réponse 201 : la planification.

Erreurs :

- 400 `a schedule needs a description`, `a description is at most 255 characters`, `a repository has at most 20 schedules` ;
- 400 sur l'expression : `a cron expression has 5 fields (minute, hour, day of month, month, day of week), not …`, `invalid cron expression: …`, `the cron expression never matches a date`, `a schedule runs at most once every 5 minutes` ;
- 400 `unknown time zone '…'` ;
- 400 sur une variable : les messages de [lancer une pipeline](#post-apirepositoriesrepository_idpipelines) ;
- 403 `branch '…' is protected: only a Maintainer can start its pipelines` ;
- 400 `a schedule can't start this pipeline file: its `on` doesn't list schedule`, et les erreurs d'[entrées](#post-apirepositoriesrepository_idpipelines) ;
- 404 `repository`, 404 `branch '…'`, 404 `workflow '…' on this branch`.

### `PUT /api/repositories/{repository_id}/pipeline-schedules/{id}`

Remplace une planification : corps et erreurs comme pour la création, plus 404 `schedule`. L'appelant en devient le propriétaire. L'heure suivante est recalculée.

Réponse 200 : la planification.

### `DELETE /api/repositories/{repository_id}/pipeline-schedules/{id}`

Supprime une planification. Ses pipelines restent, avec `schedule` à `null`. Réponse 204. Erreur : 404 `schedule`.

### `POST /api/repositories/{repository_id}/pipeline-schedules/{id}/run`

Lance la pipeline de la planification tout de suite, avec les droits de l'appelant, même en pause. `nextRunAt` ne change pas ; `lastRunAt`, `lastError` et `lastPipeline` sont mis à jour.

Réponse 201 : la nouvelle pipeline, avec les champs de la liste et `source` à `schedule`.

Erreurs : 400 `CI is turned off for this repository`, 400 `there is no pipeline file '…' in this commit`, 400 `the pipeline file has no job for scheduled pipelines of this branch`, 400 sur une variable, 403 `branch '…' is protected: only a Maintainer can start its pipelines`, 404 `schedule`, 404 `branch '…' no longer exists`.

## Lire et écrire un fichier de pipeline

Ces deux routes sont celles de l'[éditeur visuel](/docs/ci-cd/editeur-visuel) : elles font passer un fichier `.ferrisgit-ci.yml` à une description JSON et inversement, avec l'analyseur du serveur. Elles ne touchent à aucun dépôt et n'enregistrent rien ; tout·e utilisateur·rice connecté·e peut les appeler. Le corps est limité à 256 Kio.

Une description a la forme `{ "stages": ["build", "test"], "jobs": { "compile": { "stage": "build", "image": "rust:1", "script": ["cargo build"], "variables": {}, "needs": [], "tags": [], "cache": [] } } }`. Les champs vides d'un job peuvent être omis. `image` vaut `""` pour un job qui n'en a pas : avec des `tags`, il tourne sur la machine d'un runner. Un job limité par des [`rules`](/docs/ci-cd/reference-yaml#rules) a aussi un champ `"rules": { "branches": [], "tags": [], "mergeRequests": true, "schedules": true, "changes": [], "manual": true }`, où seules figurent les clés du fichier ; il est absent sans `rules`. Une clé inconnue dans `rules` est refusée en 422. Quand le fichier les a, la description porte aussi `name`, `on` et `inputs`, et un job `artifacts`, ou `workflow`, `with` et `secrets` s'il appelle un [workflow](/docs/ci-cd/workflows).

Un problème est un objet `{ "code", "message", … }` avec, selon le cas, `job`, `stage`, `dependency`, `key` ou `jobs`. Ce sont les erreurs de [validation](/docs/ci-cd/reference-yaml#erreurs-de-validation), mais toutes sont rapportées d'un coup, pas seulement la première. Les codes sont `invalid_yaml`, `unknown_stage`, `unknown_dependency`, `needs_must_precede_own_stage`, `needs_cycle`, `invalid_cache_key`, `invalid_image`, `invalid_artifacts`, `invalid_rules`, `invalid_call`, `invalid_workflow` et `too_large`. Au-delà de 100 problèmes, les suivants ne sont pas rapportés. Un avertissement est un objet `{ "code", "job"?, "stage"? }` qui n'empêche pas le fichier d'être accepté : `empty_image`, `empty_script`, `duplicate_stage`.

### `POST /api/pipeline-definitions/parse`

Lit un fichier de pipeline. Corps : `{ "yaml": "…" }`. Un fichier qui imbrique listes et dictionnaires entre crochets ou accolades sur plus de 64 niveaux est refusé sans être lu (problème `invalid_yaml`) : aucune pipeline n'en a besoin, et l'analyseur mettrait plusieurs secondes à le lire.

Réponse 200 :

| Champ | Description |
|---|---|
| `definition` | La description lue, ou `null` si le YAML n'a pas pu être lu. |
| `problems` | Les problèmes que le serveur reprocherait au fichier. |
| `warnings` | Les avertissements. |
| `ignoredFields` | Les clés que FerrisGit ne connaît pas (`include`, `jobs.release.when`…) : elles sont ignorées à l'exécution et disparaîtraient d'une réécriture. |
| `hasComments` | `true` si le fichier contient des commentaires, qu'une réécriture ne conserve pas. |

### `POST /api/pipeline-definitions/render`

Écrit une description en fichier de pipeline. Corps : `{ "definition": { … } }`.

Réponse 200 : `{ "yaml": "…", "problems": [], "warnings": [] }`. Le YAML est toujours produit, même s'il y a des problèmes : c'est à l'appelant de ne pas l'enregistrer tant que `problems` n'est pas vide. Les jobs sont écrits dans l'ordre des étapes, puis par nom.

### `GET /api/repositories/{repository_id}/pipeline-definition`

Renvoie le fichier de pipeline tel que la branche par défaut l'a, depuis l'endroit où le dépôt le range (le chemin des [réglages du dépôt](/docs/api/depots), `.ferrisgit-ci.yml` par défaut). C'est le point de départ de l'éditeur. Rôle minimal : Contributeur·rice.

Réponse 200 : `{ "path": ".ferrisgit-ci.yml", "branch": "main", "baseSha": "…", "yaml": "…" }`. `yaml` vaut `null` quand la branche n'a pas ce fichier ; `branch`, `baseSha` et `yaml` valent `null` pour un dépôt sans commit. `baseSha` est la pointe de la branche au moment de la lecture : elle sert à `proposal`. Erreur : 400 si le fichier n'est pas du texte UTF-8.

### `GET /api/repositories/{repository_id}/pipeline-definition/profile`

Dit de quoi la branche par défaut est faite, pour que l'éditeur propose une pipeline qui lui ressemble. Rôle minimal : Contributeur·rice. Le serveur parcourt l'arborescence sur trois niveaux de dossiers au plus (5 000 entrées au plus), sans entrer dans les dossiers de dépendances ou de sortie (`node_modules`, `target`, `vendor`, `dist`, `build`, `.venv`…), et lit les seuls fichiers qui disent quelque chose : `Cargo.toml`, `rust-toolchain(.toml)`, `package.json`, `.nvmrc`, `.node-version`, `go.mod`, `pyproject.toml`, `.python-version`. Les autres ne comptent que par leur présence (fichiers de verrouillage, `angular.json`, `Dockerfile`, `Chart.yaml`, `.sqlx`). Au plus 200 de ces fichiers sont lus, les moins profonds d'abord, et chacun s'il ne dépasse pas 256 Kio. Le résultat est gardé en mémoire pour ce commit (les 256 derniers commits lus) : tant que la branche par défaut ne bouge pas, la réponse ne relit rien.

Réponse 200 :

| Champ | Description |
|---|---|
| `projects` | Les projets trouvés, un par dossier. Chacun a `dir` (`""` pour la racine), `evidence` (les fichiers qui l'ont fait reconnaître) et `kind`, avec les champs propres à son genre (ci-dessous). Une caisse d'un workspace Cargo, ou un paquet d'un workspace npm, appartient au projet de la racine du workspace. |
| `dockerfiles` | Les dossiers qui ont un `Dockerfile`. |
| `helmCharts` | Les dossiers qui ont un `Chart.yaml`. |

| `kind` | Champs |
|---|---|
| `rust` | `workspace` ; `toolchain`, la version épinglée par `rust-toolchain.toml`, sinon le `rust-version` du manifeste, ou `null` : seuls des chiffres et des points comptent (`1.98.1`), une chaîne nommée comme `nightly` ou toute autre valeur n'est pas reprise ; `sqlxOffline`, vrai avec un dossier `.sqlx` à sa racine ou dans une de ses caisses ; `sqlxPostgres`, vrai quand un de ses `Cargo.toml` déclare sqlx avec sa fonctionnalité `postgres` (ses tests `#[sqlx::test]` demandent alors une base PostgreSQL). |
| `node` | `packageManager` (`npm`, `pnpm`, `yarnClassic`, `yarn`, `bun`, d'après le fichier de verrouillage ou le champ `packageManager`) ; `nodeVersion`, la version majeure de `.nvmrc`, `.node-version` ou `engines.node` ; `scripts`, ceux du `package.json` ; `framework` (`angular`, `react`, `vue`, `svelte`, `next` ou `null`) ; `testRunner` (`vitest`, `jest`, `karma`, `playwright` ou `null`). |
| `go` | `goVersion`, le `major.minor` de la ligne `go` de `go.mod`. |
| `python` | `tool` (`pip`, `poetry`, `uv`) ; `pythonVersion` ; `pytest` et `ruff`, vrais quand le projet les mentionne. |

Un dépôt sans commit répond `{ "projects": [], "dockerfiles": [], "helmCharts": [] }`. Erreur : 404 si le dépôt est inconnu ou si le rôle est insuffisant.

### `POST /api/repositories/{repository_id}/pipeline-definition/proposal`

Enregistre un fichier de pipeline comme n'importe quelle modification : sur une **nouvelle branche** `pipeline-editor/<8 caractères>`, avec une merge request vers la branche par défaut. La branche par défaut elle-même n'est jamais écrite. Rôle minimal : Contributeur·rice. Le commit est signé du nom et de l'adresse de l'appelant et bâti sur la pointe actuelle de la branche par défaut.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `yaml` | texte | oui | Le fichier complet. |
| `baseSha` | texte | oui | Le `baseSha` reçu à l'ouverture de l'éditeur. |
| `title` | texte | non | Titre de la merge request et message du commit. `Update the pipeline` si vide. |
| `description` | texte | non | Description de la merge request. |

Réponse 200 : `{ "branch": "pipeline-editor/3f9a1c2b", "commitSha": "…", "mergeRequestId": "…" }`. Si la merge request ne peut pas être ouverte, la branche créée pour elle est supprimée et l'erreur est renvoyée telle quelle.

Erreurs :

- 400 si le serveur refuserait le fichier (YAML mal formé, étape ou dépendance inconnue, clé de cache invalide, cycle : le message est celui de la [validation](/docs/ci-cd/reference-yaml#erreurs-de-validation)), si le fichier est identique à celui du dépôt, ou si le dépôt n'a encore aucun commit ;
- 409 si le fichier a changé sur la branche par défaut depuis `baseSha` : il faut rouvrir l'éditeur. D'autres fichiers qui ont avancé n'y changent rien ;
- 404 si le dépôt est inconnu ou si le rôle est insuffisant.

## Variables CI du dépôt

Ces variables sont injectées dans l'environnement des jobs du dépôt, avec l'un ou l'autre moteur. Une variable protégée ne l'est que dans les jobs [des branches protégées et des tags d'un·e Mainteneur·euse](/docs/ci-cd/variables-et-secrets#variables-protégées). Leur valeur n'est jamais renvoyée par l'API. Voir [Variables et secrets](/docs/ci-cd/variables-et-secrets).

### `GET /api/repositories/{repository_id}/ci-variables`

Liste les variables, par clé. Rôle minimal : Mainteneur·euse.

Réponse 200 : `[ { "id": "…", "key": "REGISTRY_TOKEN", "masked": true, "protected": true } ]`. Les valeurs ne sont pas incluses.

### `POST /api/repositories/{repository_id}/ci-variables`

Crée une variable, ou remplace la valeur d'une variable qui a déjà cette clé. Rôle minimal : Mainteneur·euse.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `key` | texte | oui | Nom de la variable : lettres ASCII, chiffres et `_`, sans commencer par un chiffre (un nom qu'un shell peut exporter). |
| `value` | texte | oui | Valeur, stockée chiffrée. |
| `masked` | booléen | non | Si `true` (défaut), la valeur est masquée dans les journaux des jobs. |
| `protected` | booléen | non | Si `true`, seuls les jobs des branches protégées et des tags d'un·e Mainteneur·euse la reçoivent. Absent : `true` pour une nouvelle variable, inchangé pour une existante. |

Réponse 200 : `{ "id", "key", "masked", "protected" }`. L'appel est un « créer ou remplacer » : la clé est unique par dépôt. Un nom invalide, une valeur de plus de 64 Kio ou une 201ᵉ variable sont refusés avec 400. `"masked": false` sur la clé d'un secret répond 409 et ne change rien : un secret ne redevient pas une variable simple par un simple remplacement.

```bash
curl -s -X POST "$BASE/api/repositories/$REPO_ID/ci-variables" \
  -H "Authorization: Bearer $JWT" -H 'Content-Type: application/json' \
  -d '{"key":"REGISTRY_TOKEN","value":"s3cret","masked":true}'
```

### `PATCH /api/repositories/{repository_id}/ci-variables/{id}`

Change la protection d'une variable, secret ou non, sans sa valeur. Rôle minimal : Mainteneur·euse. Corps : `{ "protected": false }`.

Réponse 200 : `{ "id", "key", "masked", "protected" }`. Erreur : 404 (variable inconnue pour ce dépôt).

### `DELETE /api/repositories/{repository_id}/ci-variables/{id}`

Supprime une variable. Rôle minimal : Mainteneur·euse. Réponse 204. Erreur : 404 (variable inconnue pour ce dépôt).

## Secrets CI du dépôt

Un secret est une variable CI masquée dans les journaux, dans la même liste et sous le même nom unique : `GET …/ci-variables` les montre aussi, avec `masked: true`. Il reçoit les mêmes garanties de chiffrement et le même chemin vers les jobs. Ces routes ne touchent que les secrets, et s'adressent à eux par leur nom : un script n'a pas à chercher un identifiant, ni à craindre de remplacer une variable simple.

### `GET /api/repositories/{repository_id}/ci-secrets`

Liste les secrets. Rôle minimal : Mainteneur·euse.

Réponse 200 : `[ { "id": "…", "key": "REGISTRY_TOKEN", "protected": true } ]`. Les valeurs ne sont jamais renvoyées.

### `PUT /api/repositories/{repository_id}/ci-secrets/{key}`

Crée un secret, ou remplace sa valeur. Rôle minimal : Mainteneur·euse.

Chemin : `key`, le nom du secret : lettres ASCII, chiffres et `_`, sans commencer par un chiffre. Corps : `{ "value": "s3cret" }`, et `protected`, facultatif, comme pour une variable.

Réponse 200 : `{ "id", "key", "protected" }`.

Erreurs : 400 `a CI secret name is letters, digits and _, not starting with a digit`, 400 `a CI secret can't be empty` (une valeur vide ne peut pas être masquée), 409 si une variable simple porte déjà ce nom. Elle reste alors telle quelle : supprimez-la d'abord.

```bash
curl -s -X PUT "$BASE/api/repositories/$REPO_ID/ci-secrets/REGISTRY_TOKEN" \
  -H "Authorization: Bearer $JWT" -H 'Content-Type: application/json' \
  -d '{"value":"s3cret"}'
```

### `DELETE /api/repositories/{repository_id}/ci-secrets/{key}`

Supprime un secret. Rôle minimal : Mainteneur·euse. Réponse 204. Erreur : 404 (pas de secret de ce nom, y compris si c'est une variable simple qui le porte : elle reste).

## Réglage lisible par tous

### `GET /api/settings/public`

Renvoie le moteur d'exécution de l'instance, et si les jobs ont Docker. Tout·e utilisateur·rice connecté·e peut l'appeler.

Réponse 200 : `{ "executionEngine": "docker-runners", "dockerInJobs": false }`. `executionEngine` vaut `docker-runners`, `kubernetes` ou `kubernetes-and-runners`. Le réglage complet est dans [`GET /api/admin/settings`](/docs/api/administration).

## Runners (administration)

Un runner est un processus `ferrisgit-runner` qui interroge le serveur pour obtenir des jobs. Ces routes sont réservées aux administrateur·rices : sinon 401 `admin access required`.

### `POST /api/admin/runners`

Enregistre un runner et renvoie son jeton. Demande une session.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `name` | texte | oui | Nom du runner. |
| `tags` | tableau de textes | non | Étiquettes du runner. Il ne prendra que les jobs dont toutes les étiquettes sont dans cette liste. |

Réponse 200 :

```json
{ "id": "b3c4…", "name": "vps-1", "tags": ["docker"], "token": "fgr_9a7e…" }
```

Le jeton (`fgr_` suivi de 64 caractères hexadécimaux) n'est visible qu'ici. Il n'expire jamais : seule la révocation l'invalide.

### `GET /api/admin/runners`

Liste les runners de toutes les portées. Réponse 200 : `[ { "id", "name", "tags", "executor", "lastHeartbeatAt", "createdAt", "scope" } ]`. `executor` vaut `docker` ou `host` (un [runner sur la machine](/docs/ci-cd/runners-machine)), et `null` tant que le runner n'a pas demandé de job. `scope` vaut `{ "kind", "path" }` : `kind` est `instance`, `group`, `repository` ou `user`, et `path` le chemin du groupe, celui du dépôt (`alice/blog`) ou le nom de l'utilisateur·rice, `null` pour l'instance. `lastHeartbeatAt` est mis à jour à chaque requête authentifiée du runner, et vaut `null` s'il n'a jamais appelé le serveur.

### `PATCH /api/admin/runners/{id}`

Change le nom ou les étiquettes d'un runner, quelle que soit sa portée. Corps, avec un champ au moins :

| Champ | Type | Description |
|---|---|---|
| `name` | texte | Le nouveau nom, 100 caractères au plus. |
| `tags` | tableau de textes | Les nouvelles étiquettes, qui remplacent toutes les anciennes : 50 au plus, de 100 caractères au plus. `[]` les retire toutes. |

Elles comptent dès la prochaine demande de job du runner ; le job qu'il exécute continue. Réponse 200 : le runner, comme dans la liste. 400 `give the runner a new name or new tags` sans aucun champ, 404 si l'identifiant n'existe pas.

### `DELETE /api/admin/runners/{id}`

Révoque un runner : son jeton cesse d'authentifier tout de suite. Les jobs qu'il avait pris et qui ne sont pas terminés repassent à `pending`, pour qu'un autre runner les reprenne. Réponse 204, même si l'identifiant n'existe pas.

## Runners d'un dépôt, d'un groupe ou d'un·e utilisateur·rice

Ces runners ne servent que [leur portée](/docs/ci-cd/runners-docker#à-qui-sert-un-runner). Les routes d'un dépôt demandent le rôle Mainteneur·euse sur le dépôt, celles d'un groupe le rôle Mainteneur·euse sur le groupe ; sans lui, la réponse est 404. Enregistrer un runner ou créer un jeton d'enregistrement demande une session, pas un jeton d'API. Celles de `/api/me` portent sur les dépôts personnels de l'utilisateur·rice connecté·e et n'acceptent qu'une session.

Un runner d'une autre portée répond 404 `runner`, même à quelqu'un qui gère les deux.

### `GET /api/repositories/{repository_id}/runners`

Réponse 200 : `{ "registrationTokenConfigured", "ownRunnersOnly", "runners": [ { "id", "name", "tags", "executor", "lastHeartbeatAt", "createdAt" } ] }`. `registrationTokenConfigured` dit si un jeton d'enregistrement existe, sans jamais donner sa valeur.

### `POST /api/repositories/{repository_id}/runners`

Enregistre un runner. Même corps que `POST /api/admin/runners`. Réponse 201 avec son jeton, visible cette seule fois. 409 quand la portée a déjà 50 runners.

### `PATCH /api/repositories/{repository_id}/runners/{id}`

Change le nom ou les étiquettes du runner. Même corps et même réponse que `PATCH /api/admin/runners/{id}`.

### `DELETE /api/repositories/{repository_id}/runners/{id}`

Révoque le runner, avec les mêmes effets que `DELETE /api/admin/runners/{id}`. Réponse 204.

### `POST /api/repositories/{repository_id}/runner-registration-token`

Crée le jeton d'enregistrement de la portée, ou remplace l'ancien. Réponse 201 : `{ "token": "fgrt_…" }`, visible cette seule fois.

### `DELETE /api/repositories/{repository_id}/runner-registration-token`

Supprime le jeton d'enregistrement : il n'enregistre plus aucun runner, ceux déjà enregistrés restent. Réponse 204.

### `GET /api/groups/{id}/runners`

Comme pour un dépôt, sans `ownRunnersOnly`.

### `POST /api/groups/{id}/runners`

Enregistre un runner du groupe, comme pour un dépôt.

### `PATCH /api/groups/{id}/runners/{runner_id}`

Change le nom ou les étiquettes d'un runner du groupe, comme pour un dépôt.

### `DELETE /api/groups/{id}/runners/{runner_id}`

Révoque un runner du groupe. Réponse 204.

### `POST /api/groups/{id}/runner-registration-token`

Crée ou remplace le jeton d'enregistrement du groupe.

### `DELETE /api/groups/{id}/runner-registration-token`

Supprime le jeton d'enregistrement du groupe. Réponse 204.

### `GET /api/me/runners`

Comme pour un dépôt, sans `ownRunnersOnly`.

### `POST /api/me/runners`

Enregistre un runner de l'utilisateur·rice, comme pour un dépôt, avec `currentPassword` en plus dans le corps. `currentPassword` est votre mot de passe actuel, demandé de nouveau : 400 `currentPassword is required` ou `current password is incorrect`, 429 après 10 essais en 5 minutes. Un e-mail prévient le titulaire.

### `PATCH /api/me/runners/{id}`

Change le nom ou les étiquettes d'un runner de l'utilisateur·rice, comme pour un dépôt.

### `DELETE /api/me/runners/{id}`

Révoque un runner de l'utilisateur·rice. Réponse 204.

### `POST /api/me/runner-registration-token`

Crée ou remplace le jeton d'enregistrement de l'utilisateur·rice. Corps : `{ "currentPassword": "…" }`. `currentPassword` est votre mot de passe actuel, demandé de nouveau : 400 `currentPassword is required` ou `current password is incorrect`, 429 après 10 essais en 5 minutes.

### `DELETE /api/me/runner-registration-token`

Supprime le jeton d'enregistrement de l'utilisateur·rice. Réponse 204.

### `PUT /api/repositories/{repository_id}/runner-settings`

Corps : `{ "ownRunnersOnly": true }` refuse les runners de l'instance pour ce dépôt ; `false`, la valeur de départ, les accepte. Rôle Mainteneur·euse. Réponse 204.

## API des runners

Ces routes sont appelées par `ferrisgit-runner`. Vous n'en avez besoin que pour écrire votre propre runner.

L'authentification se fait avec le jeton du runner :

```http
Authorization: Bearer fgr_…
```

Un jeton inconnu répond 401 `invalid runner token`, un en-tête absent 401 `missing Authorization header`. Chaque requête authentifiée met à jour la date de dernier signe de vie du runner. Le même jeton permet aussi de cloner en lecture, par Git en HTTP, les dépôts que le runner sert (le nom d'utilisateur·rice n'est pas contrôlé), mais pas de pousser.

Le déroulement est une boucle d'interrogation : toutes les 5 secondes par défaut (`FERRISGIT_POLL_INTERVAL_SECS`), le runner demande un job. S'il en reçoit un, il clone le dépôt, exécute les commandes, envoie les journaux par morceaux, puis rapporte le résultat.

### `POST /api/runner/register`

Enregistre un runner sans passer par un·e administrateur·rice, avec le jeton d'enregistrement de l'instance (réglage `runnerRegistrationToken`) ou celui d'un dépôt, d'un groupe ou d'un·e utilisateur·rice. Le runner prend la portée du jeton. Route anonyme.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `registration_token` | texte | oui | Jeton d'enregistrement. Ce champ est en `snake_case`, contrairement au reste de l'API. |
| `name` | texte | oui | Nom du runner. |
| `tags` | tableau de textes | non | Étiquettes du runner. |

Réponse 200 : `{ "id", "name", "tags", "token" }`, comme `POST /api/admin/runners`. Au-delà de 30 requêtes par minute depuis une même adresse, 429.

Erreurs : 401 `invalid registration token`, y compris quand aucun jeton n'est configuré ; 409 quand la portée a déjà 50 runners.

> **Note** : `ferrisgit-runner` n'appelle pas cette route. Il se configure avec un jeton déjà émis (`FERRISGIT_RUNNER_TOKEN`).

### `POST /api/runner/jobs/claim`

Demande le prochain job disponible. Authentification : jeton de runner.

Le serveur choisit, parmi les dépôts que le runner sert et sauf s'il doit laisser le job à [un runner plus proche](/docs/ci-cd/runners-docker#quel-runner-prend-un-job), le plus ancien job `pending` dont toutes les étiquettes figurent parmi celles du runner et que l'ordonnancement libère : ses `needs` ont réussi, ou, sans `needs`, tous les jobs des étapes précédentes ont réussi (voir [Ordre de lancement](/docs/ci-cd/reference-yaml#ordre-de-lancement)). Le premier job qui démarre fait passer la pipeline à `running`. Le job passe à `running`.

Corps, facultatif : `{ "executor": "docker" }` ou `{ "executor": "host" }`. Un runner `docker`, la valeur par défaut, ne reçoit que des jobs avec une `image` ; un runner `host` seulement des jobs sans `image`, qui ont toujours des étiquettes. Le reste du corps est ignoré : ce sont les étiquettes enregistrées avec le runner qui comptent.

Réponse 204 (corps vide) s'il n'y a rien à faire, y compris quand le plafond de jobs simultanés (`maxConcurrentJobs`) est atteint, pour un runner de l'instance. Sinon, réponse 200 :

```json
{
  "id": "a1b2…",
  "stage": "build",
  "name": "compile",
  "image": "rust:1.85",
  "script": ["cargo build --release"],
  "variables": { "RUST_LOG": "info" },
  "repositoryOwner": "alice",
  "repositoryName": "blog",
  "commitSha": "9fceb02d…",
  "ciVariables": { "REGISTRY_TOKEN": "s3cret" },
  "maskedValues": ["s3cret"]
}
```

`image` est absent pour un job sans image. `variables` vient du fichier de pipeline. `ciVariables` contient en clair les variables CI du dépôt (les protégées seulement si le job y a droit), les variables saisies au lancement, puis les variables prédéfinies, dont le `CI_JOB_TOKEN` émis pour ce job. Un job apporté par l'appel d'un workflow ne reçoit que les variables nommées par les `secrets` de l'appel, et pas celles saisies au lancement. `maskedValues` liste les valeurs de celles qui sont masquées, ce jeton compris : le runner les remplace dans chaque ligne de journal. `repositoryOwner` est ce qui précède le nom dans l'adresse de clonage : le propriétaire, ou le chemin du groupe (`acme/equipe`) pour un dépôt de groupe. `artifacts`, présent seulement quand le job déclare des [artefacts](/docs/ci-cd/artefacts), donne ses `paths` et son `when` : le runner envoie l'archive avec la route ci-dessous avant de rapporter le résultat. `dockerImage`, présent seulement quand Docker dans les jobs est activé, est l'image du démon Docker que le runner lance à côté du job (voir [Runners Docker](/docs/ci-cd/runners-docker#docker-dans-les-jobs)).

### `GET /api/runner/jobs/{id}`

Où en est le job. Authentification : jeton de runner. Un runner sur la machine l'appelle régulièrement pour savoir quand arrêter un job annulé.

Réponse 200 : `{ "status": "running" }`. Toute autre valeur veut dire que le serveur n'attend plus ce job.

Erreur : 404 `job` (inconnu, ou pris par un autre runner).

### `POST /api/runner/jobs/{id}/logs`

Ajoute un morceau de journal au job. Authentification : jeton de runner.

Corps : `{ "chunk": "Compiling…\n" }`. Le texte est ajouté à la suite des journaux déjà reçus. Au-delà de 4 Mio par job, il n'est plus gardé et le journal le signale. Réponse 204.

Erreurs : 404 `job` si le job n'existe pas ou n'a pas été pris par ce runner (la réponse est la même, pour ne pas révéler les identifiants), 409 `the job is over` si le job a déjà réussi ou échoué.

### `POST /api/runner/jobs/{id}/artifacts`

Envoie l'archive des artefacts d'un job en cours. Authentification : le jeton du runner qui a pris le job, ou, pour le moteur Kubernetes, le jeton du job lui-même, qui ne vaut que pour ce job et tant qu'il n'est pas terminé.

Corps : l'archive `.tar.gz`, en `application/gzip`. Le serveur l'écrit sur le disque au fil de l'envoi, sans la garder en mémoire. Un second envoi remplace le premier. L'archive expire après le `expire_in` du job.

Réponse 201 : `{ "sizeBytes": 4718592, "createdAt": "…", "expiresAt": "…" }`.

Erreurs : 400 `this job declares no artifacts`, 400 `the artifacts must be a .tar.gz archive` (le corps ne commence pas comme un gzip), 401 `invalid token`, 404 `job` (inconnu, ou pris par un autre runner, ou jeton d'un autre job), 409 `the job is not running: its artifacts can't change any more`, 413 `the artifacts are larger than the <n> MiB this instance accepts` (voir `maxArtifactSizeMb` dans l'[API d'administration](/docs/api/administration)). Après un refus, rien n'est gardé.

### `POST /api/runner/jobs/{id}/result`

Rapporte le résultat du job. Authentification : jeton de runner.

Corps : `{ "status": "success" }`, avec `status` parmi `success`, `failed` et `canceled`. Réponse 204.

Le serveur en déduit l'état de la pipeline. Un job `failed` ou `canceled` fait passer à `skipped` tous les jobs qui ne peuvent plus démarrer à cause de lui (ceux qui en dépendent par `needs` ou par une étape suivante, de proche en proche). Quand tous les jobs sont terminés, la pipeline passe à `failed` si un job a échoué, sinon à `canceled` si un job est annulé, sinon à `success`. L'échec d'une pipeline notifie la personne qui l'a déclenché et émet le webhook `pipeline_failed`. Un résultat pour un job déjà terminal est ignoré, pour qu'un runner en retard n'écrase pas une annulation.

Erreur : 404 `job` (inconnu, ou pris par un autre runner).

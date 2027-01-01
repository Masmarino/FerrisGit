# Scripts et agents

`fgit` est fait pour être piloté par un programme, script ou agent d'IA. Ce qui suit est un contrat : il ne change qu'avec une version, signalée dans le journal des versions.

## S'authentifier sans personne

Créez un [jeton d'API](/docs/api/authentification#jetons-dapi) dans [Mon compte](/docs/utilisation/compte-et-securite), avec les seules portées utiles, et donnez-le par l'environnement :

```bash
export FERRISGIT_TOKEN=fga_…
export FERRISGIT_HOST=git.example.com
fgit mr list --repo acme/api --json
```

| Variable | Effet |
|---|---|
| `FERRISGIT_TOKEN` | Le jeton à utiliser à la place de celui qui est gardé. Rien n'est écrit sur le disque. |
| `FERRISGIT_HOST` | L'instance à utiliser à la place de celle du remote Git. Obligatoire avec `FERRISGIT_TOKEN` quand l'instance vient du remote. |
| `FERRISGIT_CONFIG_DIR` | Le dossier de configuration de `fgit`. |
| `NO_COLOR` | Pas de couleur, même dans un terminal. |

`FERRISGIT_TOKEN` ne part que vers l'instance de `FERRISGIT_HOST`. Sans cette variable, `fgit` refuse de l'envoyer à l'instance que nomme le remote Git du dossier courant, et sort avec le code 5 : ce remote peut être celui d'un dépôt que vous ne contrôlez pas.

Git utilise le même jeton : `fgit repo clone`, `fgit mr create --push` et `fgit mr checkout` n'ont besoin de rien d'autre.

## Jamais de question

Sans terminal, `fgit` ne pose aucune question :

- Une valeur obligatoire qui manque est une erreur d'usage, qui nomme l'option : `error: --title is required`.
- Ce qui ne se défait pas (`mr merge`, `mr close`, `pipeline cancel`, `schedule delete`, `mirror delete`, `variable delete`, `secret delete`) demande `--yes`.
- `fgit auth login` ne reste pas à attendre, sauf avec `--web`.
- Git ne demande pas non plus d'identifiants : `GIT_TERMINAL_PROMPT` est à 0.

## Les sorties

Le résultat est sur la sortie standard. Les messages et la progression sont sur la sortie d'erreur. Hors d'un terminal, il n'y a ni couleur ni animation.

`--json` donne le résultat en JSON, sur une ligne hors d'un terminal. `--jq` le filtre avec une expression jq et implique `--json`. Une chaîne s'écrit alors sans guillemets, pour aller directement dans une variable, et une expression invalide échoue avant que la commande fasse quoi que ce soit.

```bash
MR=$(fgit mr create --title "Correctif" --push --jq .id)
fgit pipeline view --mr "$MR" --watch --jq .status
fgit mr merge "$MR" --yes
```

Les commandes qui écrivent renvoient aussi l'objet créé ou modifié. `schedule delete`, `mirror delete`, `variable delete`, `secret delete` et `auth logout` n'ont pas de résultat.

## Les codes de sortie

| Code | Sens | Réessayer ? |
|---|---|---|
| 0 | Réussi. | |
| 1 | Autre chose : Git a échoué, une pipeline suivie n'a pas réussi, un fichier local est illisible. | Selon le cas. |
| 2 | Usage : argument mauvais ou manquant, confirmation sans terminal pour répondre. | Non, corrigez la commande. |
| 3 | Authentification : pas de connexion, jeton invalide ou expiré. | Non, il faut un jeton. |
| 4 | Introuvable. C'est aussi la réponse pour ce que votre compte n'a pas le droit de voir. | Non. |
| 5 | Refusé par le serveur : portée, validation, conflit, limite de débit, conditions de fusion, branches en conflit. | Non, sauf la limite de débit. |
| 6 | Erreur du serveur, ou serveur injoignable. | Oui. |

## Découvrir l'interface

`fgit --help` liste les commandes et les codes de sortie, et chaque commande a son aide, avec ses options et des exemples : `fgit mr merge --help`. Un agent peut s'y retrouver seul.

Pour un agent, donnez un jeton aux portées étroites : un agent qui ne fait que lire et commenter n'a pas besoin de `merge-requests:write` sur tout, et un jeton n'atteint jamais ce que son propriétaire ne peut pas faire. Une portée manquante répond le code 5, avec le nom de la portée dans le message.

## Les champs JSON

Un champ n'apparaît ici que s'il fait partie du contrat. Ce que le serveur ajouterait n'atteint pas la sortie de `fgit` tant qu'il n'est pas nommé, pour qu'une mise à jour du serveur ne change pas ce que lit un script. `fgit api` fait exception : il rend la réponse du serveur telle quelle, comme décrite dans [l'API REST](/docs/api/introduction).

Les identifiants sont des UUID, les dates sont au format ISO 8601. `UserRef` vaut `{ id, username }`.

| Commandes | Champs |
|---|---|
| `repo list`, `view`, `create` | `id`, `name`, `description`, `owner`, `role`, `visibility`, `createdAt`, `path`. `repo view` ajoute `starCount`, `isStarred`, `sizeBytes`. |
| `issue list`, `view`, `create`, `edit`, `close`, `reopen`, `assign`, `parent`, `milestone` | `id`, `number`, `title`, `description`, `status`, `kind`, `type`, `parent`, `childProgress`, `fields`, `milestoneId`, `author`, `assignee`, `labels`, `commentCount`, `createdAt`, `closedAt`. `issue view --comments` ajoute `comments`. |
| `issue types` | Tableau de `key`, `name`, `description`, `icon`, `color`, `level`, `template`, `fields`, `enabled`, `isDefault`, `origin`, `issueCount`. |
| `issue labels`, et `labels` ci-dessus | Tableau de `id`, `name`, `color`. |
| `issue comment`, `mr comment`, et `comments` ci-dessus | `id`, `author`, `body`, `createdAt`. |
| `mr list`, `view`, `create`, `merge`, `close` | `id`, `sourceBranch`, `targetBranch`, `title`, `description`, `status`, `mergeCommitSha`, `milestoneId`, `author`, `labels`, `commentCount`, `pipeline`, `createdAt`, `closedAt`. `mr view --comments` ajoute `comments`. |
| `pipeline` d'une demande | `id`, `status`, `commitSha`, `sourceSha`, `createdAt`, `finishedAt`. |
| `mr review` | `userId`, `username`, `decision`, `stale`, `createdAt`. |
| `mr diff` | Tableau de `path`, `change`, `hunks`. Chaque hunk a des `rows` : `oldLine`, `oldContent`, `newLine`, `newContent`, `kind`. |
| `pipeline list`, `run`, `rerun`, `cancel` | `id`, `commitSha`, `branch`, `tag`, `status`, `createdAt`, `finishedAt`, `triggeredBy`, `commitMessage`, `error`, `mergeRequestId`, `sourceSha`, `rerunOf`, `source`, `schedule`, `workflow` (`key`, `name`). |
| `pipeline view` | Les mêmes, avec `variables` et `jobs` : `id`, `stage`, `name`, `status`, `needs`, `logs`, `logsPurgedAt`, `createdAt`, `startedAt`, `finishedAt`, `manual`, `startedBy`, `artifacts` (`sizeBytes`, `expiresAt`). |
| `pipeline play` | Le job lancé : les champs d'un job de `pipeline view`. |
| `pipeline logs` | Tableau de `name`, `status`, `logs`. Avec `--follow`, il sort une fois, à la fin de la pipeline. |
| `pipeline reports` | Tableau de `id`, `jobId`, `jobName`, `format`, `name`, `sizeBytes`, `createdAt`, `fileName`. |
| `workflow list` | `ref` et `workflows` : `key`, `path`, `name`, `on`, `inputs`, `error`. |
| `schedule list`, `create`, `edit` | `id`, `description`, `cron`, `timezone`, `branch`, `workflow`, `variables`, `active`, `owner`, `nextRunAt`, `lastRunAt`, `lastError`, `lastPipeline`, `createdAt`, `updatedAt`. `list` en donne un tableau. |
| `schedule run` | La pipeline lancée, comme `pipeline run`. |
| `mirror list`, `add`, `edit`, `sync` | `id`, `url`, `username`, `hasPassword`, `branches`, `tags`, `releasesOnly`, `forcePush`, `active`, `lastRunAt`, `lastSuccessAt`, `lastError`, `createdAt`, `updatedAt`. `list` en donne un tableau. |
| `release list` | `id`, `tagName`, `title`, `draft`, `prerelease`, `author`, `notesExcerpt`, `assetCount`, `createdAt`, `publishedAt`. |
| `release view`, `create` | `id`, `tagName`, `title`, `notes`, `draft`, `prerelease`, `author`, `targetCommitSha`, `assets`, `createdAt`, `publishedAt`. |
| `release upload`, et `assets` ci-dessus | `id`, `filename`, `contentType`, `sizeBytes`, `createdAt`. |
| `release download` | Tableau des chemins enregistrés. |
| `variable list`, `set` | `id`, `key`, `masked` (toujours `false`), `protected`. |
| `secret list`, `set` | `id`, `key`, `protected`. |
| `auth login` | `host`, `username`, `source` (`environment`, `keychain` ou `file`), `scopes`, `expiresAt`. |
| `auth status` | Tableau de `host`, `username`, `source`, `valid`, `error`, `isDefault`. |

Les valeurs possibles :

| Champ | Valeurs |
|---|---|
| `status` d'un ticket | `todo`, `in_progress`, `in_review`, `done` |
| `kind` d'un ticket | La clé d'un type du dépôt : `bug`, `feature`, `task`, `epic`, `subtask`, ou un type créé |
| `status` d'une demande | `open`, `merged`, `closed` |
| `decision` | `approved`, `changes_requested` |
| `status` d'une pipeline | `pending`, `running`, `success`, `failed`, `canceled` |
| `status` d'un job | Les mêmes, `skipped` et `manual` |
| `visibility` | `private`, `public` |

## Dans un job FerrisGit

Rangez le jeton dans un [secret de CI](/docs/ci-cd/variables-et-secrets) du dépôt, sous le nom `FERRISGIT_TOKEN` : les jobs des branches protégées, et des tags d'un·e Mainteneur·euse, le reçoivent dans leur environnement (tous les jobs s'il n'est pas protégé). Un job n'a aucun droit sur l'API tant que vous ne lui donnez pas de jeton.

```yaml
stages: [publier]

jobs:
  release:
    stage: publier
    image: alpine:3.24
    script:
      - wget -qO- https://raw.githubusercontent.com/Masmarino/FerrisGit/main/scripts/install-fgit.sh | FGIT_INSTALL_DIR=/usr/local/bin sh
      - fgit release create "v1.2.3" --repo git.example.com/acme/api --title "Version 1.2.3" --asset dist/app.tar.gz
```

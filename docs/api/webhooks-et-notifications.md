# Webhooks et notifications

Cette page décrit les routes des webhooks d'un dépôt, des notifications d'un·e utilisateur·rice, et deux routes qui s'y rattachent dans l'interface : le tableau de bord et la recherche. Toutes demandent un JWT (voir [Authentification](/docs/api/authentification)). Un rôle insuffisant répond 404, jamais 403. Pour l'usage dans l'interface, voir [Webhooks](/docs/utilisation/webhooks) et [Notifications et recherche](/docs/utilisation/notifications-et-recherche).

## Types d'événements

Les webhooks et les notifications partagent la même liste de 13 types :

| Type | Déclencheur |
|---|---|
| `merge_request_approved` | Une demande de fusion est approuvée. |
| `merge_request_changes_requested` | Des changements sont demandés sur une demande de fusion. |
| `merge_request_commented` | Une demande de fusion reçoit un commentaire. |
| `merge_request_merged` | Une demande de fusion est fusionnée. |
| `merge_request_closed` | Une demande de fusion est fermée. |
| `collaborator_added` | Un·e collaborateur·rice est ajouté. |
| `collaborator_role_changed` | Le rôle d'un·e collaborateur·rice change. |
| `collaborator_removed` | Un·e collaborateur·rice est retiré. |
| `pipeline_failed` | Une pipeline échoue. |
| `issue_assigned` | Un ticket est assigné. |
| `issue_commented` | Un ticket reçoit un commentaire. |
| `issue_closed` | Un ticket est fermé. |
| `push_mirror_failed` | Un [miroir](#miroirs) qui marchait n'arrive plus à pousser. |

Deux types n'existent que pour les notifications, et aucun webhook ne part pour eux : `issue_mentioned` (quelqu'un vous mentionne avec `@nom` dans un ticket ou un de ses commentaires) et `merge_request_mentioned` (la même chose dans une demande de fusion).

## Webhooks

Les routes de webhook demandent le rôle Mainteneur·euse sur le dépôt.

Un webhook est renvoyé sous cette forme. Le secret n'est jamais renvoyé :

```json
{
  "id": "f6a7…",
  "url": "https://ci.example.org/hooks/ferrisgit",
  "events": ["merge_request_merged", "pipeline_failed"],
  "active": true,
  "createdAt": "2026-03-01T10:00:00Z"
}
```

### `GET /api/repositories/{repository_id}/webhooks`

Liste les webhooks du dépôt. Rôle minimal : Mainteneur·euse. Réponse 200 : un tableau de webhooks.

### `POST /api/repositories/{repository_id}/webhooks`

Crée un webhook, actif. Rôle minimal : Mainteneur·euse.

Corps (tous les champs sont obligatoires) :

| Champ | Type | Description |
|---|---|---|
| `url` | texte | Adresse appelée, en `http` ou `https`. |
| `secret` | texte | Secret partagé, stocké chiffré, qui sert à signer les envois. |
| `events` | tableau de textes | Types d'événements auxquels s'abonner (voir le tableau plus haut). |

L'adresse est contrôlée à la création, puis à chaque envoi : elle ne doit pas viser une adresse de bouclage, privée (10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16), locale au lien (dont l'adresse des métadonnées cloud 169.254.169.254), multicast ou partagée (100.64.0.0/10), que l'hôte soit donné en toutes lettres ou en IP. Un dépôt peut avoir 20 webhooks au plus.

Réponse 200 : le webhook.

Erreurs : 400 `invalid webhook url`, 400 `webhook url scheme must be http or https, got <schéma>`, 400 `webhook url must have a host`, 400 `could not resolve webhook host: …`, 400 `webhook url resolves to a disallowed address (<ip>)`, 400 `unknown webhook event kind(s): …`, 400 `a repository may have at most 20 webhooks`.

```bash
curl -s -X POST "$BASE/api/repositories/$REPO_ID/webhooks" \
  -H "Authorization: Bearer $JWT" -H 'Content-Type: application/json' \
  -d '{"url":"https://ci.example.org/hooks/ferrisgit","secret":"un-secret","events":["pipeline_failed"]}'
```

### `PATCH /api/repositories/{repository_id}/webhooks/{id}`

Modifie un webhook. Rôle minimal : Mainteneur·euse. Tous les champs sont facultatifs : un champ absent garde sa valeur.

Corps :

| Champ | Type | Description |
|---|---|---|
| `url` | texte | Nouvelle adresse, contrôlée comme à la création. |
| `secret` | texte | Nouveau secret. |
| `events` | tableau de textes | Nouvelle liste d'événements. |
| `active` | booléen | Active ou suspend le webhook. |

Réponse 200 : le webhook à jour. Erreurs : celles de la création pour `url` et `events`, 404 (webhook inconnu pour ce dépôt).

### `DELETE /api/repositories/{repository_id}/webhooks/{id}`

Supprime un webhook. Rôle minimal : Mainteneur·euse. Réponse 204. Erreur : 404 (webhook inconnu pour ce dépôt).

### `GET /api/repositories/{repository_id}/webhooks/{id}/deliveries`

Liste les 20 dernières livraisons du webhook, de la plus récente à la plus ancienne. Rôle minimal : Mainteneur·euse.

Réponse 200 :

```json
[
  { "id": "a8b9…", "eventKind": "pipeline_failed", "httpStatus": 200, "success": true, "errorMessage": null, "createdAt": "2026-03-01T10:05:00Z" }
]
```

`httpStatus` vaut `null` si la requête n'a pas pu aboutir ; `errorMessage` dit alors pourquoi. Erreur : 404 (webhook inconnu pour ce dépôt).

## Miroirs

Un miroir publie certaines branches et certains tags du dépôt sur un autre serveur Git (voir [Miroirs](/docs/utilisation/miroirs)). Les routes demandent le rôle Mainteneur·euse sur le dépôt ; avec un jeton d'API, il faut la portée `repositories:write`, même pour lire.

Un miroir est renvoyé sous cette forme. Son mot de passe n'est jamais renvoyé, seulement `hasPassword` :

```json
{
  "id": "1c2d…",
  "url": "https://github.com/team/app.git",
  "username": "release-bot",
  "hasPassword": true,
  "branches": ["main"],
  "tags": ["v*"],
  "releasesOnly": false,
  "forcePush": false,
  "active": true,
  "lastRunAt": "2026-12-20T10:00:00Z",
  "lastSuccessAt": "2026-12-20T10:00:00Z",
  "lastError": null,
  "createdAt": "2026-12-01T09:00:00Z",
  "updatedAt": "2026-12-01T09:00:00Z"
}
```

### `GET /api/repositories/{repository_id}/push-mirrors`

Liste les miroirs du dépôt. Réponse 200 : un tableau de miroirs.

### `POST /api/repositories/{repository_id}/push-mirrors`

Crée un miroir. Corps :

| Champ | Type | Description |
|---|---|---|
| `url` | texte | Adresse du dépôt distant, en `https://`, sans identifiants, ni `?`, ni `#`. Contrôlée comme celle d'un webhook. |
| `username` | texte ou `null` | Nom d'utilisateur·rice, sans `:`. |
| `password` | texte, facultatif | Mot de passe ou jeton, stocké chiffré. |
| `branches` | tableau de textes | Motifs de branches ; `*` remplace n'importe quelle suite de caractères. |
| `tags` | tableau de textes | Motifs de tags. Il faut au moins un motif, branche ou tag. |
| `releasesOnly` | booléen | Ne pousse qu'à la publication d'une release : son tag, et les branches suivies ramenées à son commit. Demande un motif de tags. |
| `forcePush` | booléen | Écrase le distant quand il a divergé. |
| `active` | booléen | Un miroir en pause ne pousse rien. |

Réponse 201 : le miroir. Erreurs 400, entre autres : `the address of a mirror starts with https://`, `put the user name and password in their own fields, not in the address`, `a mirror needs at least one branch or tag pattern: it publishes nothing else`, `a mirror that publishes releases only needs a tag pattern for their tags`, `a repository has at most 10 push mirrors`, et celles du contrôle d'adresse des webhooks.

```bash
curl -s -X POST "$BASE/api/repositories/$REPO_ID/push-mirrors" \
  -H "Authorization: Bearer $JWT" -H 'Content-Type: application/json' \
  -d '{"url":"https://github.com/team/app.git","username":"release-bot","password":"'"$GITHUB_TOKEN"'","branches":["main"],"tags":["v*"],"releasesOnly":true,"forcePush":false,"active":true}'
```

### `PUT /api/repositories/{repository_id}/push-mirrors/{id}`

Remplace un miroir, avec le même corps. Sans `password`, le mot de passe enregistré reste ; `"password": ""` le retire. Changer `url` sans redonner le mot de passe est refusé (400 `give the password again to change the address: …`) : le mot de passe enregistré n'est envoyé qu'à l'adresse pour laquelle il a été donné. Réponse 200 : le miroir. Erreur en plus : 404 (miroir inconnu pour ce dépôt).

### `DELETE /api/repositories/{repository_id}/push-mirrors/{id}`

Supprime le miroir et son mot de passe ; ce qu'il a déjà poussé reste sur le distant. Réponse 204. Erreur : 404.

### `POST /api/repositories/{repository_id}/push-mirrors/{id}/sync`

Pousse tout de suite, et répond une fois l'envoi terminé (5 minutes au plus). Un miroir normal envoie toutes les branches et tous les tags qu'il suit ; un miroir `releasesOnly` envoie la release publiée la plus récente. Réponse 200 : le miroir, dont `lastError` dit si l'envoi a échoué. Erreurs : 400 si le miroir est en pause, ou si un miroir `releasesOnly` n'a pas de release à publier ; 404.

## Notifications

Les notifications sont personnelles : chaque route ne voit que celles du compte connecté.

Une notification a cette forme :

```json
{
  "id": "b9c0…",
  "kind": "merge_request_approved",
  "repositoryOwner": "alice",
  "repositoryName": "blog",
  "actorUsername": "bob",
  "mergeRequestId": "c2d4…",
  "mergeRequestTitle": "Corrige le menu",
  "pipelineId": null,
  "commitSha": null,
  "issueId": null,
  "issueNumber": null,
  "issueTitle": null,
  "role": null,
  "read": false,
  "createdAt": "2026-03-01T11:00:00Z"
}
```

`kind` est l'un des types du tableau plus haut, `issue_mentioned` ou `merge_request_mentioned`. Les champs qui ne concernent pas ce type valent `null` : `mergeRequest*` pour les demandes de fusion, `pipelineId` et `commitSha` pour une pipeline, `issue*` pour un ticket, `role` pour un changement de rôle de collaborateur·rice. `actorUsername` est la personne à l'origine de l'événement (`null` pour une pipeline et pour un miroir). Une notification `push_mirror_failed` ne porte que le dépôt : la raison de l'échec est sur le miroir.

### `GET /api/notifications`

Liste vos 50 notifications les plus récentes. Réponse 200 : un tableau de notifications.

### `GET /api/notifications/unread-count`

Compte vos notifications non lues. Réponse 200 : `{ "count": 3 }`.

### `POST /api/notifications/{id}/read`

Marque une notification comme lue. Réponse 204. La route répond aussi 204 si l'identifiant n'existe pas ou appartient à quelqu'un d'autre, sans rien changer.

### `POST /api/notifications/read-all`

Marque toutes vos notifications comme lues. Réponse 204.

## Tableau de bord

### `GET /api/dashboard`

Rassemble ce qui vous concerne. Aucun paramètre.

Réponse 200 :

```json
{
  "assignedIssues": [],
  "authoredIssues": [],
  "authoredMergeRequests": [],
  "mergeRequestsToReview": [],
  "waitingJobs": [],
  "activity": []
}
```

Chaque liste compte 20 éléments au plus.

- `assignedIssues` : les tickets qui vous sont assignés. `authoredIssues` : les tickets que vous avez ouverts. Dans les deux cas, ils viennent des dépôts que vous pouvez voir, publics compris.
- `authoredMergeRequests` : vos demandes de fusion.
- `mergeRequestsToReview` : les demandes de fusion à relire, limitées aux dépôts dont vous êtes membre (propriétaire, collaborateur·rice ou membre d'un groupe).
- `waitingJobs` : les jobs manuels que vous pouvez lancer, dans les dépôts où vous êtes au moins Mainteneur·euse. Seule compte la dernière pipeline de chaque workflow sur chaque branche ou tag, si elle a réussi depuis moins de 14 jours.
- `activity` : vos 20 dernières notifications, au format ci-dessus.

Un ticket est de la forme `{ "id", "number", "title", "status", "kind", "createdAt", "repository": { "id", "name", "path" }, "assignee": { "id", "username" } }`. `assignee` vaut `null` si personne n'est assigné. `path` est le chemin du dépôt en segments.

Une demande de fusion est de la forme :

```json
{
  "id": "5c0e…",
  "title": "Ajouter la météo",
  "status": "open",
  "sourceBranch": "meteo",
  "targetBranch": "main",
  "createdAt": "2026-12-28T09:12:00Z",
  "repository": { "id": "8a1f…", "name": "hello", "path": ["admin", "hello"] },
  "author": { "id": "77b2…", "username": "noa" },
  "pipeline": { "id": "0d3c…", "status": "success" },
  "approvedBy": ["ines"],
  "changesRequestedBy": [],
  "mergeable": true,
  "canMerge": true,
  "changes": { "files": 2, "additions": 9, "deletions": 4 }
}
```

- `pipeline` : la dernière pipeline de la demande, ou `null`.
- `approvedBy` et `changesRequestedBy` : les noms des personnes qui ont relu le dernier commit.
- `mergeable` : il ne manque rien de ce que le dépôt exige. Un conflit n'apparaît qu'au moment de fusionner.
- `canMerge` : votre rôle vous permet de fusionner.
- `changes` : la taille de la demande, ou `null` si les branches ne peuvent pas être comparées.

Un job en attente est de la forme `{ "id", "name", "pipelineId", "refName", "pipelineFinishedAt", "repository": { "id", "name", "path" } }`.

### `GET /api/dashboard/projects`

Donne les dépôts que vous suivez : d'abord vos favoris, puis ceux dont vous êtes membre, les plus récemment modifiés en premier. Aucun paramètre, 4 dépôts au plus.

Réponse 200 :

```json
[
  {
    "repository": { "id": "8a1f…", "name": "hello", "path": ["admin", "hello"] },
    "starred": true,
    "days": [false, true, true, false, false, false, true, true, false, false, false, false, true, true],
    "lastCommitAt": "2026-12-28T09:12:00Z",
    "openMergeRequests": 3
  }
]
```

`days` compte 14 jours en UTC, aujourd'hui en dernier : `true` si quelqu'un a fait un commit ce jour-là, sur n'importe quelle branche. `lastCommitAt` vaut `null` si le dépôt est vide.

## Recherche

### `GET /api/search`

Cherche dans les dépôts, tickets, demandes de fusion et utilisateur·rices que vous pouvez voir : vos dépôts, ceux où vous êtes collaborateur·rice ou membre d'un groupe, et les dépôts publics.

Paramètre de requête : `q`, le texte cherché. Un `q` vide ou fait d'espaces donne quatre listes vides. Les utilisateur·rices se trouvent par leur nom d'utilisateur·rice, tous comptes confondus.

Réponse 200 : au plus 8 résultats par type.

```json
{
  "repositories": [ { "id": "…", "name": "blog", "description": "…", "path": ["alice", "blog"], "visibility": "private" } ],
  "issues": [ { "id": "…", "number": 12, "title": "…", "status": "todo", "kind": "bug", "createdAt": "…", "repository": { "id": "…", "name": "blog", "path": ["alice", "blog"] } } ],
  "mergeRequests": [ { "id": "…", "title": "…", "status": "open", "sourceBranch": "…", "targetBranch": "main", "createdAt": "…", "repository": { "id": "…", "name": "blog", "path": ["alice", "blog"] } } ],
  "users": [ { "id": "…", "username": "alice" } ]
}
```

```bash
curl -s "$BASE/api/search?q=menu" -H "Authorization: Bearer $JWT"
```

# Tickets, étiquettes et jalons

Cette page décrit les routes des tickets (issues), de leurs commentaires, des étiquettes et des jalons. Le tableau kanban n'a pas de route propre : c'est la liste des tickets groupée par `status`, et on déplace une carte avec `PATCH …/status`. Toutes les routes demandent un JWT (voir [Authentification](/docs/api/authentification)). Un rôle insuffisant répond 404, jamais 403. Pour l'usage dans l'interface, voir [Tickets, étiquettes et jalons](/docs/utilisation/tickets).

## Objets

### Ticket

```json
{
  "id": "4a7b…",
  "number": 12,
  "authorId": "0b6c…",
  "assigneeId": null,
  "milestoneId": null,
  "title": "Le menu se ferme tout seul",
  "description": "…",
  "status": "todo",
  "kind": "bug",
  "type": { "key": "bug", "name": "Bug", "icon": "bug", "color": "#dc2626", "level": "standard", "builtIn": true },
  "parentIssueId": "9b2d…",
  "parent": { "number": 7, "title": "Refondre le menu" },
  "childProgress": null,
  "fields": {},
  "createdAt": "2026-03-01T10:00:00Z",
  "closedAt": null,
  "labels": [],
  "author": { "id": "0b6c…", "username": "alice" },
  "assignee": null,
  "commentCount": 0
}
```

- `number` est le numéro du ticket dans son dépôt, à partir de 1. Les routes de détail l'utilisent.
- `status` vaut `todo` (À faire), `in_progress` (En cours), `in_review` (En revue) ou `done` (Terminé). Ce sont les quatre colonnes du kanban.
- `kind` est la clé du type : `bug`, `feature`, `task`, `epic`, `subtask`, ou celle d'un type créé par le dépôt ou l'un de ses groupes. `type` en donne de quoi l'afficher. `builtIn` dit que c'est un type fourni par FerrisGit, non modifié.
- `closedAt` est renseigné quand le statut est `done`.
- `parent` est le ticket dont il fait partie, ou `null`. `parentIssueId` en donne l'identifiant.
- `childProgress` compte les tickets placés directement dessous et ceux qui sont fermés : `{ "total": 5, "closed": 2 }`, ou `null` s'il n'y en a aucun.
- `fields` donne la valeur des champs du type, par clé. Un champ vide n'y est pas.
- `author` et `assignee` valent `null` quand le compte n'existe plus ou quand il n'y a pas d'assigné.

### Type de ticket

```json
{
  "key": "incident",
  "name": "Incident",
  "description": "Un service est en panne",
  "icon": "flag",
  "color": "#ea580c",
  "level": "standard",
  "template": "## Impact\n",
  "fields": [
    { "key": "severity", "name": "Severity", "kind": "select", "required": true, "options": ["Low", "High"] }
  ],
  "enabled": true,
  "isDefault": false,
  "origin": "repository",
  "groupId": null,
  "own": true,
  "redefines": false,
  "issueCount": 3
}
```

- `key` identifie le type. Elle est tirée du nom à la création et ne change plus.
- `level` vaut `epic`, `standard` ou `subtask`. Le parent d'un ticket est toujours du niveau juste au-dessus.
- `template` est le texte par lequel commence la description d'un nouveau ticket. C'est à l'interface de le proposer : l'API ne l'ajoute pas.
- `fields` décrit les champs propres au type. `kind` vaut `text`, `number`, `date` (`AAAA-MM-JJ`), `select` (l'une des `options`), `checkbox` (booléen) ou `url` (`http` ou `https`).
- `enabled` dit si un nouveau ticket peut le prendre, `isDefault` s'il est pris quand aucun n'est précisé.
- `origin` vaut `builtIn` (fourni par FerrisGit), `group` (`groupId` dit lequel) ou `repository`. `own` est vrai si le type est défini à l'endroit demandé, et `redefines` s'il y remplace un type hérité.
- `issueCount` compte les tickets du dépôt, ou de tous les dépôts du groupe, qui ont ce type.

### Étiquette

```json
{ "id": "5c8d…", "name": "bug", "color": "#d73a4a", "repositoryId": "3c1f…", "groupId": null, "createdAt": "2026-03-01T10:00:00Z" }
```

Une étiquette appartient soit à un dépôt (`repositoryId` renseigné), soit à un groupe (`groupId` renseigné), jamais aux deux.

### Jalon

```json
{ "id": "6d9e…", "title": "v1.0", "description": "", "dueDate": "2026-06-01T00:00:00Z", "state": "open", "repositoryId": "3c1f…", "groupId": null, "createdAt": "2026-03-01T10:00:00Z" }
```

`state` vaut `open` ou `closed`. `dueDate` est facultative (`null`).

## Tickets

### `GET /api/repositories/{repository_id}/issues`

Liste les tickets du dépôt, par numéro croissant. Rôle minimal : Lecteur·rice.

Paramètres de requête :

| Paramètre | Description |
|---|---|
| `labelIds` | UUID séparés par des virgules. Garde les tickets qui portent au moins l'une de ces étiquettes. |
| `milestoneId` | UUID d'un jalon. |
| `kind` | Clé d'un type. |
| `parent` | Numéro d'un ticket. Garde ceux qui sont placés directement dessous. |

Réponse 200 : un tableau de tickets. Pour construire un kanban, regroupez-les par `status`. Erreurs : 400 `labelIds must be a comma-separated list of UUIDs`, 404 `parent issue`.

### `POST /api/repositories/{repository_id}/issues`

Crée un ticket, au statut `todo`. Rôle minimal : Contributeur·rice. Sur un dépôt public, un·e utilisateur·rice connecté·e sans rôle est Lecteur·rice : ce rôle lit les tickets mais n'en ouvre pas (404).

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `title` | texte | oui | Titre. |
| `description` | texte | oui | Description, éventuellement vide. |
| `kind` | texte | non | Clé d'un type activé. Sans elle, le type par défaut. |
| `parentNumber` | nombre ou `null` | non | Numéro du ticket dont il fait partie. Obligatoire pour une sous-tâche. |
| `fields` | objet | non | Valeur des champs du type, par clé. Les champs obligatoires doivent y être. |

Réponse 200 : le ticket. Erreurs : 400 si le type n'existe pas ou est désactivé, 400 si un champ manque, est inconnu ou n'a pas la bonne forme, et celles de `PUT …/parent`.

```bash
curl -s -X POST "$BASE/api/repositories/$REPO_ID/issues" \
  -H "Authorization: Bearer $JWT" -H 'Content-Type: application/json' \
  -d '{"title":"Le menu se ferme tout seul","description":"","kind":"bug"}'
```

### `GET /api/repositories/{repository_id}/issues/{number}`

Renvoie un ticket par son numéro. Rôle minimal : Lecteur·rice. Réponse 200 : le ticket. Erreur : 404 `issue`.

### `PATCH /api/repositories/{repository_id}/issues/{number}`

Modifie le titre, la description, le type, le parent, les champs et le jalon. Rôle minimal : Contributeur·rice.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `title` | texte | oui | Titre. |
| `description` | texte | oui | Description. |
| `kind` | texte | oui | Clé d'un type. Un type désactivé n'est accepté que si le ticket l'a déjà. |
| `parentNumber` | nombre ou `null` | non | Numéro du ticket dont il fait partie. Absent, le parent ne change pas. |
| `fields` | objet | non | Remplace tous les champs. Absent, ils ne changent pas. |
| `milestoneId` | UUID ou `null` | oui | Jalon associé. `null` le retire. Le champ doit être présent. |

Réponse 200 : le ticket à jour.

Un ticket qui en contient d'autres ne peut prendre qu'un type du même niveau. Changer de niveau demande un parent qui convienne au nouveau : sinon, 400. Les valeurs des champs que le nouveau type n'a pas sont perdues.

Erreurs : celles de la création, 400 `milestoneId is required on an issue update; send null to clear it`, 400 `milestone … is not usable on this repository`, 404 `issue`, 404 `milestone`.

### `PATCH /api/repositories/{repository_id}/issues/{number}/status`

Déplace le ticket dans une colonne du kanban. Rôle minimal : Contributeur·rice.

Corps : `{ "status": "in_progress" }`, avec `status` parmi `todo`, `in_progress`, `in_review`, `done`. Passer à `done` ferme le ticket, comme `POST …/close` : `closedAt` est renseigné, l'auteur·rice est notifié·e et le webhook `issue_closed` part. Tout autre statut efface `closedAt`.

Réponse 200 : le ticket. Erreurs : 400 `unknown issue status: …`, 404 `issue`.

### `POST /api/repositories/{repository_id}/issues/{number}/assign`

Assigne le ticket, ou retire l'assignation. Rôle minimal : Contributeur·rice. La personne assignée reçoit une notification (sauf si c'est vous) et le webhook `issue_assigned` part.

Corps : `{ "assigneeId": "…" }`, ou `{ "assigneeId": null }` pour désassigner. L'assigné doit avoir au moins le rôle Contributeur·rice sur le dépôt : propriétaire d'un dépôt personnel, collaborateur·rice direct, ou membre d'un groupe qui contient le dépôt (le rôle hérité d'un groupe parent compte). Un·e Lecteur·rice, ou une personne sans rôle, est refusé.

Réponse 200 : le ticket. Erreurs : 400 `assignee must be at least a contributor on this repository`, 404 `issue`.

### `PUT /api/repositories/{repository_id}/issues/{number}/parent`

Place le ticket sous un autre du même dépôt, ou l'en retire. Rôle minimal : Contributeur·rice. Un ticket va sous un epic, une sous-tâche sous un ticket, et un epic n'a pas de parent.

Corps : `{ "parentNumber": 7 }`, ou `{ "parentNumber": null }` pour le retirer. Réponse 200 : le ticket. Erreurs : 400 `#… is not an epic`, 400 `#… can't have sub-tasks: it is an epic or a sub-task itself`, 400 `an epic can't be part of another issue`, 400 `a sub-task needs a parent issue`, 404 `parent issue`, 404 `issue`.

### `PUT /api/repositories/{repository_id}/issues/{number}/labels`

Remplace l'ensemble des étiquettes du ticket. Rôle minimal : Contributeur·rice.

Corps : `{ "labelIds": ["…"] }` (une liste vide les retire toutes). Quand la liste ajoute une étiquette d'un [ensemble](/docs/utilisation/tickets), comme `Priorité/Haute`, les autres du même ensemble sont retirées ; si elle en ajoute plusieurs, la dernière reste. Réponse 200 : le tableau des étiquettes du ticket. Erreurs : 404 `label`, 404 `issue`, 400 `label … is not usable on this repository` (l'étiquette doit appartenir au dépôt ou à l'un de ses groupes).

### `POST /api/repositories/{repository_id}/issues/{number}/close`

Ferme le ticket : statut `done`, `closedAt` à l'instant. Rôle minimal : Contributeur·rice. L'auteur·rice est notifié·e (sauf en cas de fermeture par ses soins) et le webhook `issue_closed` part.

Réponse 200 : le ticket. Erreurs : 400 `issue is already closed`, 404 `issue`.

### `POST /api/repositories/{repository_id}/issues/{number}/reopen`

Rouvre un ticket fermé : statut `todo`, `closedAt` effacé. Rôle minimal : Contributeur·rice. Réponse 200 : le ticket. Erreurs : 400 `issue is not closed`, 404 `issue`.

### `GET /api/repositories/{repository_id}/issues/{number}/comments`

Liste les commentaires du ticket, dans l'ordre. Rôle minimal : Lecteur·rice.

Réponse 200 :

```json
[ { "id": "7e0f…", "authorId": "0b6c…", "author": { "id": "0b6c…", "username": "alice" }, "body": "Je regarde.", "createdAt": "2026-03-01T10:30:00Z" } ]
```

### `POST /api/repositories/{repository_id}/issues/{number}/comments`

Ajoute un commentaire. Rôle minimal : Contributeur·rice (un·e Lecteur·rice peut lire les commentaires, pas en ajouter). L'auteur·rice et la personne assignée du ticket sont notifiés (sauf vous-même) et le webhook `issue_commented` part.

Corps : `{ "body": "Je regarde." }`. Réponse 200 : le commentaire, même forme que ci-dessus. Erreur : 404 `issue`.

## Réactions

### `GET /api/repositories/{repository_id}/issues/{number}/reactions`

Les réactions du ticket et de ses commentaires. Rôle minimal : Lecteur·rice.

Réponse 200 : un tableau, une entrée par texte et par réaction.

```json
[
  {
    "commentId": null,
    "name": "thumbs_up",
    "emoji": "👍",
    "users": [ { "id": "…", "username": "alice" } ]
  }
]
```

`commentId` vaut `null` pour la description. `users` va de la première à la dernière personne à avoir réagi.

### `PUT /api/repositories/{repository_id}/issues/{number}/reactions/{name}`

Ajoute votre réaction à la description. Rôle minimal : Lecteur·rice. Sans effet si elle y est déjà. `name` vaut `thumbs_up`, `thumbs_down`, `laugh`, `hooray`, `confused`, `heart`, `rocket` ou `eyes`. Réponse 200 : le tableau de `GET …/reactions`. Erreurs : 400 `unknown reaction: …`, 404 `issue`.

### `DELETE /api/repositories/{repository_id}/issues/{number}/reactions/{name}`

Retire votre réaction. Mêmes règles et même réponse.

### `PUT /api/repositories/{repository_id}/issues/{number}/comments/{comment_id}/reactions/{name}`

Ajoute votre réaction à un commentaire. Mêmes règles, avec en plus 404 `comment`.

### `DELETE /api/repositories/{repository_id}/issues/{number}/comments/{comment_id}/reactions/{name}`

Retire votre réaction à un commentaire.

## Types de tickets

Un dépôt a les types fournis par FerrisGit, ceux de ses groupes, du plus haut au plus proche, puis les siens. Un type défini avec la clé d'un type hérité le remplace à cet endroit et en dessous. L'ordre, les types désactivés et le type par défaut forment un réglage à part : celui de l'endroit le plus proche s'applique en entier.

Lire demande le rôle Lecteur·rice sur le dépôt ou le groupe, modifier le rôle Mainteneur·euse. Toutes ces routes répondent 200 avec le tableau complet des types, dans l'ordre.

### `GET /api/repositories/{repository_id}/issue-types`

Les types du dépôt, y compris ceux qui sont désactivés.

### `POST /api/repositories/{repository_id}/issue-types`

Crée un type.

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `name` | texte | oui | 60 caractères au plus. |
| `icon` | texte | oui | Le nom d'une des icônes acceptées. |
| `color` | texte | oui | `#rrggbb`. |
| `level` | texte | oui | `epic`, `standard` ou `subtask`. |
| `description` | texte | non | Quand choisir ce type. |
| `template` | texte | non | Le modèle de description, en Markdown. |
| `fields` | tableau | non | 30 champs au plus, chacun avec `name`, `kind`, `required` et `options`. Sans `key`, elle est tirée du nom. |

Erreurs : 400 si une valeur n'est pas acceptée, 409 si la clé est déjà prise ou s'il y a déjà 50 types à cet endroit.

### `PUT /api/repositories/{repository_id}/issue-types/{key}`

Modifie un type du dépôt, ou remplace ici un type hérité. Même corps que la création. Un champ garde ses valeurs tant qu'il garde sa `key`. Erreurs : 400 `the level of a type can't change…`, 404 `issue type`.

### `DELETE /api/repositories/{repository_id}/issue-types/{key}`

Supprime un type du dépôt. S'il remplaçait un type hérité, celui-ci revient. Sinon, ses tickets doivent en prendre un autre du même niveau, donné par `?replacement=<clé>`.

Erreurs : 400 pour un type hérité (désactivez-le), 400 si le remplaçant ne convient pas, 404 `issue type`, 409 `issues still have the type …: give the one that replaces it`.

### `PUT /api/repositories/{repository_id}/issue-type-scheme`

Fixe l'ordre, les types désactivés et le type par défaut : `{ "order": ["bug", "task"], "disabled": ["feature"], "defaultKey": "bug" }`. Un type absent de `order` vient à la fin. Le type par défaut doit être activé et du niveau `standard`.

### `DELETE /api/repositories/{repository_id}/issue-type-scheme`

Revient au réglage hérité.

### `GET /api/groups/{group_id}/issue-types`

Les types proposés aux dépôts du groupe et de ses sous-groupes. Les routes qui suivent ont les mêmes corps et les mêmes erreurs que celles du dépôt.

### `POST /api/groups/{group_id}/issue-types`

Crée un type dans le groupe.

### `PUT /api/groups/{group_id}/issue-types/{key}`

Modifie un type du groupe, ou remplace un type hérité.

### `DELETE /api/groups/{group_id}/issue-types/{key}`

Supprime un type du groupe. `?replacement=` convertit les tickets de tous les dépôts du groupe, sauf de ceux qui ont leur propre version du type.

### `PUT /api/groups/{group_id}/issue-type-scheme`

Fixe l'ordre, les types désactivés et le type par défaut des dépôts du groupe.

### `DELETE /api/groups/{group_id}/issue-type-scheme`

Revient au réglage hérité.

## Étiquettes

Les étiquettes se créent sur un dépôt ou sur un groupe. Une étiquette de groupe est utilisable sur tous les dépôts de ce groupe et de ses sous-groupes. Le nom et la couleur sont libres : aucun format n'est contrôlé.

### `GET /api/repositories/{repository_id}/labels`

Liste les étiquettes propres au dépôt (pas celles de ses groupes), par nom. Rôle minimal : Lecteur·rice. Réponse 200 : un tableau d'étiquettes.

### `POST /api/repositories/{repository_id}/labels`

Crée une étiquette de dépôt. Rôle minimal : Contributeur·rice. Corps : `{ "name": "bug", "color": "#d73a4a" }` (les deux obligatoires). Réponse 200 : l'étiquette.

### `GET /api/groups/{group_id}/labels`

Liste les étiquettes d'un groupe. Rôle minimal : Lecteur·rice du groupe. Réponse 200 : un tableau d'étiquettes. Erreur : 404 `group`.

### `POST /api/groups/{group_id}/labels`

Crée une étiquette de groupe. Rôle minimal : Contributeur·rice du groupe. Corps et réponse : comme pour un dépôt. Erreur : 404 `group`.

### `PATCH /api/labels/{id}`

Modifie le nom et la couleur d'une étiquette. Rôle minimal : Contributeur·rice du dépôt ou du groupe auquel elle appartient. Corps : `{ "name": "…", "color": "…" }` (les deux obligatoires). Réponse 200 : l'étiquette. Erreur : 404 `label`.

### `DELETE /api/labels/{id}`

Supprime l'étiquette, qui disparaît des tickets et demandes de fusion qui la portaient. Même droit que `PATCH`. Réponse 204. Erreurs : 404 `label` (étiquette inconnue), 404 `repository` ou `group` (droit insuffisant).

## Jalons

### `GET /api/repositories/{repository_id}/milestones`

Liste les jalons propres au dépôt. Rôle minimal : Lecteur·rice. Réponse 200 : un tableau de jalons.

### `POST /api/repositories/{repository_id}/milestones`

Crée un jalon de dépôt, à l'état `open`. Rôle minimal : Contributeur·rice.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `title` | texte | oui | Titre. |
| `description` | texte | oui | Description, éventuellement vide. |
| `dueDate` | date | non | Échéance, en RFC 3339 complet (`2026-06-01T00:00:00Z`). Une date seule est refusée avec un 422. |

Réponse 200 : le jalon.

### `GET /api/groups/{group_id}/milestones`

Liste les jalons d'un groupe. Rôle minimal : Lecteur·rice du groupe. Réponse 200 : un tableau de jalons. Erreur : 404 `group`.

### `POST /api/groups/{group_id}/milestones`

Crée un jalon de groupe, utilisable sur les dépôts du groupe et de ses sous-groupes. Rôle minimal : Contributeur·rice du groupe. Corps et réponse : comme pour un dépôt. Erreur : 404 `group`.

### `PATCH /api/milestones/{id}`

Modifie un jalon, y compris pour le fermer. Rôle minimal : Contributeur·rice du dépôt ou du groupe propriétaire.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `title` | texte | oui | Titre. |
| `description` | texte | oui | Description. |
| `dueDate` | date ou `null` | non | Échéance. Un `dueDate` absent ou `null` efface l'échéance. |
| `state` | texte | oui | `open` ou `closed`. |

Réponse 200 : le jalon. Erreurs : 400 `invalid milestone state: …`, 404 `milestone` (jalon inconnu), 404 `repository` ou `group` (droit insuffisant).

### `DELETE /api/milestones/{id}`

Supprime le jalon. Même droit que `PATCH`. Réponse 204. Erreurs : comme `PATCH`, en 404.

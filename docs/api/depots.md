# Dépôts et groupes

Cette page décrit les routes des dépôts, des groupes, de la lecture des fichiers, des collaborateur·rices et des paramètres d'un dépôt. Toutes demandent un JWT (voir [Authentification](/docs/api/authentification)), sauf mention contraire.

Les rôles sont Lecteur·rice, Contributeur·rice et Mainteneur·euse. Un rôle insuffisant répond 404, jamais 403 (voir l'[introduction](/docs/api/introduction)). Les routes de lecture d'un dépôt public sont ouvertes en tant que Lecteur·rice à tout·e utilisateur·rice connecté·e.

Beaucoup de routes se désignent par l'identifiant du dépôt (`by-id/{id}`). Pour retrouver cet identifiant depuis un chemin, utilisez `GET /api/resolve/{*path}`.

Le paramètre `{ref}` des routes de fichiers accepte tout ce que Git sait résoudre : un nom de branche, un tag, `HEAD` ou un SHA de commit. Un nom contenant une barre oblique (`feature/login`) doit être encodé en `feature%2Flogin`.

## Réponse « dépôt »

Plusieurs routes renvoient un dépôt sous cette forme :

```json
{
  "id": "3c1f…",
  "name": "blog",
  "description": "Mon blog",
  "owner": "alice",
  "role": "owner",
  "visibility": "private",
  "createdAt": "2026-03-01T10:00:00Z",
  "path": ["alice", "blog"],
  "starCount": 3,
  "isStarred": false,
  "sizeBytes": 204800
}
```

- `role` est votre rôle : `owner` pour le propriétaire d'un dépôt personnel, sinon `reader`, `contributor` ou `maintainer`. Il vaut `null` pour un·e visiteur·euse anonyme.
- `visibility` vaut `private` ou `public`.
- `path` est le chemin du dépôt, découpé en segments. Utilisez-le pour construire les liens : les dépôts de groupe n'ont pas de chemin `owner/name`.
- `starCount`, `isStarred` et `sizeBytes` sont absents de la liste `GET /api/repositories`, des listes de groupe et de la réponse à une création. `sizeBytes` est aussi absent si la taille n'a pas pu être calculée.

## Dépôts

### `POST /api/repositories`

Crée un dépôt, personnel ou dans un groupe. Tout·e utilisateur·rice connecté·e peut créer un dépôt personnel.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `name` | texte | oui | Lettres, chiffres, `-` et `_` uniquement. |
| `visibility` | texte | oui | `private` ou `public`. |
| `description` | texte | non | Vide par défaut. |
| `groupPath` | texte | non | Chemin du groupe qui accueillera le dépôt, par exemple `acme/backend`. Il faut en être Mainteneur·euse. |
| `ciEnabled` | booléen | non | Active la CI. `true` par défaut. |
| `requiredApprovals` | entier | non | Approbations nécessaires pour fusionner. `0` par défaut. |
| `pipelineFilePath` | texte | non | Chemin du fichier de pipeline. `.ferrisgit-ci.yml` par défaut. |

Réponse 200 : le dépôt, avec `role: "owner"`.

Erreurs : 400 nom invalide, 400 `unknown visibility: …`, 400 `groupPath must not be empty`, 404 `group` (groupe inconnu, ou rôle de Mainteneur·euse manquant), 409 `a repository named '…' already exists` (chez vous) ou `a repository named '…' already exists in this group`.

```bash
curl -s -X POST "$BASE/api/repositories" -H "Authorization: Bearer $JWT" \
  -H 'Content-Type: application/json' \
  -d '{"name":"blog","visibility":"private","description":"Mon blog"}'
```

### `GET /api/repositories`

Liste les dépôts auxquels vous avez accès : ceux dont vous êtes propriétaire, ceux où vous êtes collaborateur·rice, et ceux des groupes dont vous êtes membre (sous-groupes compris). Les dépôts publics des autres n'y figurent pas : ils se trouvent par la recherche ou le catalogue public.

Paramètre de requête : `starred=true` ne garde que les dépôts que vous avez mis en favori.

Réponse 200 : un tableau de dépôts (sans `starCount`, `isStarred` ni `sizeBytes`). Un dépôt atteint par plusieurs chemins n'apparaît qu'une fois.

### `GET /api/repositories/{owner}/{name}`

Renvoie un dépôt **personnel** par le nom de son propriétaire et le sien. Pour un dépôt de groupe, passez par `GET /api/resolve/{*path}` puis `GET /api/repositories/by-id/{id}`. Une ancienne adresse d'un dépôt renommé ou transféré renvoie le dépôt tel qu'il est maintenant (`path` donne sa nouvelle adresse).

Rôle minimal : Lecteur·rice. Réponse 200 : le dépôt, avec `starCount`, `isStarred` et `sizeBytes`. Erreur : 404 `repository`.

### `GET /api/repositories/by-id/{id}`

Renvoie un dépôt par son identifiant, personnel ou de groupe. Rôle minimal : Lecteur·rice. Réponse 200 : le dépôt, avec `starCount`, `isStarred` et `sizeBytes`. Erreur : 404 `repository`.

### `PATCH /api/repositories/by-id/{id}`

Modifie la description et la visibilité d'un dépôt, le renomme ou le transfère. Seuls les champs présents changent ; un corps `{}` ne change rien et renvoie le dépôt tel qu'il est.

Rôle minimal : Mainteneur·euse (le propriétaire d'un dépôt personnel en a tous les droits). Un·e Contributeur·rice, un·e Lecteur·rice ou un·e utilisateur·rice sans accès reçoit 404.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `description` | texte | non | Nouvelle description. Une chaîne vide efface la description. |
| `visibility` | texte | non | `private` ou `public`. |
| `name` | texte | non | Nouveau nom : lettres, chiffres, `-` et `_`. |
| `namespace` | texte | non | Où transférer le dépôt : votre nom d'utilisateur·rice, ou le chemin d'un groupe dont vous êtes Mainteneur·euse (`acme/backend`). |

Réponse 200 : le dépôt, avec `starCount`, `isStarred` et `sizeBytes`. Après un renommage ou un transfert, `path` est la nouvelle adresse.

Un renommage ou un transfert déplace le dépôt et son wiki, et laisse l'ancienne adresse en **redirection** : `GET /api/resolve/{*path}`, `GET /api/repositories/{owner}/{name}`, l'API publique et Git (clonage, récupération et push) la suivent jusqu'au dépôt, tant qu'aucun autre dépôt ne prend cette adresse. Transféré dans un groupe, le dépôt garde son créateur·rice comme `owner` ; transféré dans votre espace, vous en devenez le propriétaire.

Le changement de visibilité est immédiat. Un dépôt rendu privé disparaît du catalogue public et de l'API publique (`/api/public/…`), et le clonage anonyme cesse de fonctionner ; rendu public, il apparaît dans le catalogue (si les pages publiques sont activées).

Erreurs : 400 `unknown visibility: …` (rien n'est modifié), 400 `repository name must be 1 to 100 characters, alphanumeric/-/_ only`, 400 `a repository can only be transferred to your own namespace or to a group you maintain`, 403 `only the owner of a personal repository can transfer or delete it`, 404 `repository`, 409 `a repository named '…' already exists there`.

```bash
curl -s -X PATCH "$BASE/api/repositories/by-id/$REPO_ID" -H "Authorization: Bearer $JWT" \
  -H 'Content-Type: application/json' \
  -d '{"description":"Mon blog, version publique","visibility":"public"}'
```

### `DELETE /api/repositories/by-id/{id}`

Supprime le dépôt, avec ses tickets, demandes de fusion, pipelines, releases et fichiers joints, son wiki et son stockage Git. L'action est définitive.

Rôle minimal : Mainteneur·euse. Réponse 204. Erreur : 404 `repository`.

### `POST /api/repositories/by-id/{id}/star`

Met le dépôt en favori. Rôle minimal : Lecteur·rice. Répéter l'appel ne change rien.

Réponse 200 :

```json
{ "starCount": 4, "isStarred": true }
```

### `DELETE /api/repositories/by-id/{id}/star`

Retire le favori. Rôle minimal : Lecteur·rice. Réponse 200 : `{ "starCount": 3, "isStarred": false }`.

## Lire le contenu

### `GET /api/repositories/{owner}/{name}/commits`

Liste les 20 derniers commits d'un dépôt personnel.

Rôle minimal : Lecteur·rice. Paramètre de requête : `ref`, une branche, un tag ou un SHA (`HEAD` par défaut).

Réponse 200 :

```json
[
  {
    "sha": "9fceb02d…",
    "message": "Corrige le lien du menu",
    "authorName": "Alice",
    "authorEmail": "alice@example.com",
    "committedAt": "2026-03-01T10:00:00Z"
  }
]
```

Un dépôt vide donne `[]`. Il n'y a pas de page suivante. Erreur : 404 (`repository`, ou `this ref does not exist`).

### `GET /api/repositories/by-id/{id}/commits`

Même réponse que la route précédente, pour n'importe quel dépôt désigné par son identifiant. Rôle minimal : Lecteur·rice. Paramètre de requête : `ref`.

### `GET /api/repositories/by-id/{id}/tree/{ref}`

Liste le contenu de la racine du dépôt pour une référence. Rôle minimal : Lecteur·rice.

Paramètre de requête : `lastCommit` (`true` par défaut). Avec `lastCommit=false`, la réponse arrive plus vite parce que le dernier commit de chaque entrée n'est pas cherché.

Réponse 200 :

```json
[
  { "name": "src", "isDir": true, "lastCommit": { "sha": "9fceb02d…", "message": "…", "authorName": "Alice", "authorEmail": "alice@example.com", "committedAt": "2026-03-01T10:00:00Z" } },
  { "name": "README.md", "isDir": false, "lastCommit": null }
]
```

`lastCommit` est `null` si le dernier commit de l'entrée est plus ancien que les 200 derniers commits examinés, ou si `lastCommit=false`. Erreur : 404 `this ref or path does not exist`.

### `GET /api/repositories/by-id/{id}/tree/{ref}/{*path}`

Liste le contenu d'un sous-dossier. Mêmes droits, paramètre et réponse que la route précédente. `path` est le chemin du dossier (`src/components`). Erreur : 404 `this ref or path does not exist`.

### `GET /api/repositories/by-id/{id}/blob/{ref}/{*path}`

Lit un fichier. Rôle minimal : Lecteur·rice.

Réponse 200 :

```json
{ "sha": "9fceb02d…", "size": 1203, "isBinary": false, "content": "# Titre\n…" }
```

`sha` est le commit résolu pour `ref`. `content` est `null` pour un fichier binaire (un octet nul dans les 8000 premiers) ou de plus de 1 Mio, mais `size` est toujours donnée. Erreur : 404 `this ref or path does not exist`.

### `GET /api/repositories/by-id/{id}/readme/{ref}`

Renvoie le `README.md` de la racine (la casse du nom est libre). Rôle minimal : Lecteur·rice.

Réponse 200 : `{ "content": "# Titre\n…" }`. `content` vaut `null` s'il n'y a pas de README, s'il dépasse 1 Mio ou si la référence n'existe pas.

### `GET /api/repositories/by-id/{id}/contributors/{ref}`

Liste les 20 contributeur·rices les plus actif·ves d'une référence, par nombre de commits décroissant, d'après les 1000 derniers commits. Rôle minimal : Lecteur·rice.

Réponse 200 : `[ { "name": "Alice", "email": "alice@example.com", "commitCount": 42 } ]`. Une référence inconnue donne `[]`.

### `GET /api/repositories/by-id/{id}/graph`

Donne de quoi dessiner l'historique récent : la branche par défaut, les branches qu'elle a fusionnées sur cette période, puis celles qui ont des commits à elles. Rôle minimal : Lecteur·rice.

Réponse 200 :

```json
{
  "defaultBranch": "main",
  "commits": [ { "sha": "9fceb02d…", "message": "…", "authorName": "Alice", "authorEmail": "…", "committedAt": "…", "tags": ["v1.0.0"] } ],
  "branches": [ { "name": "theme", "commits": [ … ], "forkSha": "9fceb02d…", "mergeSha": null } ],
  "openBranchCount": 1
}
```

Les commits vont du plus récent au plus ancien : 40 au plus pour la branche par défaut, 20 par branche. `name` est `null` pour une branche supprimée après sa fusion, `forkSha` quand le point de départ est trop ancien ou n'existe pas, et `mergeSha` pour une branche pas encore fusionnée. Au plus 12 branches fusionnées et 12 branches ouvertes, les plus récentes ; `openBranchCount` compte toutes les branches ouvertes. Un dépôt sans commit donne `null`.

### `GET /api/repositories/by-id/{id}/languages/{ref}`

Répartition des langages d'une référence. Rôle minimal : Lecteur·rice.

Réponse 200 :

```json
{ "languages": [ { "name": "Rust", "bytes": 120400, "percentage": 71.3 } ] }
```

Seuls les 6 premiers langages sont détaillés ; les autres sont regroupés sous `Other`. La liste est vide pour une référence inconnue, et aussi quand le dépôt compte plus de 2000 fichiers (aucune barre partielle n'est fournie).

### `GET /api/repositories/{repository_id}/branches`

Liste les branches locales. Rôle minimal : Lecteur·rice.

Réponse 200 : `[ { "name": "main", "tipSha": "9fceb02d…", "isDefault": true } ]`.

## Paramètres du dépôt

### `GET /api/repositories/{repository_id}/settings`

Renvoie les paramètres de CI et de fusion. Rôle minimal : Mainteneur·euse.

Réponse 200 :

```json
{ "pipelineFilePath": ".ferrisgit-ci.yml", "ciEnabled": true, "requiredApprovals": 0, "pipelineMustSucceed": false, "defaultMergeMethod": "merge" }
```

### `PUT /api/repositories/{repository_id}/settings`

Modifie les paramètres. Rôle minimal : Mainteneur·euse. Tous les champs sont facultatifs : un champ absent garde sa valeur.

Corps :

| Champ | Type | Description |
|---|---|---|
| `pipelineFilePath` | texte | Chemin du fichier de pipeline. |
| `ciEnabled` | booléen | Active ou coupe la CI. |
| `requiredApprovals` | entier | Approbations nécessaires avant fusion. Pas de valeur négative. |
| `pipelineMustSucceed` | booléen | La fusion attend que la dernière pipeline de la demande, celle du commit actuel de la branche source, ait réussi. |
| `defaultMergeMethod` | texte | Méthode de fusion proposée en premier, et appliquée quand une fusion n'en nomme pas : `merge`, `squash` ou `rebase`. |

Réponse 200 : les paramètres, comme `GET`. Erreurs : 400 `required_approvals must not be negative`, 400 `unknown merge method: …`.

## Branches protégées

Une règle protège toutes les branches dont le nom correspond à son motif. Une branche protégée ne reçoit aucun push : ni mise à jour, ni push forcé, ni suppression. Ses changements arrivent par une demande de fusion. Seule exception : un·e Mainteneur·euse peut créer une branche protégée qui n'existe pas encore. Voir [Branches protégées](/docs/utilisation/cloner-et-pousser#branches-protégées).

### `GET /api/repositories/{repository_id}/protected-branches`

Liste les règles, de la plus ancienne à la plus récente. Rôle minimal : Lecteur·rice.

Réponse 200 : `[ { "id": "5b1e…", "pattern": "main", "requiredApprovals": 1, "requiredChecks": ["pipeline"], "createdAt": "2026-03-01T10:00:00Z" } ]`.

`requiredApprovals` et `requiredChecks` sont ce qu'une fusion vers ces branches exige : voir [Conditions de fusion](/docs/utilisation/merge-requests#conditions-de-fusion).

### `POST /api/repositories/{repository_id}/protected-branches`

Protège un motif. Rôle minimal : Mainteneur·euse.

Corps :

| Champ | Type | Obligatoire | Description |
|---|---|---|---|
| `pattern` | texte | oui | Un nom de branche, sans `refs/heads/`, où `*` remplace n'importe quelle suite de caractères, `/` compris. Les espaces autour sont retirés. |
| `requiredApprovals` | entier | non | Approbations qu'une fusion vers ces branches exige, de 0 (par défaut) à 100. |
| `requiredChecks` | liste de textes | non | Vérifications qui doivent avoir réussi sur le commit source de la demande : `pipeline` pour ses pipelines, `pipeline/<job>` pour l'un des jobs du fichier principal, `workflow/<clé>` et `workflow/<clé>/<job>` pour un [workflow](/docs/ci-cd/workflows#demandes-de-fusion). Les noms sont nettoyés de leurs espaces et des doublons ; 50 au plus, de 100 caractères au plus chacun. |

Réponse 201 : la règle, comme dans la liste. Erreurs : 400 `invalid branch pattern: …` (vide, plus de 255 caractères, commence par `refs/`, `-` ou `/`, finit par `/` ou `.lock`, contient `..`, `//`, un espace ou l'un de `~ ^ : ? [ \`), 400 `required approvals must be between 0 and 100`, 400 `invalid check name: …`, 400 `a rule names at most 50 checks`, 404 `repository`, 409 si le motif est déjà protégé.

```bash
curl -s -X POST "$BASE/api/repositories/$REPO_ID/protected-branches" \
  -H "Authorization: Bearer $JWT" -H 'Content-Type: application/json' \
  -d '{"pattern":"main"}'
```

### `PUT /api/repositories/{repository_id}/protected-branches/{id}`

Change ce qu'une fusion vers les branches de la règle exige. Rôle minimal : Mainteneur·euse. Le motif ne change pas.

Corps : `{ "requiredApprovals": 2, "requiredChecks": ["pipeline", "pipeline/test"] }`. Seuls les champs présents changent.

Réponse 200 : la règle. Erreurs : comme pour `POST`, et 404 `protected branch` (règle inconnue ou d'un autre dépôt).

### `DELETE /api/repositories/{repository_id}/protected-branches/{id}`

Retire une règle. Rôle minimal : Mainteneur·euse. Réponse 204. Erreurs : 404 `repository`, 404 `protected branch` (règle inconnue ou d'un autre dépôt).

## Collaborateur·rices

Les collaborateur·rices sont des accès directs à un dépôt. Les rôles possibles sont `reader`, `contributor` et `maintainer`.

> **Note** : ajouter, changer ou retirer un·e collaborateur·rice demande le rôle Mainteneur·euse, rôle hérité d'un groupe compris, ou d'être le propriétaire d'un dépôt personnel. Sinon la route répond 404 `repository`.

### `GET /api/repositories/{repository_id}/collaborators`

Liste les collaborateur·rices directs. Il faut un rôle explicite : l'ouverture d'un dépôt public aux Lecteur·rices ne suffit pas.

Réponse 200 : `[ { "userId": "…", "username": "bob", "role": "contributor", "createdAt": "2026-03-01T10:00:00Z" } ]`.

### `POST /api/repositories/{repository_id}/collaborators`

Ajoute un·e collaborateur·rice. Le·la collaborateur·rice reçoit une notification et un webhook `collaborator_added` est émis.

Corps : `{ "username": "bob", "role": "contributor" }` (les deux obligatoires). Réponse 204.

Erreurs : 400 `invalid role: …`, 400 `no such user`, 400 `the owner is already a collaborator`, 404 `repository`, 409 si l'utilisateur·rice est déjà collaborateur·rice.

```bash
curl -s -X POST "$BASE/api/repositories/$REPO_ID/collaborators" \
  -H "Authorization: Bearer $JWT" -H 'Content-Type: application/json' \
  -d '{"username":"bob","role":"contributor"}'
```

### `PATCH /api/repositories/{repository_id}/collaborators/{username}`

Change le rôle d'un·e collaborateur·rice. Corps : `{ "role": "maintainer" }`. Réponse 204.

Erreurs : 400 `invalid role: …`, 400 `no such user`, 400 `the owner is already a collaborator`, 404 `repository`, 404 `collaborator` (cet·te utilisateur·rice n'est pas collaborateur·rice). Une notification et un webhook `collaborator_role_changed` partent si le rôle change.

### `DELETE /api/repositories/{repository_id}/collaborators/{username}`

Retire un·e collaborateur·rice. Réponse 204, y compris si l'utilisateur·rice n'était pas collaborateur·rice. Erreurs : 400 `no such user`, 404 `repository`. Un·e collaborateur·rice retiré·e reçoit une notification et un webhook `collaborator_removed` est émis.

## Résolution de chemin

### `GET /api/resolve/{*path}`

Transforme un chemin (`alice/blog`, `acme/backend/api`, `acme/backend`) en identifiant. Rôle minimal : Lecteur·rice sur la cible. Voir [Chemins de dépôt](/docs/api/introduction) pour la règle de résolution.

Réponse 200, selon le type de la cible :

```json
{ "type": "personalRepository", "repositoryId": "3c1f…", "path": ["alice", "blog"] }
```

```json
{ "type": "groupRepository", "repositoryId": "3c1f…", "chain": [ { "id": "7d2a…", "name": "acme" }, { "id": "81b0…", "name": "backend" } ], "path": ["acme", "backend", "api"] }
```

```json
{ "type": "group", "groupId": "81b0…", "chain": [ { "id": "7d2a…", "name": "acme" }, { "id": "81b0…", "name": "backend" } ], "role": "maintainer" }
```

`chain` liste les groupes depuis la racine. Pour un groupe, `role` est votre rôle effectif, héritage compris. Pour un dépôt, `path` est son adresse actuelle : elle diffère du chemin demandé quand celui-ci est l'ancienne adresse d'un dépôt renommé ou transféré, et `chain` décrit alors son groupe actuel.

Erreur : 404 `path` pour un chemin vide, inconnu, ou que vous n'avez pas le droit de voir (la réponse est la même).

## Groupes

Un groupe rassemble des dépôts et des sous-groupes, et distribue des rôles à ses membres. Les droits d'un groupe s'appliquent aussi à tous ses descendants.

Le corps d'un groupe renvoyé par l'API a cette forme :

```json
{ "id": "81b0…", "parentGroupId": "7d2a…", "name": "backend", "description": "", "createdAt": "2026-03-01T10:00:00Z" }
```

`parentGroupId` vaut `null` pour un groupe racine.

### `POST /api/groups`

Crée un groupe racine. Tout·e utilisateur·rice connecté·e peut le faire ; il en devient Mainteneur·euse.

Corps : `{ "name": "acme", "description": "Notre équipe" }` (`name` obligatoire, `description` facultative). Réponse 200 : le groupe.

Erreurs : 400 nom invalide (1 à 100 lettres, chiffres, `-` et `_`), 400 `the description of a group is 2000 characters at most`, 409 `'acme' is already taken by a user account`, 409 `a group named 'acme' already exists here`.

### `POST /api/groups/{id}/subgroups`

Crée un sous-groupe. Rôle minimal : Mainteneur·euse du groupe parent (ou d'un de ses ancêtres). Corps et réponse : comme `POST /api/groups`. Erreurs : 400 nom ou description invalide, 400 `groups are nested 20 levels deep at most`, 404 `group`, 409 `a group named '…' already exists here`.

### `GET /api/groups/writable`

Liste les groupes où vous pouvez créer des dépôts et des sous-groupes : ceux où vous êtes Mainteneur·euse direct, avec tous leurs descendants.

Réponse 200 : `[ { "id": "81b0…", "path": "acme/backend" } ]`.

### `GET /api/groups/member`

Liste les groupes dont vous êtes membre, quel que soit le rôle, avec leurs descendants.

Réponse 200 : `[ { "id": "81b0…", "path": "acme/backend", "role": "maintainer" } ]`. `role` est le rôle effectif, héritage compris.

### `DELETE /api/groups/{id}`

Supprime un groupe vide. Rôle minimal : Mainteneur·euse. Réponse 204. Erreurs : 404 `group`, 409 `this group still has at least one subgroup — remove it first`, 409 `this group still has at least one repository — remove it first`.

### `GET /api/groups/{id}/children`

Liste les sous-groupes directs. Rôle minimal : Lecteur·rice. Réponse 200 : un tableau de groupes. Erreur : 404 `group`.

### `GET /api/groups/{id}/repositories`

Liste les dépôts directs du groupe. Rôle minimal : Lecteur·rice.

Réponse 200 : un tableau de dépôts. `owner` est le·la créateur·rice du dépôt et `role` votre rôle dans le groupe. Erreur : 404 `group`.

### `GET /api/groups/{id}/members`

Liste les membres directs du groupe (pas ceux des groupes parents). Rôle minimal : Lecteur·rice.

Réponse 200 : `[ { "userId": "…", "username": "bob", "role": "reader", "createdAt": "2026-03-01T10:00:00Z" } ]`. Erreur : 404 `group`.

### `POST /api/groups/{id}/members`

Ajoute un membre. Rôle minimal : Mainteneur·euse.

Corps : `{ "username": "bob", "role": "reader" }`, avec `role` parmi `reader`, `contributor`, `maintainer`. Réponse 200, corps vide. Erreurs : 400 `invalid role: …`, 400 `no such user`, 404 `group`, 409 `already a member of this group`.

### `PATCH /api/groups/{id}/members/{username}`

Change le rôle d'un membre. Rôle minimal : Mainteneur·euse. Corps : `{ "role": "contributor" }`. Réponse 200, corps vide.

Erreurs : 400 `invalid role: …`, 400 `no such user`, 400 `cannot remove the last maintainer of this group hierarchy` (rétrograder le·la dernier·ère Mainteneur·euse de la hiérarchie est refusé), 404 `group`, 404 `group member` (la personne n'est pas membre de ce groupe).

### `DELETE /api/groups/{id}/members/{username}`

Retire un membre. Rôle minimal : Mainteneur·euse. Réponse 200, corps vide. Erreurs : 400 `no such user`, 400 `cannot remove the last maintainer of this group hierarchy`, 404 `group`.

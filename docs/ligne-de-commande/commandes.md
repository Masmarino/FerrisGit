# Commandes

Chaque commande a une aide complète, avec des exemples : `fgit mr create --help`. Cette page en donne la vue d'ensemble.

Quatre options marchent partout :

| Option | Effet |
|---|---|
| `--repo`, `-R` | Le dépôt visé : `hôte/propriétaire/nom` ou `propriétaire/nom`. Voir [Quel dépôt, quelle instance](/docs/ligne-de-commande/presentation#quel-dépôt-quelle-instance). |
| `--json` | Le résultat en JSON. Voir [les champs](/docs/ligne-de-commande/scripts-et-agents#les-champs-json). |
| `--jq` | Filtre le résultat avec une expression jq. |
| `--yes`, `-y` | Confirme ce qui ne se défait pas. |

Un identifiant de demande de fusion ou de pipeline peut s'abréger : quatre caractères au moins, tant qu'un seul correspond dans le dépôt.

## `auth`

| Commande | Effet |
|---|---|
| `fgit auth login` | Se connecte. `fgit login` est un raccourci. |
| `fgit auth logout` | Oublie un jeton sur cette machine. `fgit logout` est un raccourci. |
| `fgit auth status` | Montre les instances connectées et si leurs jetons marchent encore. |
| `fgit auth token` | Affiche le jeton d'une instance. |
| `fgit auth setup-git` | Fait de `fgit` l'aide d'authentification de Git pour les instances connectées. |

## `repo`

| Commande | Effet |
|---|---|
| `fgit repo list` | Les dépôts que vous voyez. `--starred` pour vos favoris. |
| `fgit repo view [dépôt]` | Un dépôt. |
| `fgit repo create <nom>` | Crée un dépôt, privé sauf avec `--public`. `--group acme/equipe` le crée dans un groupe. |
| `fgit repo clone <dépôt> [dossier]` | Clone un dépôt et le configure pour que Git demande ses identifiants à `fgit`. |

## `issue`

| Commande | Effet |
|---|---|
| `fgit issue list` | Les tickets. `--state open\|closed\|all` (`open` par défaut : tous les statuts sauf `done`), `--label`, `--assignee`, `--kind`, `--parent <n>`. |
| `fgit issue view <n>` | Un ticket. `--comments` ajoute ses commentaires. |
| `fgit issue create` | Ouvre un ticket : `--title`, `--body` ou `--body-file`, `--kind <type>` (celui par défaut du dépôt sinon), `--parent <n>`, `--field NOM=VALEUR` (répétable). |
| `fgit issue edit <n>` | Change `--title`, `--body`, `--kind`, `--parent`, `--field NOM=VALEUR` (`NOM=` vide le champ) ou `--status todo\|in_progress\|in_review\|done`. Le reste ne bouge pas. |
| `fgit issue comment <n>` | Commente, avec `--body` ou `--body-file`. |
| `fgit issue close <n>` | Ferme (statut `done`). |
| `fgit issue reopen <n>` | Rouvre (statut `todo`). |
| `fgit issue assign <n> <utilisateur>` | Assigne. `--unassign` retire l'assignation. |
| `fgit issue labels <n>` | `--add` et `--remove`, répétables, par nom. |
| `fgit issue types` | Les types du dépôt, avec leur clé et leurs champs. Ils se gèrent dans l'interface ou par l'API. |
| `fgit issue parent <n> <parent>` | Place le ticket sous un epic, ou la sous-tâche sous un ticket. `--clear` l'en retire. |
| `fgit issue milestone <n> <titre>` | Pose un jalon. `--clear` le retire. |

`--body-file -` lit le texte sur l'entrée standard.

## `mr`

Sans identifiant, ces commandes prennent la demande ouverte de la branche courante.

| Commande | Effet |
|---|---|
| `fgit mr list` | Les demandes. `--state open\|merged\|closed\|all`, `open` par défaut. |
| `fgit mr view [id]` | Une demande. `--comments` ajoute ses commentaires. |
| `fgit mr create` | Ouvre une demande depuis la branche courante : `--title`, `--body`, `--target` (la branche par défaut sinon), `--source`. La branche doit être sur le serveur : `--push` l'y envoie d'abord. |
| `fgit mr checkout <id>` | Récupère la branche d'une demande et s'y place. |
| `fgit mr diff [id]` | Les changements. |
| `fgit mr comment [id]` | Commente, avec `--body` ou `--body-file`. |
| `fgit mr review [id]` | `--approve` ou `--request-changes`. Une relecture ne porte pas de texte : `--body` s'ajoute d'abord en commentaire. |
| `fgit mr merge [id]` | Fusionne. `--method merge\|squash\|rebase`, la méthode du dépôt sinon. Demande `--yes` sans terminal. |
| `fgit mr close [id]` | Ferme sans fusionner. Demande `--yes` sans terminal. |

## `pipeline`

| Commande | Effet |
|---|---|
| `fgit pipeline list` | Les pipelines, du plus récent au plus ancien. `--limit`, 20 par défaut. |
| `fgit pipeline view [id]` | Une pipeline et ses jobs, la plus récente sans identifiant. `--mr` prend celle d'une demande. `--watch` attend la fin. |
| `fgit pipeline logs [id]` | Les journaux des jobs. `--job` pour un seul, `--mr` pour une demande, `--follow` pour les suivre jusqu'à la fin. |
| `fgit pipeline rerun [id]` | Relance une pipeline terminée et affiche l'identifiant de la nouvelle. `--job` ne relance que ce job échoué et ceux qui l'attendaient, `--mr` prend la pipeline d'une demande. |
| `fgit pipeline run [workflow]` | Lance une pipeline à la main sur la branche courante, ou sur `--ref`, `--branch` ou `--tag` : celle du fichier principal, ou du [workflow](/docs/ci-cd/workflows) nommé. `-f CLÉ=VALEUR` (ou `--field`, `--var`), répétable, donne une entrée du workflow, ou une variable pour ses jobs s'il n'en déclare pas. `--watch` attend la fin. |
| `fgit pipeline play [id] --job <nom>` | Lance un job qui attend d'être lancé à la main. `--mr` prend la pipeline d'une demande. |
| `fgit pipeline artifacts [id] --job <nom>` | Télécharge les [artefacts](/docs/ci-cd/artefacts) d'un job dans `<nom>-artifacts.tar.gz`. `--output` choisit le fichier, `-o -` écrit sur la sortie standard ; `--clobber` remplace un fichier existant ; `--mr` prend la pipeline d'une demande. |
| `fgit pipeline reports [id]` | Liste les [rapports](/docs/ci-cd/rapports) joints à la pipeline. `--download <rapport>` en télécharge un, désigné par son identifiant ou par `<format>/<nom>` ; `--output` choisit le fichier, `-o -` écrit sur la sortie standard ; `--clobber` remplace un fichier existant ; `--mr` prend la pipeline d'une demande. |
| `fgit pipeline cancel <id>` | Annule une pipeline. Demande `--yes` sans terminal. |

Avec `--watch` et `--follow`, le code de sortie est 1 si la pipeline ne réussit pas : un script peut s'arrêter là. Le suivi interroge le serveur toutes les 3 secondes, comme l'interface web.

## `workflow`

| Commande | Effet |
|---|---|
| `fgit workflow list` | Le fichier principal et les [workflows](/docs/ci-cd/workflows) de la branche par défaut, ou de `--ref` : leur clé (`-` pour le fichier principal), leur nom, ce qui les lance et leurs entrées, ou pourquoi le fichier est invalide. |

```bash
fgit workflow list --ref main
fgit pipeline run release --ref main -f version=1.4.0 -f dry_run=false
```

## `schedule`

Les [planifications](/docs/ci-cd/premiers-pas#planifier-une-pipeline) du dépôt, qui demandent le rôle Mainteneur·euse. Une planification se désigne par son identifiant ou un début unique de celui-ci, d'au moins 4 caractères.

| Commande | Effet |
|---|---|
| `fgit schedule list` | Les planifications : expression et fuseau, branche, prochaine exécution, et l'erreur de la dernière ou le statut de son pipeline. |
| `fgit schedule create` | Crée une planification, à votre nom : `--description`, `--cron`, `--timezone` (`UTC` par défaut), `--branch` (la branche courante par défaut), `--workflow` pour lancer un workflow plutôt que le fichier principal, `--var CLÉ=VALEUR` répétable, `--paused`. |
| `fgit schedule edit <id>` | Change ce que vous donnez, avec les mêmes options, et vous en rend propriétaire. `--var` remplace toutes les variables, `--clear-vars` les retire. `--pause` et `--resume` l'arrêtent et la reprennent. `--workflow` change le workflow lancé, `--main-file` revient au fichier principal. |
| `fgit schedule run <id>` | Lance son pipeline tout de suite, avec vos droits. `--watch` attend la fin. |
| `fgit schedule delete <id>` | Supprime la planification ; ses pipelines restent. Demande `--yes` sans terminal. |

```bash
fgit schedule create --description "Tests de la nuit" --cron "30 2 * * *" --timezone Europe/Paris --branch main
```

## `mirror`

Les [miroirs](/docs/utilisation/miroirs) du dépôt, qui demandent le rôle Mainteneur·euse. Un miroir se désigne par son identifiant ou un début unique de celui-ci, d'au moins 4 caractères. Le mot de passe se lit sur l'entrée standard (`--password-stdin`), jamais en argument.

| Commande | Effet |
|---|---|
| `fgit mirror list` | Les miroirs : adresse, motifs suivis, « releases only » ou « every push », et l'état (dernier envoi réussi, erreur ou pause). |
| `fgit mirror create <url>` | Crée un miroir : `-u`/`--username`, `--password-stdin`, `-b`/`--branch` et `-t`/`--tag` répétables, `--releases-only`, `--force` pour écraser le distant, `--paused`. |
| `fgit mirror edit <id>` | Change ce que vous donnez : `--url`, `-u`, `--password-stdin`, `--clear-password`, `--branch` et `--tag` (qui remplacent la liste), `--releases-only` / `--every-push`, `--force` / `--no-force`, `--pause` / `--resume`. Changer `--url` demande de redonner le mot de passe. |
| `fgit mirror sync <id>` | Pousse tout de suite et attend le résultat ; sort en erreur si l'envoi échoue. |
| `fgit mirror delete <id>` | Supprime le miroir ; ce qu'il a poussé reste sur le distant. Demande `--yes` sans terminal. |

```bash
printf '%s' "$GITHUB_TOKEN" | fgit mirror create https://github.com/team/app.git -u release-bot --password-stdin -b main -t 'v*' --releases-only
```

## `release`

| Commande | Effet |
|---|---|
| `fgit release list` | Les releases. |
| `fgit release view <tag>` | Une release et ses fichiers. |
| `fgit release create <tag>` | Crée une release : `--title`, `--notes` ou `--notes-file`, `--target` (une branche ou un commit complet, la branche par défaut sinon), `--draft`, `--prerelease`, `--asset`. |
| `fgit release upload <tag> <fichiers…>` | Joint des fichiers, 100 Mio au plus chacun. |
| `fgit release download <tag>` | Télécharge les fichiers. `--asset` pour certains, `--dir` pour le dossier, `--clobber` pour remplacer ceux qui existent. |

## `variable` et `secret`

Ce sont les [variables de CI](/docs/ci-cd/variables-et-secrets) d'un dépôt, qui demandent le rôle Mainteneur·euse. Un secret est une variable dont la valeur est masquée dans les journaux. Le serveur ne renvoie jamais les valeurs.

Un nom ne sert qu'une fois dans un dépôt, et chaque commande ne touche que les siens : `secret set` sur une variable simple, ou `variable set` sur un secret, répond le code 5 et ne change rien. Pour passer de l'un à l'autre, supprimez d'abord. `secret delete` ne peut pas non plus supprimer une variable simple par erreur.

| Commande | Effet |
|---|---|
| `fgit variable list` | Les noms, et pour chacun si seules les branches protégées le reçoivent. |
| `fgit variable set <clé>` | Crée ou remplace. La valeur vient de `--value`, de `--value-file` ou de l'entrée standard. `--protected` la réserve aux [branches protégées](/docs/ci-cd/variables-et-secrets#variables-protégées), `--unprotected` la donne à toutes. Sans l'un ni l'autre, une nouvelle est protégée et une existante garde son réglage. |
| `fgit variable delete <clé>` | Supprime. Demande `--yes` sans terminal. |

`fgit secret` prend les mêmes sous-commandes. Une valeur de secret ne peut pas être vide, puisqu'elle ne pourrait pas être masquée. Préférez l'entrée standard : une ligne de commande reste dans l'historique du shell.

```bash
printf %s "$JETON_DE_DEPLOIEMENT" | fgit secret set DEPLOY_TOKEN
```

## `api`

Une requête authentifiée vers n'importe quelle route de l'[API REST](/docs/api/introduction), pour ce que les commandes ne couvrent pas. Le chemin part de `/api`.

```bash
fgit api /auth/me --jq .username
fgit api "/repositories/$ID/labels" -f name=bug -f color=#d73a4a
fgit api "/merge-requests/$ID" -X PATCH --input corps.json
fgit api "/repositories/$ID/issues/1/assign" -F assigneeId=null
```

`-f` donne un champ texte, `-F` un champ JSON (`true`, `12`, `null`, `["a"]`), `--input` envoie un fichier tel quel. La méthode est `GET`, ou `POST` avec un corps, sauf si `-X` en dit une autre.

Seul un chemin est accepté, pas une adresse complète, pour que le jeton reste sur l'instance prévue. Les limites sont celles du jeton : voir [les portées](/docs/api/authentification#portées).

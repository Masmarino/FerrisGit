# Runners Docker

Un runner est le programme `ferrisgit-runner`. Il interroge le serveur FerrisGit, prend un job disponible, clone le dépôt, lance le script dans un conteneur Docker et renvoie les journaux et le résultat. Il sert quand le moteur d'exécution de l'instance (**Administration > Réglages > Exécution**) est **Docker / runners**, ou **Kubernetes et runners** : dans ce cas, il ne prend que les jobs qui déclarent des `tags`, et les autres [tournent dans le cluster](/docs/ci-cd/kubernetes#kubernetes-et-runners-à-la-fois).

> **Note** : pour exécuter des jobs directement sur un Mac ou une machine Windows, sans conteneur, voir [Runners sur la machine](/docs/ci-cd/runners-machine).

## Ce que fait un runner, pas à pas

1. Toutes les `FERRISGIT_POLL_INTERVAL_SECS` secondes (5 par défaut), il demande un job au serveur. S'il n'y en a pas, il attend et recommence.
2. Il clone le dépôt dans `<FERRISGIT_WORKDIR_ROOT>/<identifiant du job>` avec `git clone`, puis `git checkout` sur le commit de la pipeline. Le clonage utilise son propre jeton, en lecture seule.
3. Il supprime le dossier `.git` du clone, pour que le jeton qui s'y trouve ne soit pas lisible par le script.
4. Si un·e administrateur·rice a activé Docker dans les jobs, il démarre le démon Docker du job (voir [Docker dans les jobs](#docker-dans-les-jobs)) et attend qu'il réponde, deux minutes au plus.
5. Il lance `docker run --rm -v <dossier>:/workspace -w /workspace` avec une option `-e` par variable, l'image du job, puis `sh -c "<script>"`.
6. Il envoie chaque ligne de sortie (standard et erreur) au serveur dès qu'elle est produite. Il supprime le démon du job, s'il en a un, puis envoie le résultat : réussi si le conteneur sort avec le code 0, échoué sinon.
7. Il supprime le dossier de travail et passe au job suivant.

Un runner traite **un seul job à la fois**. Pour exécuter des jobs en parallèle, lancez plusieurs runners.

Le script se lance donc dans `/workspace`, où se trouve le dépôt au commit voulu (sans `.git`). Le conteneur du job n'a ni accès au socket Docker de l'hôte, ni mode privilégié : il n'utilise jamais le démon de l'hôte.

## Docker dans les jobs

Quand un·e administrateur·rice active **Donner Docker à chaque job** (**Administration > Réglages > Exécution**, carte **Docker dans les jobs**), le runner donne à chaque job un démon Docker à lui : un conteneur `docker:dind` **privilégié**, nommé `ferrisgit-job-<identifiant du job>-docker`, et un volume du même nom partagé avec le job. Le démon écoute sur une socket dans ce volume, jamais sur le réseau, et y copie son client avec les extensions buildx et compose. Le job reçoit `DOCKER_HOST` et `DOCKER_CONFIG`, et trouve `docker` en fin de `PATH` : `docker build`, `docker run`, `docker push` et `docker compose` fonctionnent quelle que soit l'image du job. À la fin du job, le runner supprime le conteneur, ses images et le volume : rien n'est gardé d'un job à l'autre.

Le démon de la machine du runner doit accepter les conteneurs privilégiés. Un conteneur privilégié a la main sur cette machine : n'activez ce réglage que si vous faites confiance à toutes les personnes qui peuvent modifier un fichier de pipeline. Un runner antérieur à ce réglage l'ignore, et ses jobs tournent sans Docker.

Les volumes que le job monte dans un `docker run` sont ceux du démon du job, pas les siens : pour donner des fichiers à un conteneur, construisez une image avec eux, ou copiez-les avec `docker cp`.

## Prérequis

Sur la machine du runner :

- `git` et la commande `docker`, avec un démon Docker auquel l'utilisateur·rice qui lance le runner a accès ;
- un accès réseau au serveur FerrisGit et aux registres d'images utilisés par vos jobs ;
- un compilateur Rust, seulement pour construire le binaire depuis les sources (voir plus bas).

## Obtenir le binaire

À partir de la version 0.2.0, chaque [release de FerrisGit](https://github.com/Masmarino/FerrisGit/releases) joint le runner pour Linux, macOS et Windows, en x86_64 et en ARM : `ferrisgit-runner-<cible>.tar.gz`, ou `.zip` pour Windows, avec leurs empreintes dans `ferrisgit-runner-checksums.txt`. Prenez celui de la version de votre serveur. Par exemple, sur un Mac récent :

```bash
base=https://github.com/Masmarino/FerrisGit/releases/latest/download
curl -fsSLO "$base/ferrisgit-runner-aarch64-apple-darwin.tar.gz"
curl -fsSL "$base/ferrisgit-runner-checksums.txt" | grep aarch64-apple-darwin | shasum -a 256 -c && tar xzf ferrisgit-runner-aarch64-apple-darwin.tar.gz
```

La dernière ligne n'extrait l'archive que si son empreinte est la bonne. Sous Linux, remplacez `shasum -a 256` par `sha256sum`.

Les cibles sont `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc` et `aarch64-pc-windows-msvc`. FerrisGit ne publie pas d'image de conteneur du runner.

Vous pouvez aussi le construire depuis les sources :

```bash
cargo build --release -p ferrisgit-runner
```

Le binaire est `target/release/ferrisgit-runner`. Copiez-le sur la machine du runner.

## À qui sert un runner

Chaque runner a une portée, choisie quand on l'enregistre et qui ne change plus :

| Portée | Dépôts servis | Qui le gère | Où |
|---|---|---|---|
| **Instance** | tous, sauf ceux qui refusent les runners de l'instance | un·e administrateur·rice | **Runners** dans le menu principal |
| **Groupe** | ceux du groupe et de ses sous-groupes | un·e Mainteneur·euse du groupe | page du groupe, bouton **Runners** |
| **Dépôt** | ce dépôt seulement | un·e Mainteneur·euse du dépôt | **Réglages** du dépôt, section **Runners** |
| **Compte sur la machine** | ses dépôts personnels, pas ceux de ses groupes | la personne elle-même | **Mon compte**, section **Runners** |

Un runner ne reçoit que les jobs des dépôts qu'il sert, avec leurs variables CI, et son jeton ne clone que ces dépôts. Une portée autre que l'instance a 50 runners au plus.

Le runner d'un dépôt reste attaché à ce dépôt quand on le renomme ou qu'on le transfère. Supprimer le dépôt, le groupe ou le compte supprime ses runners.

### Quel runner prend un job

Un job va d'abord au runner le plus proche : celui du dépôt, puis de son groupe, puis des groupes parents, puis du propriétaire (pour un dépôt personnel), et enfin celui de l'instance. Un runner plus éloigné laisse le job à un runner plus proche si celui-ci a appelé le serveur dans les 30 dernières secondes, n'exécute rien et porte les étiquettes demandées. Sinon il le prend : un runner éteint ou occupé ne bloque personne.

### Refuser les runners de l'instance

Dans **Réglages > Runners** d'un dépôt, **Refuser les runners de l'instance** réserve ses jobs aux runners du dépôt, de ses groupes ou de son propriétaire. Il ne concerne pas les jobs sans `tags` que l'instance [lance sur Kubernetes](/docs/ci-cd/kubernetes#kubernetes-et-runners-à-la-fois). Les runners de l'instance ne peuvent alors plus le cloner non plus. Sans aucun runner plus proche, les jobs restent **En attente**.

## Enregistrer le runner

Chaque runner a son propre jeton, lié à sa portée.

### Depuis l'interface

Ouvrez la page de la portée voulue (voir le tableau ci-dessus). Pour l'instance, l'entrée **Runners** du menu n'apparaît pas si le moteur est **Kubernetes** seul. Ensuite :

1. Cliquez sur **Enregistrer un runner**.
2. Saisissez le **Nom du runner** (obligatoire, par exemple `vps-1`) et, si besoin, des **Tags** (Entrée ou virgule pour en ajouter).
3. Cliquez sur **Enregistrer**. L'interface affiche « Jeton du runner *nom* » : copiez-le tout de suite, il ne sera plus jamais affiché. Le jeton est de la forme `fgr_` suivi de 64 caractères hexadécimaux.

### Par l'API, avec un jeton d'enregistrement

Un jeton d'enregistrement laisse des machines s'enregistrer elles-mêmes. Chaque portée a le sien, et un runner ainsi enregistré prend la portée du jeton.

Celui d'un dépôt, d'un groupe ou d'un·e utilisateur·rice se génère sur la même page que ses runners, carte **Jeton d'enregistrement** : il commence par `fgrt_` et n'est affiché qu'une fois. Celui de l'instance se règle dans **Administration > Réglages > Exécution**, carte **Runners Docker** : saisissez un jeton, ou cliquez sur **Générer un jeton** pour en obtenir un aléatoire, affiché une seule fois (voir [Réglages de l'instance](/docs/administration/reglages)). Le même réglage existe dans l'API (champ `runnerRegistrationToken` de `PUT /api/admin/settings`, voir [API d'administration](/docs/api/administration)). Le serveur ne stocke que l'empreinte du jeton. Ensuite :

```bash
curl -X POST https://ferrisgit.example.com/api/runner/register \
  -H "Content-Type: application/json" \
  -d '{"registration_token": "<jeton d'\''enregistrement>", "name": "vps-2", "tags": ["docker", "linux"]}'
```

La réponse JSON contient `id`, `name`, `tags` et `token`, le jeton du runner. Un jeton inconnu, remplacé ou supprimé donne `401` avec « invalid registration token ». Remplacer ou supprimer un jeton d'enregistrement ne touche pas aux runners déjà enregistrés. Notez que `registration_token` est en `snake_case` dans cette requête, alors que la réponse est en `camelCase`.

> **Note** : le binaire `ferrisgit-runner` ne s'enregistre pas lui-même. Il lui faut un jeton de runner déjà obtenu par l'une des deux voies ci-dessus.

## Configurer et lancer

Le runner se configure uniquement par variables d'environnement.

| Variable | Obligatoire | Défaut | Rôle |
|---|---|---|---|
| `FERRISGIT_SERVER_URL` | oui | aucun | Adresse de base du serveur, par exemple `https://ferrisgit.example.com`, sans `/` final. |
| `FERRISGIT_RUNNER_TOKEN` | oui | aucun | Le jeton du runner (`fgr_…`). |
| `FERRISGIT_RUNNER_TAGS` | non | vide | Liste séparée par des virgules, lue et affichée au démarrage. Voir ci-dessous : elle ne change pas les jobs reçus. |
| `FERRISGIT_POLL_INTERVAL_SECS` | non | `5` | Secondes d'attente entre deux demandes de job. Une valeur qui n'est pas un entier positif ou nul est ignorée et remplacée par `5`. |
| `FERRISGIT_WORKDIR_ROOT` | non | `/tmp/ferrisgit-runner` | Dossier où sont clonés les dépôts, un sous-dossier par job. Celui par défaut est fermé aux autres utilisateur·rices de la machine ; si vous en choisissez un autre, faites-le aussi. |
| `FERRISGIT_JOB_TIMEOUT_MINUTES` | non | `360` | Durée maximale d'un job, une semaine (10 080) au plus. Au-delà, il est arrêté et échoue. |
| `FERRISGIT_JOB_MEMORY` | non | aucune limite | Mémoire de chaque conteneur de job, comme `docker run --memory` : `512m`, `4g`. |
| `FERRISGIT_JOB_CPUS` | non | aucune limite | Processeurs de chaque conteneur de job, comme `docker run --cpus` : `2`, `1.5`. |

Si `FERRISGIT_SERVER_URL` ou `FERRISGIT_RUNNER_TOKEN` manque, le runner s'arrête au démarrage avec « FERRISGIT_SERVER_URL must be set » ou « FERRISGIT_RUNNER_TOKEN must be set ».

```bash
FERRISGIT_SERVER_URL=https://ferrisgit.example.com \
FERRISGIT_RUNNER_TOKEN=fgr_... \
FERRISGIT_POLL_INTERVAL_SECS=5 \
FERRISGIT_WORKDIR_ROOT=/var/lib/ferrisgit-runner \
./ferrisgit-runner
```

Un conteneur de job a aussi 8 192 processus au plus.

Les journaux du runner sortent sur la sortie standard (format `tracing` : démarrage avec les étiquettes et l'intervalle, « claimed job », « job finished », erreurs). Le niveau n'est pas réglable : il n'y a pas de variable de filtrage.

### Étiquettes

Les étiquettes (tags) qui comptent sont celles que le serveur garde pour le runner, données à l'enregistrement dans l'interface ou dans le champ `tags` de l'API. `FERRISGIT_RUNNER_TAGS` est envoyée au serveur mais le serveur ne s'en sert pas. Pour changer les étiquettes d'un runner, utilisez l'icône crayon de sa ligne, ou [l'API](/docs/api/ci-cd) : il n'y a rien à refaire sur la machine. Les nouvelles étiquettes comptent dès la prochaine demande de job ; le job en cours continue.

Un job qui déclare `tags:` n'est donné qu'à un runner qui porte toutes ces étiquettes ; un job sans `tags` peut aller sur n'importe quel runner qui sert son dépôt. Un runner sans étiquette ne prend donc que des jobs sans `tags`. Quand l'instance utilise [Kubernetes et des runners](/docs/ci-cd/kubernetes#kubernetes-et-runners-à-la-fois), les jobs sans `tags` vont au cluster : donnez au moins une étiquette à chaque runner. Voir [la référence](/docs/ci-cd/reference-yaml#tags).

## L'installer comme service

Le runner est un processus qui tourne en continu. FerrisGit ne fournit pas de fichier de service : voici un exemple `systemd` à adapter (utilisateur·rice membre du groupe `docker`, jeton dans un fichier lisible par lui seul).

```ini
[Unit]
Description=FerrisGit runner
After=network-online.target docker.service
Wants=network-online.target

[Service]
User=ferrisgit-runner
EnvironmentFile=/etc/ferrisgit-runner.env
ExecStart=/usr/local/bin/ferrisgit-runner
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
```

Le fichier `/etc/ferrisgit-runner.env` contient les lignes `FERRISGIT_SERVER_URL=...`, `FERRISGIT_RUNNER_TOKEN=...` et les autres variables.

> **Note** : lancer le runner dans un conteneur n'est pas un cas prévu. Il commande Docker en créant des conteneurs frères avec `-v <dossier>:/workspace` : le dossier de travail doit donc exister, avec le même chemin, côté démon Docker. Si vous le faites malgré tout, il faut au minimum `git` et la commande `docker` dans l'image, l'accès au socket du démon, et `FERRISGIT_WORKDIR_ROOT` monté au même chemin dans le conteneur et sur l'hôte.

## Sécurité

- **Le jeton d'un runner est très puissant.** Il n'expire jamais et donne accès en lecture à tous les dépôts que le runner sert (c'est ainsi qu'il clone) : pour un runner de l'instance, tous ceux qui ne le refusent pas. Il permet aussi de prendre leurs jobs et de recevoir en clair leurs variables CI. Il ne permet pas de pousser. Traitez-le comme un mot de passe, et préférez la portée la plus étroite qui convient.
- Un job s'exécute dans un conteneur sur la machine du runner, avec les droits que Docker lui donne : toute personne qui peut modifier un fichier de pipeline y exécute du code. N'enregistrez pas de runner sur une machine qui héberge autre chose de sensible. Avec Docker dans les jobs, le démon du job est privilégié : un job peut alors prendre la main sur la machine.
- Les valeurs des variables arrivent au conteneur par des options `-e` de `docker run` : elles sont visibles, le temps du job, dans la liste des processus de la machine du runner et dans `docker inspect`.
- Le dossier `.git` est retiré du clone avant le lancement du conteneur, et le jeton du runner est masqué (`***`) dans les journaux.
- Pour révoquer un runner, utilisez l'icône corbeille de sa ligne, ou [l'API](/docs/api/ci-cd). Son jeton cesse de fonctionner immédiatement et ses jobs en cours repassent à **En attente**.

## Supervision

La page **Runners** (menu principal, pour les administrateur·rices) liste les runners de toutes les portées, avec la leur (« Instance », « Dépôt alice/blog »…), leurs étiquettes (ou « Aucun tag ») et un résumé du type « 2 runners · 1 en ligne ». Un·e administrateur·rice peut y changer le nom et les étiquettes de n'importe lequel, ou le révoquer. Un dépôt, un groupe et un compte ont la même liste, limitée à leurs propres runners. Chaque ligne indique un état :

| État | Signification |
|---|---|
| **En ligne** | Le dernier signal date de moins de 2 minutes. |
| **Hors ligne** | Le dernier signal date de plus de 2 minutes. |
| **Jamais connecté** | Le runner est enregistré mais n'a encore jamais contacté le serveur. |

Le « signal » est mis à jour à chaque requête authentifiée du runner : sa demande de job (toutes les 5 secondes par défaut), l'envoi de journaux et les clonages de dépôt.

> **Note** : l'entrée **Runners** du menu n'apparaît pas si le moteur est **Kubernetes** seul. Les routes de cette page sont réservées aux administrateur·rices ; un compte non administrateur·rice qui ouvre la page voit « Impossible de charger les runners. »

## Cas particuliers

- **Annulation** : annuler une pipeline marque ses jobs comme annulés, mais le runner n'est pas prévenu. Un conteneur déjà lancé continue jusqu'au bout et son résultat est ignoré.
- **Runner arrêté en plein job** : le serveur n'a pas de délai d'abandon. Le job reste **En cours** tant que vous n'annulez pas la pipeline ou ne révoquez pas le runner.
- **Dossiers de travail** : le runner supprime le dossier du job à la fin. S'il n'y arrive pas après plusieurs essais, il écrit `failed to remove the job's folder` dans le journal du job et une erreur dans le sien. Surveillez `FERRISGIT_WORKDIR_ROOT`.
- **Panne du serveur** : quand le serveur est injoignable, le runner journalise « failed to claim job » et réessaie à l'intervalle normal.

Si quelque chose ne marche pas, voir [Dépannage](/docs/ci-cd/depannage).

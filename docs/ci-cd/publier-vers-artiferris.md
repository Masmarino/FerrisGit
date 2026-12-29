# Publier vers ArtiFerris

[ArtiFerris](https://github.com/Masmarino/ArtiFerris) est un registre npm et Docker auto-hébergé. Cette page montre comment une pipeline FerrisGit y publie un paquet npm ou une image de conteneur quand vous poussez un tag de version. Il n'y a rien à installer dans FerrisGit : un jeton d'ArtiFerris dans une variable CI et un job suffisent.

## Préparer ArtiFerris

1. Créez un dépôt de type **hosted**, au format npm ou Docker selon ce que vous publiez. Un dépôt ne contient qu'un format, et on ne peut pas publier dans un dépôt **proxy** ou **group**.
2. Avec un compte qui a le droit `write` sur ce dépôt, créez un jeton d'API : portée **Paquets** en **Écriture** (`packages:write`), et **Certains dépôts** limité à celui-là. Un compte réservé à la CI évite que le jeton dépende d'une personne.
3. Saisissez le mot de passe du compte au moment de créer le jeton : il dure alors 365 jours, contre 7 sans mot de passe.
4. Copiez le jeton : ArtiFerris ne l'affiche qu'une fois. Notez sa date d'expiration, car la publication échouera ensuite.

L'adresse à utiliser dépend du propriétaire du dépôt ArtiFerris :

| Dépôt | npm | Image |
|---|---|---|
| D'une organisation | `https://<hôte>/npm/<dépôt>/` | `<hôte>/<dépôt>/<image>:<version>` |
| D'un compte | `https://<hôte>/npm/u/<compte>/<dépôt>/` | `<hôte>/u/<compte>/<dépôt>/<image>:<version>` |

La page du dépôt dans ArtiFerris donne ces adresses toutes prêtes. Chaque organisation a son propre hôte, comme `acme.artiferris.example.com`.

## Préparer FerrisGit

Dans **Réglages > Variables CI/CD** du dépôt, ajoutez le jeton sous le nom `ARTIFERRIS_TOKEN` et laissez **Protéger** activé. Il est alors masqué dans les journaux et n'arrive qu'aux jobs d'une branche protégée ou d'un tag créé par un·e Mainteneur·euse : voir [Variables protégées](/docs/ci-cd/variables-et-secrets#variables-protégées).

L'adresse du registre n'est pas un secret : elle peut rester dans le fichier de pipeline, comme dans les exemples.

## Publier un paquet npm

Le job ne tourne que pour un tag qui commence par `v`. La version publiée est celle du tag : `v1.4.0` publie `1.4.0`, sans avoir à modifier `package.json` avant.

```yaml ferrisgit-ci
stages: [publish]

jobs:
  npm-package:
    stage: publish
    image: node:24
    rules:
      tags: ["v*"]
    variables:
      ARTIFERRIS_NPM: artiferris.example.com/npm/equipe-npm
    script:
      - npm ci
      - npm run build
      - npm version "$CI_COMMIT_TAG" --no-git-tag-version --allow-same-version
      - npm config set "//$ARTIFERRIS_NPM/:_authToken" '${ARTIFERRIS_TOKEN}'
      - npm publish --registry "https://$ARTIFERRIS_NPM/"
```

- Les guillemets simples autour de `${ARTIFERRIS_TOKEN}` sont voulus : npm garde ce texte tel quel et lit la variable lui-même, donc le jeton n'est écrit dans aucun fichier.
- Seule la publication va vers ArtiFerris. `npm ci` prend toujours les dépendances là où votre projet les prend.
- Retirez `npm run build` si votre paquet n'a rien à construire.
- Une version ne se publie qu'une fois : relancer la pipeline d'un tag déjà publié fait échouer le job. Créez un nouveau tag.
- Pour une préversion comme `v2.0.0-beta.1`, npm exige de nommer son canal : ajoutez `--tag beta` à `npm publish`.

## Publier une image

Construire une image demande un démon Docker : un·e administrateur·rice active **Donner Docker à chaque job** dans **Administration > Réglages > Exécution** (voir [Docker dans les jobs](/docs/ci-cd/runners-docker#docker-dans-les-jobs), et ce que cela implique pour la sécurité de la machine).

```yaml ferrisgit-ci
stages: [publish]

jobs:
  image:
    stage: publish
    image: docker:29-cli
    rules:
      tags: ["v*"]
    variables:
      ARTIFERRIS_HOST: artiferris.example.com
      IMAGE: artiferris.example.com/equipe-docker/application
    script:
      - VERSION="${CI_COMMIT_TAG#v}"
      - docker build --label "org.opencontainers.image.revision=$CI_COMMIT_SHA" --label "org.opencontainers.image.source=$CI_PROJECT_URL" -t "$IMAGE:$VERSION" -t "$IMAGE:latest" .
      - echo "$ARTIFERRIS_TOKEN" | docker login "$ARTIFERRIS_HOST" -u ferrisgit --password-stdin
      - docker push "$IMAGE:$VERSION"
      - docker push "$IMAGE:latest"
```

- ArtiFerris reconnaît le jeton seul : le nom donné à `docker login` ne compte pas, mais Docker en demande un.
- Les deux `--label` inscrivent dans l'image le commit et le dépôt dont elle vient. `docker inspect` les affiche.
- Contrairement à une version npm, un tag d'image peut être publié de nouveau : il désigne alors la nouvelle image.
- L'instance ArtiFerris doit être servie en HTTPS : Docker refuse un registre en HTTP, sauf sur `localhost`.

Pour publier une image à chaque push sur `main` plutôt qu'à chaque version, remplacez la règle par `branches: [main]` et la version par `"$CI_COMMIT_SHORT_SHA"`. Il faut que `main` soit une branche protégée, sinon le job ne reçoit pas `ARTIFERRIS_TOKEN`.

## Lancer la publication

Créez le tag avec un compte Mainteneur·euse, puis poussez-le :

```bash
git tag v1.4.0
git push origin v1.4.0
```

Le job apparaît dans la pipeline du tag. S'il réussit, la version est sur la page du dépôt dans ArtiFerris, qui en analyse les vulnérabilités.

## Si la publication échoue

| Message | Cause probable |
|---|---|
| npm : `401 Unauthorized` ; Docker : `password is empty` | Le job n'a pas reçu `ARTIFERRIS_TOKEN` : la variable est protégée et le tag a été créé par un·e Contributeur·rice, ou la branche n'est pas protégée. Pour npm, le jeton peut aussi être faux, expiré ou révoqué. |
| Docker : `unauthorized: invalid credentials` | Le jeton est faux, expiré ou révoqué. |
| npm : `403 Forbidden … insufficient permissions to publish` ; Docker : `access denied` | Le jeton ne permet que la lecture, ou son compte n'a pas le droit `write` sur le dépôt. |
| npm : `404 Not Found` ; Docker : `repository name not known to registry` | Le dépôt n'existe pas à cette adresse, il est de l'autre format, ou le jeton est limité à un autre dépôt. |
| `409 Conflict … this package version already exists` | Cette version est déjà publiée : créez un nouveau tag. |
| `EPRIVATE` | `package.json` contient `"private": true` : retirez cette ligne pour publier. |
| `You must specify a tag using --tag` | C'est une préversion : ajoutez `--tag beta`, par exemple, à `npm publish`. |

## Protéger le jeton

`ARTIFERRIS_TOKEN` est donné à tout le job, donc aussi aux scripts que `npm ci` ou `npm run build` exécutent pour vos dépendances. C'est pourquoi il faut le limiter à un seul dépôt et à la portée **Paquets**. S'il a pu fuir, révoquez-le dans ArtiFerris : il cesse aussitôt de fonctionner.

# Pages publiques

Les pages publiques permettent à quelqu'un qui n'a pas de compte de **lire** les dépôts publics de l'instance : parcourir le catalogue, le code, les commits et les releases, et télécharger les fichiers des releases. Tout est en lecture seule.

La fonctionnalité est active par défaut. Un·e administrateur·rice peut la couper, et décider séparément si les moteurs de recherche ont le droit d'indexer ces pages.

## Ce que voient les visiteur·euses

Les visiteur·euses sans session utilisent les mêmes adresses que les utilisateur·rices connecté·es. Une personne connectée qui ouvre ces adresses garde l'interface habituelle, sauf pour le catalogue (`/explore`), qui a la même présentation pour tout le monde.

| Adresse | Contenu |
|---|---|
| `/` et `/explore` | Le catalogue des dépôts publics : recherche par nom, chemin ou description (100 caractères au plus), tri **Populaires**, **Nom** ou **Récents**, 20 dépôts par page. Chaque carte montre le chemin, la description, le nombre d'étoiles et la date de création. |
| `/repositories/<chemin>` | L'**Aperçu** du dépôt : README, fichiers, langages, contributeur·rices avec leur nombre de commits, sélecteur de branche. |
| `/repositories/<chemin>/-/tree/<branche>/...` et `.../-/blob/<branche>/...` | Les dossiers et le contenu des fichiers. Un fichier binaire, ou de plus de 1 Mio, n'est pas affiché. |
| `/repositories/<chemin>/-/commits` | La liste des commits. |
| `/repositories/<chemin>/-/releases` et `.../-/releases/<tag>` | Les releases publiées, leurs notes, et le téléchargement de leurs fichiers joints. |

Le bouton **Se connecter** de l'en-tête ramène le·la visiteur·euse sur la page consultée, une fois la connexion faite. Pour un dépôt de groupe, `<chemin>` contient le chemin du groupe : `/repositories/acme/backend/api`.

Les visiteur·euses peuvent aussi **cloner** un dépôt public avec Git, sans identifiants, y compris son wiki (`.wiki.git`). Ce droit suit le réglage « Pages publiques » : une fois les pages publiques coupées, le clonage anonyme est refusé comme pour un dépôt privé. Les utilisateur·rices connecté·es, eux, clonent toujours avec leur nom et un jeton. Voir [Cloner et pousser](/docs/utilisation/cloner-et-pousser).

Le menu de langue, en haut à droite, affiche l'interface en français, en anglais, en espagnol, en italien ou en allemand. Le choix reste dans le navigateur ; une personne connectée l'enregistre aussi sur son compte (voir [Langue de l'interface](/docs/utilisation/compte-et-securite#langue-de-linterface)). Sans choix, les pages suivent la langue du navigateur (l'en-tête `Accept-Language`) et sont en anglais pour les autres langues et pour les robots. La documentation, elle, n'existe qu'en français pour le moment.

À côté, le menu de thème affiche les pages en clair, en sombre, ou selon le réglage de l'appareil. Le choix est gardé de la même façon (voir [Thème de l'interface](/docs/utilisation/compte-et-securite#thème-de-linterface)).

## Ce qui n'est pas exposé

- Les tickets, les demandes de fusion, les pipelines, les wikis (dans l'interface web) et les réglages du dépôt.
- Les collaborateur·rices et les membres des groupes. Une page de groupe n'est jamais publique : seul le chemin d'un dépôt public se résout.
- Les releases en brouillon.
- Les dépôts privés, et tout ce qui nécessite un compte (étoiler un dépôt, par exemple).

Un dépôt privé, un dépôt qui n'existe pas et un dépôt public dont les pages publiques sont désactivées répondent exactement de la même façon : la page « Ce dépôt n'existe pas ou n'est pas public » sur le web, et une demande d'authentification (401) pour Git. Le·la visiteur·euse ne peut donc pas deviner quels dépôts privés existent.

## Ce qui est tout de même visible

Un dépôt public montre ce qu'un `git clone` anonyme révèle déjà. En particulier :

- Les **noms et adresses e-mail des auteur·rices de commits** font partie des données de commit renvoyées par l'API publique et lisibles dans l'historique Git. L'interface web affiche les noms, pas les adresses, mais les adresses ne sont pas cachées : l'API publique les renvoie, notamment pour la liste des contributeur·rices.
- Les **noms de tous les tags**, y compris celui d'une release encore en brouillon, sont listés.
- Les **branches** sont listées.
- Le **chemin** du dépôt révèle les noms des groupes qui le contiennent. Le catalogue renvoie aussi le nom d'utilisateur·rice du propriétaire du dépôt, c'est-à-dire, pour un dépôt de groupe, de la personne qui l'a créé.

> **Attention** : si ces informations posent problème (adresse e-mail personnelle dans vos commits, nom de tag interne), ne rendez pas le dépôt public, ou réécrivez l'historique avant de le publier. La visibilité d'un dépôt se change à tout moment, mais ce qui a été lu entre-temps reste lu : voir [Dépôts et groupes](/docs/utilisation/depots-et-groupes).

## Les deux réglages d'administration

Ils se trouvent sous **Admin**, **Réglages**, onglet **Sécurité**, carte **Pages publiques**. Seul·e un·e administrateur·rice peut les modifier ; chaque changement est enregistré dès qu'on bascule l'interrupteur.

| Réglage | Par défaut | Effet |
|---|---|---|
| **Pages publiques** | activé | Active le catalogue, les pages de dépôt publiques, l'API publique en lecture seule (`/api/public/...`) et le clonage Git anonyme des dépôts publics et de leurs wikis. Désactivé, `/` redirige vers la page de connexion, `/explore` affiche « Les pages publiques sont désactivées », l'API publique répond 404 et un `git clone` sans identifiants reçoit la même réponse 401 qu'un dépôt privé. |
| **Référencement par les moteurs de recherche** | désactivé | Autorise les moteurs à indexer les pages publiques. Il faut que les pages publiques soient activées : l'interrupteur est inactif sinon. |

### Effet sur `robots.txt` et `X-Robots-Tag`

L'indexation n'est autorisée que si **les deux** réglages sont activés.

| Situation | `/robots.txt` | En-tête `X-Robots-Tag` |
|---|---|---|
| Indexation non autorisée (par défaut) | `Disallow: /` pour tous les robots | `noindex, nofollow` sur **toutes** les réponses du serveur |
| Indexation autorisée | Seuls `/api/`, `/account` et `/admin/` sont interdits | Absent |

Avec les réglages par défaut, les moteurs de recherche n'indexent donc rien de l'instance. Si la lecture du réglage échoue, le serveur retombe du côté prudent (pas d'indexation).

Le fichier `robots.txt` est une demande faite aux robots : il n'empêche pas une personne ou un robot qui l'ignore de lire les pages.

## Limites

- Les requêtes publiques sont limitées à **120 par minute et par adresse IP**. Au-delà, le·la visiteur·euse voit « Trop de requêtes. Réessayez dans une minute. » (« Trop de recherches… » dans le catalogue). Derrière un proxy, l'administrateur·rice doit déclarer le proxy pour que la limite soit comptée par visiteur·euse ([configuration](/docs/administration/configuration)).
- Les réponses publiques ne sont pas mises en cache (`Cache-Control: no-cache`) : une modification est visible immédiatement.

Pour l'API utilisée par ces pages, voir [l'API publique](/docs/api/api-publique).

# Utilisateur·rices et invitations

Les comptes se gèrent dans **Admin**, puis **Utilisateur·rices** (`/admin/users`). La page est réservée aux super-administrateur·rices. Elle liste les comptes, permet d'en inviter, et ouvre la fiche de chacun pour les actions sensibles.

Cette page décrit l'interface. Les routes correspondantes sont dans [API d'administration](/docs/api/administration).

## La liste des utilisateur·rices

La liste affiche jusqu'à 1000 comptes, sans pagination. Chaque ligne montre le nom d'utilisateur·rice, l'adresse e-mail, la date de création et des pastilles :

- **Super-administrateur·rice** pour les administrateur·rices, et **Vous** sur votre propre ligne ;
- l'état du compte : **Actif**, **Invitation en attente** (avec la date d'expiration) ou **Invitation expirée** ;
- pour un compte actif, **Double authentification active** ou **Non configurée**.

En haut, une recherche (« Nom d'utilisateur·rice ou e-mail »), un tri (**Date de création**, **Nom d'utilisateur·rice**) et un filtre **Tous** / **Invitations en attente**. Le menu de chaque ligne propose les actions décrites ci-dessous ; un clic sur le nom ouvre la fiche. Votre propre compte n'a pas de fiche : ses réglages sont dans **Mon compte**.

## La fiche d'un·e utilisateur·rice

La fiche montre le nom, l'état, l'adresse e-mail et la date de création, puis la liste de ses **dépôts personnels** : nom, visibilité, description, date de création et taille sur le disque. Les administrateur·rices voient ainsi des métadonnées et des tailles, jamais le contenu des dépôts. Les dépôts de groupe ne sont pas listés : ils appartiennent au groupe.

Le menu **Actions** et le bouton **Supprimer l'utilisateur·rice** regroupent les opérations.

## Créer un compte

### Par invitation (recommandé)

Le bouton **Inviter un·e utilisateur·rice** ouvre un formulaire :

- **Adresse e-mail** ;
- l'interrupteur **Super-administrateur·rice**, pour que le compte soit administrateur·rice dès l'activation.

Vous ne choisissez pas le nom d'utilisateur·rice : c'est la personne invitée qui le choisit en activant son compte. L'adresse doit être libre (sans tenir compte de la casse).

FerrisGit crée le compte **sans nom ni mot de passe utilisable** et envoie à l'adresse un e-mail contenant un lien d'activation, de la forme `PUBLIC_URL/invitation#token=…`. Ce lien est **valable 24 heures** et ne sert qu'une fois. La personne y choisit son nom d'utilisateur·rice et son mot de passe (8 caractères au minimum), puis se connecte et configure la double authentification, comme tout le monde. Le nom suit les mêmes règles qu'à l'inscription : 3 à 32 caractères, lettres, chiffres, `-` et `_`, commençant par une lettre, enregistré en minuscules, libre, hors noms réservés (`admin`, `api`, `login`, `settings`…) et différent d'un groupe racine existant.

L'invitation et ses rappels sont **dans votre langue** : celle choisie sur votre compte, sinon celle où l'interface s'affiche. Voir [Langue des e-mails](/docs/utilisation/compte-et-securite#langue-des-e-mails).

Le compte apparaît tout de suite dans la liste avec l'état **Invitation en attente**. Tant que la personne n'a pas choisi son nom, la liste l'affiche par son adresse e-mail. Il ne peut pas se connecter avant l'activation. Un compte qui n'est jamais activé est nettoyé automatiquement (voir [Comptes jamais activés](#comptes-jamais-activés)).

**Quand l'e-mail n'a pas pu partir** (serveur SMTP non configuré, injoignable, adresse refusée), le compte est créé quand même, et une alerte **Impossible d'envoyer l'e-mail** donne le motif et le lien d'activation à copier. Transmettez-le vous-même à la personne. Le lien n'est affiché que cette fois : **Renvoyer l'invitation** en génère un nouveau. Voir [Réglages de l'instance](/docs/administration/reglages) pour configurer l'envoi.

### Renvoyer une invitation

Pour un compte en attente (y compris expiré), **Renvoyer l'invitation** génère un nouveau lien valable 24 heures et l'envoie par e-mail ; l'ancien lien cesse de fonctionner. Sur un compte déjà actif, l'action n'existe pas (l'API répond « user is already active »).

### Comptes jamais activés

Que le compte vienne d'une invitation ou d'une inscription libre, FerrisGit ne laisse pas traîner un compte que personne n'active :

- **Rappel quotidien.** Dès que le lien du dernier e-mail a expiré (24 heures après son envoi), un e-mail de rappel contient un nouveau lien et la date de suppression. Le précédent cesse de fonctionner. Un rappel part donc environ une fois par jour, tant que le compte n'est pas activé.
- **Suppression à 7 jours.** Le compte est supprimé 7 jours après sa création, sans dernier e-mail. Son nom d'utilisateur·rice et son adresse sont de nouveau libres. Renvoyer une invitation ne prolonge pas ce délai : seule l'activation y met fin.
- **Fréquence.** Le serveur examine ces comptes au démarrage puis toutes les heures, donc un rappel peut arriver jusqu'à une heure après l'expiration du lien. Si l'envoi échoue (SMTP en panne), le lien en place n'est pas touché et l'envoi est retenté à la vérification suivante.

- **Sans envoi d'e-mails configuré**, il n'y a pas de rappel (vous transmettez les liens vous-même), mais la suppression à 7 jours s'applique quand même.
- **Dès le démarrage.** Les comptes déjà en attente sont concernés : au premier passage, ceux qui ont été créés il y a plus de 7 jours sont supprimés.

Un compte déjà activé n'est jamais concerné, même s'il n'a jamais configuré la double authentification. Ces suppressions n'ont pas de réglage : la durée de 7 jours et le rythme sont fixes.

### Directement, avec un mot de passe (API seulement)

L'interface n'a pas de formulaire de création directe. L'API le permet : `POST /api/admin/users` avec un nom, une adresse et un mot de passe de 8 caractères au minimum crée un compte actif, non administrateur·rice, sans envoyer d'e-mail. La personne sera quand même amenée à configurer la double authentification à sa première connexion. Cette route contrôle moins de choses que l'invitation : elle n'exige pas une adresse e-mail valide et ne met pas le nom en minuscules. Préférez l'invitation.

### Inscription libre

Si vous activez l'inscription libre dans les réglages, chacun peut demander son compte sur `/register` avec un nom et une adresse. Il reçoit un lien d'activation par e-mail, comme pour une invitation, et choisit son mot de passe à ce moment : l'adresse est donc vérifiée. Le compte apparaît dans la liste avec l'état **Invitation en attente** jusqu'à l'activation, et **Renvoyer l'invitation** fonctionne comme pour une invitation. Voir [Réglages de l'instance](/docs/administration/reglages).

## Réinitialiser le mot de passe

**Réinitialiser le mot de passe** sert quand quelqu'un a perdu le sien. Après confirmation :

- le mot de passe actuel cesse de fonctionner immédiatement ;
- toutes les sessions de l'utilisateur·rice sont fermées ;
- ses jetons Git, ses jetons d'API et ses runners personnels sont révoqués : il faudra en recréer ;
- un e-mail lui envoie un lien `PUBLIC_URL/reset-password#token=…` **valable 1 heure** pour choisir un nouveau mot de passe. Il ne peut pas se connecter avant de l'avoir utilisé.

Si l'envoi échoue, ou si l'adresse du compte n'est pas distribuable (c'est le cas du compte d'administration initial, `<nom>@localhost`), l'alerte **Impossible d'envoyer l'e-mail** affiche le lien à transmettre. Relancer l'action en génère un nouveau et invalide l'ancien. L'événement est enregistré dans le journal d'audit.

Impossible pour votre propre compte : changez votre mot de passe dans **Mon compte**. Impossible aussi pour un compte dont l'invitation est en attente : renvoyez l'invitation.

Dans l'attente que le lien soit utilisé, le compte ne compte pas comme administrateur·rice actif (voir plus bas).

## Réinitialiser la double authentification

À utiliser quand quelqu'un a perdu son appareil **et** ses codes de secours. **Réinitialiser la double authentification** :

- supprime toutes ses méthodes : application d'authentification, clés d'accès et codes de secours ;
- le déconnecte de tous ses appareils ;
- révoque ses jetons Git, ses jetons d'API et ses runners personnels ;
- lui envoie un e-mail pour le prévenir (si l'adresse est distribuable) ;
- l'oblige à configurer de nouveau la double authentification à sa prochaine connexion, avec son mot de passe.

L'action est possible sur votre propre compte : vous êtes alors déconnecté·e aussitôt. Elle est enregistrée dans le journal d'audit. Si aucun·e administrateur·rice ne peut plus se connecter, voyez la procédure dans la base de données dans [Sauvegardes et mises à jour](/docs/administration/sauvegardes-et-mises-a-jour).

Pour un·e utilisateur·rice qui a seulement oublié son mot de passe, réinitialisez le mot de passe : sa double authentification reste en place.

## Nommer ou retirer un·e super-administrateur·rice

Le menu propose **Nommer super-administrateur·rice** ou **Retirer les droits de super-administrateur·rice**. Un·e super-administrateur·rice gère les utilisateur·rices, les réglages de l'instance et les runners. Le changement prend effet à la requête suivante de la personne, sans la déconnecter. Il est enregistré dans le journal d'audit. Vous pouvez vous retirer vous-même les droits.

Un·e super-administrateur·rice n'a **pas** accès au contenu des dépôts des autres : ce rôle ne donne à voir que leurs métadonnées et leur taille, pas leurs fichiers.

### Règle « dernier·ère administrateur·rice »

L'instance ne peut pas se retrouver sans administrateur·rice actif : retirer les droits du dernier, ou le supprimer, est refusé (« cannot remove the last administrator »). Un·e administrateur·rice **actif** est un·e administrateur·rice qui peut se connecter : un compte dont l'invitation ou la réinitialisation de mot de passe est en attente ne compte pas. Nommez d'abord un·e autre administrateur·rice.

## Supprimer un·e utilisateur·rice

Le bouton **Supprimer l'utilisateur·rice** de la fiche demande de taper le nom d'utilisateur·rice pour confirmer. L'action est **irréversible**. Vous ne pouvez pas supprimer votre propre compte.

**Ce qui est supprimé**

- le compte, et avec lui ses jetons Git, ses méthodes de double authentification, ses appartenances à des groupes, ses collaborations sur des dépôts, ses étoiles, ses notifications et ses liens d'invitation ou de réinitialisation ;
- ses **dépôts personnels**, y compris leurs fichiers sur le disque, leurs wikis et les fichiers joints à leurs releases ;
- les **tickets** qu'il a rédigés et ses commentaires de tickets, y compris dans des dépôts qui ne lui appartiennent pas ;
- ses **revues** de demandes de fusion ;
- les **pipelines** qu'il a déclenchées.

**Ce qui est conservé**

- les **dépôts créés par cette personne dans un groupe** : ils appartiennent au groupe et sont réattribués à l'administrateur·rice qui supprime le compte ;
- ses **demandes de fusion**, ses **commentaires** sur des demandes de fusion et ses **releases** (avec leurs fichiers joints) : ils restent, et l'auteur·rice s'affiche comme **Compte supprimé** ;
- les groupes qu'il a créés (leur créateur·rice n'est plus renseigné) ;
- les tickets qui lui étaient assignés, qui n'ont plus d'assigné ;
- l'historique Git des dépôts qui subsistent, avec les noms et adresses des auteur·rices de commits : FerrisGit ne réécrit pas l'historique ;
- les événements du journal d'audit qui le concernent (voir plus bas).

Si la suppression des fichiers sur le disque échoue après coup, l'erreur est journalisée et un répertoire orphelin peut subsister : la suppression du compte, elle, a eu lieu.

### Règle « dernier·ère Mainteneur·euse »

La suppression est refusée si le compte est le **dernier·ère Mainteneur·euse** d'une hiérarchie de groupes qui a d'autres membres : personne ne pourrait plus gérer ce groupe, même un·e administrateur·rice. Un groupe dont le compte était le seul membre revient à l'administrateur·rice qui le supprime. L'alerte **Suppression impossible** nomme le groupe (« the user is the last maintainer of the group … ; promote another member first »). Donnez d'abord le rôle de Mainteneur·euse à un autre membre (voir [Rôles et permissions](/docs/utilisation/roles-et-permissions)).

Les refus sont tous prononcés avant que quoi que ce soit ne soit modifié. La suppression d'un compte d'administration est aussi refusée s'il est le·la dernier·ère administrateur·rice actif.

## Le journal d'audit

FerrisGit enregistre les événements de sécurité de l'instance. **Admin**, **Journal d'audit** les affiche du plus récent au plus ancien, avec la date, le compte concerné et la personne qui a agi quand ce n'est pas la même.

- **Filtres** : un nom d'utilisateur·rice ou de dépôt, un ou plusieurs types d'événements, une période. Ils sont dans l'adresse de la page, que vous pouvez donc garder ou partager avec un·e autre administrateur·rice.
- **Exporter en CSV** enregistre tous les événements que les filtres gardent, pas seulement la page affichée. Les dates y sont en UTC.
- **Nom saisi** : pour une connexion ou un accès Git refusé, la page montre le nom donné, même s'il ne correspond à aucun compte. Il arrive que quelqu'un tape son mot de passe à la place de son nom : il se retrouve alors dans le journal, et doit être changé.
- **Échec de connexion sur un compte** : le compte affiché est celui qui était visé. Rien ne dit que la tentative vient de son propriétaire.

Un script peut lire le même journal par [l'API](/docs/api/administration#journal-daudit). Les types enregistrés :

| Type | Quand |
|---|---|
| `LoginFailed` | Mot de passe ou nom d'utilisateur·rice incorrect (avec le nom saisi). |
| `LoginSucceeded` | Une session est émise, après le second facteur. |
| `MfaVerificationFailed`, `PasskeyVerificationFailed` | Code ou clé d'accès refusé. |
| `MfaEnrolled`, `MfaDisabled` | Un·e utilisateur·rice ajoute ou retire une application d'authentification. |
| `PasskeyAdded`, `PasskeyDeleted` | Un·e utilisateur·rice ajoute ou supprime une clé d'accès. |
| `SessionsRevoked` | Un·e utilisateur·rice ferme toutes ses sessions. |
| `AccessTokenCreated`, `AccessTokenRevoked` | Un·e utilisateur·rice crée ou révoque un jeton d'API. |
| `GitTokenCreated`, `GitTokenRevoked` | Un·e utilisateur·rice crée ou révoque un jeton Git. |
| `RunnerRegistered` | Un runner est enregistré, quelle que soit sa portée. |
| `EmailChanged` | Un·e utilisateur·rice change son adresse e-mail. |
| `DeviceLoginApproved` | Un·e utilisateur·rice autorise un terminal (`fgit`) à se connecter. |
| `GitAccessDenied`, `GitTokenInvalid` | Accès Git refusé, ou jeton inconnu. |
| `MfaResetByAdmin` | Un·e administrateur·rice réinitialise la double authentification d'un compte. |
| `PasswordResetByAdmin` | Un·e administrateur·rice réinitialise le mot de passe d'un compte. |
| `AdminGranted`, `AdminRevoked` | Un compte devient ou cesse d'être super-administrateur·rice (seulement si le droit a réellement changé). |
| `UserDeletedByAdmin` | Un compte est supprimé : l'événement garde le nom d'utilisateur·rice et la liste des dépôts personnels détruits. |

Les refus (`LoginFailed`, `MfaVerificationFailed`, `PasskeyVerificationFailed`, `GitAccessDenied`, `GitTokenInvalid`) sont supprimés après 90 jours. Les autres événements sont gardés, même après la suppression d'un compte. Les créations de comptes, les invitations et les modifications des réglages ne sont pas enregistrées. Pour la place du journal dans la sécurité de l'instance, voir [Sécurité](/docs/administration/securite).

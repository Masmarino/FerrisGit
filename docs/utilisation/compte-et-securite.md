# Compte et sécurité

Votre compte se gère depuis **Mon compte** : ouvrez le menu de votre avatar, en haut à droite. La page a six onglets : **Profil**, **Mot de passe**, **Sécurité**, **Jetons Git**, **Jetons d'API** et **Runners**.

## Profil

Le nom d'utilisateur·rice est affiché mais ne peut pas être modifié. L'adresse e-mail se change dans le champ **E-mail** et s'enregistre quand vous quittez le champ, après confirmation de votre mot de passe. FerrisGit prévient l'ancienne adresse. C'est à cette adresse que FerrisGit envoie ses messages (notification de changement de mot de passe, d'activation d'un second facteur, de réinitialisation).

### Langue de l'interface

L'interface existe en français, en anglais, en espagnol, en italien et en allemand. Tant que vous n'avez rien choisi, elle s'affiche dans la langue de votre navigateur, ou en anglais si elle n'y est pas traduite.

Le champ **Langue de l'interface** change la langue tout de suite, textes, dates et nombres compris, et l'enregistre sur votre compte : vous la retrouvez sur chaque appareil où vous vous connectez. **Langue du navigateur** revient à la langue du navigateur. Le changement réaffiche la page : terminez d'abord une saisie en cours.

Sans être connecté, le menu de langue des pages publiques et de la page de connexion garde le choix dans ce navigateur seulement.

### Langue des e-mails

Les e-mails que FerrisGit vous envoie sont dans la langue choisie ci-dessus. Tant que vous n'avez rien choisi :

- un e-mail qui suit une de vos actions (inscription, mot de passe changé, second facteur ajouté) est dans la langue de la page où vous l'avez faite ;
- un e-mail qui suit l'action d'un·e administrateur·rice (mot de passe ou double authentification réinitialisés) est dans la langue de l'interface à votre dernière connexion, que FerrisGit retient pour cela. Si vous ne vous êtes jamais connecté·e, il est dans la langue de l'administrateur·rice.

À défaut, l'e-mail est en anglais.

### Thème de l'interface

Le champ **Thème de l'interface** propose trois choix : **Système**, qui suit le réglage de votre appareil et change avec lui, **Clair** et **Sombre**. Le thème change tout de suite et s'enregistre sur votre compte : vous le retrouvez sur chaque appareil où vous vous connectez. Le menu qui porte votre nom d'utilisateur·rice, en haut à droite, propose les mêmes choix.

Sans être connecté, le menu de thème des pages publiques garde le choix dans ce navigateur seulement. La page de connexion suit ce choix. Tant que vous n'avez rien choisi, l'interface suit l'appareil. Les e-mails ne changent pas.

### Fermer la session

Le bouton **Déconnexion** ferme la session de ce navigateur.

## Se connecter

La connexion se fait en deux étapes :

1. Votre nom d'utilisateur·rice et votre mot de passe.
2. Un second facteur : clé d'accès, code à 6 chiffres de votre application, ou code de secours.

Une session dure **12 heures** par défaut. L'administrateur·rice règle cette durée entre 1 et 720 heures (**Admin**, **Réglages**, **Sécurité**, carte **Sessions**) ; le nouveau réglage s'applique aux prochaines connexions.

Les tentatives sont limitées : 10 essais de connexion par minute et par adresse IP, et 10 essais de second facteur par période de 5 minutes pour un même compte. Au-delà, FerrisGit répond « Trop de tentatives. Réessayez dans quelques minutes ».

## Mot de passe

Dans l'onglet **Mot de passe**, saisissez le mot de passe actuel, le nouveau (8 caractères au minimum) et sa confirmation, puis cliquez sur **Changer le mot de passe**.

- Les autres sessions ouvertes sont fermées. Votre session actuelle continue.
- Un e-mail vous informe du changement.
- Les [jetons Git](#jetons-git) et les [jetons d'API](#jetons-dapi) ne sont **pas** révoqués, sauf si c'est un·e administrateur·rice qui réinitialise votre compte. Si votre mot de passe a fuité, révoquez aussi vos jetons.

**Il n'y a pas de « mot de passe oublié » en libre-service.** Demandez à un·e administrateur·rice de réinitialiser votre mot de passe : votre ancien mot de passe cesse de fonctionner immédiatement, vos sessions sont fermées et vous recevez par e-mail un lien valable **1 heure** pour en choisir un nouveau. Vos facteurs d'authentification restent en place.

## Double authentification

La double authentification est obligatoire pour tous les comptes. Vous pouvez avoir une clé d'accès, une application d'authentification, ou les deux, et vos codes de secours. Tout se gère dans l'onglet **Sécurité**.

### Clés d'accès (passkeys)

Une clé d'accès valide votre connexion avec Touch ID, Windows Hello, le code de votre appareil ou une clé de sécurité. Il n'y a rien à recopier, et elle ne peut pas être hameçonnée.

- **Ajouter** : **Ajouter une clé d'accès**, un nom (facultatif, 40 caractères au plus), votre mot de passe actuel, puis la validation sur votre appareil.
- **Supprimer** : icône **Supprimer** de la clé, avec votre mot de passe. Vous êtes déconnecté·e de tous vos appareils.
- Vous pouvez avoir jusqu'à 20 clés, par exemple une par appareil. La liste indique pour chacune sa date d'ajout et sa dernière utilisation.

Les clés d'accès ne sont disponibles que si l'instance est servie sous un nom de domaine en HTTPS (ou sur `localhost`). Elles sont liées à l'adresse exacte de l'instance : si l'administrateur·rice change cette adresse, les clés déjà enregistrées ne fonctionnent plus et il faut utiliser un autre facteur, puis en recréer.

### Application d'authentification (TOTP)

Toute application TOTP convient (Google Authenticator, Authy, 1Password...). FerrisGit utilise le format courant : code à 6 chiffres, renouvelé toutes les 30 secondes. Un code ne peut servir qu'une fois, et une légère dérive d'horloge de l'ordre d'une période est tolérée.

- **Configurer** : **Ajouter une application** (si vous avez déjà une clé d'accès) ou l'enrôlement de première connexion. Confirmez votre mot de passe, scannez le QR code, saisissez un code, puis enregistrez les codes de secours affichés. Le QR code reste valable 15 minutes (5 minutes lors de l'enrôlement de première connexion, voir [Prise en main](/docs/demarrer/prise-en-main#activer-la-double-authentification)).
- **Supprimer** : **Supprimer** si une clé d'accès reste disponible. Vous êtes déconnecté·e de tous vos appareils.
- **Réinitialiser** : **Réinitialiser** si l'application est votre seul facteur. Vous êtes déconnecté·e et devrez en configurer un nouveau à la prochaine connexion.

Ces deux actions demandent votre mot de passe.

### Codes de secours

Vous recevez **10 codes de secours** quand vous activez votre premier facteur. Chacun fonctionne **une seule fois**. À la connexion, choisissez **Utiliser un code de secours** et saisissez-en un. Ils servent à vous connecter quand vous n'avez plus votre téléphone ou votre clé.

- Ils ne sont affichés qu'une fois. Copiez-les ou téléchargez le fichier, et rangez-les à part (gestionnaire de mots de passe, coffre).
- La page **Sécurité** indique combien il en reste. Quand il en reste peu, utilisez **Régénérer les codes de secours** : après confirmation de votre mot de passe, 10 nouveaux codes remplacent les anciens, qui cessent de fonctionner immédiatement.
- Les codes de secours ne sont valables que tant qu'au moins un facteur est configuré. Supprimer votre dernier facteur les efface.

### Perte d'un second facteur

| Situation | Que faire |
|---|---|
| Vous avez perdu un facteur mais en gardez un autre | Connectez-vous avec l'autre, puis supprimez celui qui est perdu et ajoutez-en un nouveau. |
| Vous avez perdu tous vos facteurs, mais vous avez un code de secours | Connectez-vous avec le code de secours, puis configurez un nouveau facteur et régénérez les codes. |
| Vous avez perdu tous vos facteurs **et** vos codes de secours | Demandez à un·e administrateur·rice de réinitialiser votre double authentification. |

La réinitialisation par un·e administrateur·rice (**Admin**, **Utilisateur·rices**, la fiche de la personne, **Réinitialiser la double authentification**) supprime l'application d'authentification, les clés d'accès et les codes de secours, ferme toutes vos sessions et vous prévient par e-mail. À la connexion suivante, avec votre mot de passe, vous repassez par la configuration obligatoire d'un nouveau facteur.

Si vous avez aussi perdu votre mot de passe, l'administrateur·rice réinitialise les deux. Pour la procédure de dernier recours quand plus aucun·e administrateur·rice ne peut se connecter, voir [Utilisateur·rices et invitations](/docs/administration/utilisateurs) et [Sécurité](/docs/administration/securite).

## Jetons Git

Les jetons Git (jetons d'accès personnels) se gèrent dans l'onglet **Jetons Git**. Ils servent à **Git en HTTP(S) uniquement** : cloner, récupérer et pousser.

| | |
|---|---|
| Créer | Donnez un nom (celui de l'outil ou de la machine qui s'en sert) et cliquez sur **Générer**, puis confirmez votre mot de passe. Un e-mail vous prévient. |
| Format | `fg_` suivi de 64 caractères hexadécimaux. |
| Affichage | Une seule fois, à la création. FerrisGit ne conserve que son empreinte et ne peut pas le retrouver. |
| Liste | **Jetons actifs** : nom, date de création, dernière utilisation (ou « Jamais utilisé »). |
| Révoquer | Icône **Révoquer**. Les outils qui l'utilisent perdent l'accès aussitôt ; un jeton révoqué ne peut pas être réactivé. |

### Ce qu'un jeton permet

- **Git en HTTP.** Un jeton sert de mot de passe pour `git clone`, `git fetch` et `git push`. Voir [Cloner et pousser](/docs/utilisation/cloner-et-pousser).
- **Pas l'API REST.** Présenter un jeton `fg_...` à `/api` donne une erreur 401. Pour un script qui appelle l'API, utilisez un [jeton d'API](#jetons-dapi).
- **Mêmes droits que vous.** Un jeton n'a ni périmètre ni expiration : il vaut ce que vaut votre compte, sur tous vos dépôts, jusqu'à sa révocation. Il permet de cloner si vous êtes au moins Lecteur·rice, de pousser si vous êtes au moins Contributeur·rice.
- **Il remplace le second facteur pour Git.** Quiconque détient le jeton accède à vos dépôts sans mot de passe ni code.
- **Il survit aux changements de mot de passe.** Il disparaît quand vous le révoquez, quand un·e administrateur·rice réinitialise votre mot de passe ou votre double authentification, ou avec le compte.

Bonnes pratiques : un jeton par machine ou par outil, un nom parlant, une révocation dès qu'un outil n'est plus utilisé, et jamais de jeton dans un dépôt ou dans un message.

## Jetons d'API

Un jeton d'API (préfixe `fga_`) permet à un programme d'agir pour vous : la ligne de commande [`fgit`](/docs/ligne-de-commande/presentation), un script, un job de CI ou un agent. Contrairement à un jeton Git, il ouvre l'API REST, il est limité à ce que vous lui donnez, et il expire toujours. Ils se gèrent dans l'onglet **Jetons d'API**.

| | |
|---|---|
| Créer | Un nom, un niveau par domaine (**Aucun**, **Lecture** ou **Écriture**), une durée de vie, puis **Générer**. Votre mot de passe est demandé, et un e-mail vous prévient. |
| Durée de vie | De 1 à 365 jours : 7, 30, 90 ou 365 jours, ou **Autre** pour un nombre de votre choix. |
| Affichage | Une seule fois, à la création, comme un jeton Git. |
| Liste | Nom, portées, date d'expiration, dernière utilisation. Un jeton expiré reste listé avec la mention **Expiré**. |
| Révoquer | Icône **Révoquer**, après confirmation. Les programmes qui l'utilisent perdent l'accès aussitôt. |

Les domaines sont **Dépôts**, **Tickets**, **Demandes de fusion**, **Pipelines** et **Releases**, plus **Administration** si vous êtes administrateur·rice. L'écriture comprend la lecture.

- **Jamais plus que vous.** Un jeton fait ce que permettent à la fois ses portées et vos droits : une portée n'ouvre pas un dépôt sur lequel vous n'avez pas de rôle.
- **Git aussi.** La portée **Dépôts** ouvre Git en HTTP : lecture pour cloner et récupérer, écriture pour pousser. Voir [Cloner et pousser](/docs/utilisation/cloner-et-pousser#avec-un-jeton-dapi).
- **Pas votre compte.** Un jeton ne peut gérer ni les jetons, ni la double authentification, ni le mot de passe, ni l'adresse e-mail, ni confirmer un terminal, ni créer de comptes ou de runners. Ces actions demandent une session.
- **Il remplace le second facteur.** Comme un jeton Git, il survit aux changements de mot de passe et à **Se déconnecter partout**, mais pas à une réinitialisation par un·e administrateur·rice. Traitez-le comme un mot de passe, et révoquez-le s'il a pu fuiter.

La liste des portées et ce que chacune couvre se trouvent dans [Authentification de l'API](/docs/api/authentification#jetons-dapi).

### Confirmer la connexion d'un terminal

La commande `fgit auth login` n'a pas besoin que vous copiiez un jeton. Elle affiche un code de la forme `BCDF-GHJK` et un lien vers **Mon compte**, sur la page **Connecter un terminal** (`/account/device`). Ouvrez le lien, connectez-vous au besoin, et vous revenez sur cette page. Sans le lien, ouvrez `/account/device` et saisissez le code.

La page indique le code, le nom du programme, les accès demandés et la durée de vie du jeton.

> **Attention** : ne confirmez que si vous venez de lancer cette connexion vous-même et que le code est bien celui qu'affiche votre terminal. N'importe qui peut lancer une demande et vous en envoyer le lien. Le nom du programme est donné par le terminal : FerrisGit ne peut pas le vérifier.

- **Confirmer** demande à nouveau votre second facteur, même si vous êtes connecté·e : clé d'accès, code à 6 chiffres ou code de secours. Le terminal reçoit alors un jeton d'API, qui apparaît dans l'onglet **Jetons d'API** et s'y révoque comme les autres.
- **Refuser** ne demande rien de plus : le terminal ne reçoit aucun jeton.

Une demande vit 15 minutes et ne se traite qu'une fois. Passé ce délai, la page répond « Demande introuvable » : relancez `fgit auth login`.

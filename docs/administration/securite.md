# Sécurité

Cette page décrit ce que FerrisGit protège par lui-même, ce qu'il demande à l'administrateur·rice de configurer, et ce qu'il laisse volontairement visible. Elle se termine par une liste de contrôle de durcissement.

## Authentification

### Double authentification obligatoire

Chaque connexion se fait en deux étapes : le mot de passe, puis un second facteur. Il n'existe aucun réglage pour la désactiver, pour un compte ou pour l'instance. Un compte qui n'a aucun facteur est obligé de le configurer avant toute autre action, y compris les comptes créés par invitation ou par inscription libre.

Trois méthodes, qui peuvent coexister :

- **application d'authentification** (TOTP : 6 chiffres, renouvelés toutes les 30 secondes). Un code déjà accepté ne peut pas être rejoué ;
- **clés d'accès** (passkeys, WebAuthn), jusqu'à 20 par utilisateur·rice ;
- **10 codes de secours**, à usage unique, stockés sous forme hachée.

Entre le mot de passe et le second facteur, l'utilisateur·rice détient un jeton intermédiaire valable 5 minutes. Le jeton d'une connexion terminée ne peut pas être réutilisé. La configuration d'une application d'authentification doit être confirmée dans les 15 minutes.

Les facteurs se gèrent dans **Mon compte** (voir [Compte et sécurité](/docs/utilisation/compte-et-securite)). Changer de mot de passe ou d'adresse e-mail, retirer son application d'authentification et tout ce qui donne un accès durable au compte (jeton Git, jeton d'API, runner personnel et son jeton d'enregistrement) demandent le mot de passe actuel. L'ancienne adresse est prévenue d'un changement d'adresse ; la nouvelle n'a pas à être confirmée. Un·e administrateur·rice peut réinitialiser les facteurs d'un compte : voir [Utilisateur·rices et invitations](/docs/administration/utilisateurs).

### Mots de passe

Les mots de passe font au moins 8 caractères et sont hachés avec Argon2 (paramètres par défaut de la bibliothèque), avec un sel propre à chaque mot de passe. Un nom d'utilisateur·rice inconnu coûte autant de calcul qu'un mot de passe faux, et la réponse est identique : on ne peut pas deviner quels comptes existent.

### Sessions

Une session est un jeton JWT signé avec `JWT_SECRET`, d'une durée de 12 heures par défaut, réglable de 1 à 720 heures (voir [Réglages de l'instance](/docs/administration/reglages)). Le navigateur le conserve dans le `localStorage`, pas dans un cookie `HttpOnly` : un script injecté dans la page pourrait le lire. Pour réduire ce risque, chaque réponse du serveur porte :

- `Content-Security-Policy: default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'` : aucun script externe ;
- `X-Frame-Options: DENY` : l'application ne s'affiche pas dans un cadre d'une autre page ;
- `X-Content-Type-Options: nosniff` et `Referrer-Policy: no-referrer`.

Les réponses de l'API portent aussi `Cache-Control: no-store` : le navigateur n'en garde pas de copie. Se déconnecter dans un onglet déconnecte les autres.

Un jeton est révoqué avant son échéance quand son titulaire change de mot de passe (une nouvelle session lui est alors remise), retire son application d'authentification, ou quand un·e administrateur·rice réinitialise son mot de passe ou sa double authentification. Un compte supprimé n'a plus de session valable. Le statut d'administrateur·rice n'est pas dans le jeton : il est relu à chaque requête, donc un retrait de droits est immédiat.

Changer `JWT_SECRET` déconnecte tout le monde.

### Jetons Git et jetons de runner

Les jetons Git ne servent que pour Git (HTTP Basic, avec le nom d'utilisateur·rice) : ils ne donnent pas accès à l'API REST. Ils sont stockés sous forme hachée et ne sont affichés qu'à leur création.

Les jetons de runner sont stockés hachés, n'expirent jamais, et donnent un accès **en lecture à tous les dépôts que le runner sert** (ils ne peuvent pas pousser) : pour un runner de l'instance, tous sauf ceux qui [refusent ces runners](/docs/ci-cd/runners-docker#refuser-les-runners-de-linstance) ; pour celui d'un dépôt, d'un groupe ou d'un·e utilisateur·rice, les siens seulement ; un runner reçoit aussi les variables CI déchiffrées des jobs qu'il exécute, [variables protégées](/docs/ci-cd/variables-et-secrets#variables-protégées) comprises quand le job y a droit. Traitez-les comme des secrets, et supprimez un runner (page **Runners**) dont vous ne vous servez plus ou dont le jeton a fuité. De même, un jeton d'enregistrement permet d'en créer dans sa portée : celui de l'instance (voir [Réglages de l'instance](/docs/administration/reglages)), ou celui d'un dépôt, d'un groupe ou d'un·e utilisateur·rice. Ils sont eux aussi stockés hachés.

Quand un·e administrateur·rice réinitialise le mot de passe ou la double authentification d'un compte, ses jetons Git, ses jetons d'API et ses runners personnels sont **révoqués** avec ses sessions. En revanche, ils restent valables quand le ou la titulaire change lui-même son mot de passe ou se déconnecte partout. Après le vol d'une session, il faut donc les passer en revue et supprimer ceux qu'on ne reconnaît pas, ou demander une réinitialisation.

## Secrets au repos

La clé `SETTINGS_ENCRYPTION_KEY` chiffre en AES-256-GCM les variables CI des dépôts, les secrets des webhooks, les mots de passe des miroirs de push, le mot de passe SMTP et les secrets TOTP. Chaque valeur est liée à sa place : recopiée ailleurs dans la base, elle ne se déchiffre plus. Pour changer la clé, donnez l'ancienne au serveur le temps d'un démarrage : voir [Configuration](/docs/administration/configuration#changer-la-clé). Les mots de passe des utilisateur·rices, les jetons Git, les jetons de runner, les codes de secours et les liens d'invitation ou de réinitialisation ne sont pas chiffrés mais hachés : le serveur ne peut pas les relire.

Les liens d'activation et de réinitialisation placent leur jeton après un `#` : les navigateurs ne l'envoient pas au serveur, il ne figure donc pas dans les journaux d'accès du serveur ni de votre proxy.

## Limitation de débit

Plusieurs routes sensibles sont limitées. Les compteurs sont en mémoire : ils repartent de zéro au redémarrage.

| Ce qui est limité | Clé de comptage | Limite |
|---|---|---|
| Connexion (`/api/auth/login`) | adresse IP du client | 10 requêtes par minute |
| Inscription, activation d'invitation, réinitialisation de mot de passe | adresse IP du client | 10 requêtes par période de 5 minutes (activation et réinitialisation partagent le même quota) |
| Pages publiques (`/api/public/…`) | adresse IP du client | 120 requêtes par minute |
| Début d'une connexion par clé d'accès | adresse IP du client | 30 requêtes par période de 5 minutes |
| Début de la connexion d'un terminal (`fgit auth login`) | adresse IP du client | 30 requêtes par période de 5 minutes |
| Enregistrement d'un runner avec un jeton d'enregistrement | adresse IP du client | 30 requêtes par minute |
| Codes de la double authentification | compte | 10 essais par période de 5 minutes |
| Mot de passe demandé de nouveau (changement de mot de passe ou d'adresse, facteurs, création de jetons et de runners) | compte | 10 essais par période de 5 minutes |
| Accès Git refusés faute d'un jeton valable | adresse IP du client | 60 par minute |
| Lien d'inscription renvoyé à la même adresse | compte | un toutes les 10 minutes |

Au-delà, le serveur répond « 429 » avec un message ; sur les pages publiques, il ajoute un en-tête `Retry-After`. Les adresses IPv6 sont comptées par bloc /64, car un client en possède un entier. Les essais du second facteur sont comptés par compte et non par adresse : un code TOTP n'a qu'un million de valeurs, il faut empêcher de les essayer depuis plusieurs adresses.

Les limites par adresse ne sont justes que si FerrisGit connaît la vraie adresse du client. Derrière un reverse proxy, renseignez `TRUSTED_PROXY_CIDRS` avec **uniquement** les adresses du proxy : sinon tous les clients partagent un seul quota, ou, si vous listez trop large, un client peut choisir son adresse. Voir [Configuration](/docs/administration/configuration).

### Dépôts trop coûteux à lire

Quiconque peut pousser choisit ce que contient un dépôt. Le serveur limite donc ce qu'il lit :

- un fichier de plus de 1 Mio n'est ni affiché, ni comparé dans une demande de fusion, ni lu comme fichier de pipeline ;
- la comparaison de deux branches est refusée au-delà de 200 000 fichiers et dossiers parcourus, et ne détaille plus les fichiers après 32 Mio ou 400 000 lignes ;
- des dossiers imbriqués sur plus de 128 niveaux ne sont pas suivis ;
- le dernier commit de chaque fichier n'est plus affiché dans un dossier de plus de 5 000 éléments, ou si le trouver prend plus de 2 secondes ;
- les commandes Git que le serveur lance lui-même (fusion, éditeur, suggestions) sont mesurées avant de partir, s'arrêtent après 2 minutes et, sous Linux, n'ont pas plus de 1 Gio de mémoire. Un rebase porte sur 500 commits au plus ;
- seuls les branches et les tags se poussent : une autre référence peut changer ce que Git lit à la place d'un commit ;
- le corps d'une requête Git n'est lu qu'une fois l'accès accordé. Il est abandonné s'il n'arrive plus rien pendant une minute ;
- un push déplace au plus 5 000 branches et tags. Un dépôt en a 20 000 au plus : au-delà, on ne peut plus en créer ;
- 16 lectures de dépôts au plus avancent en même temps. Les suivantes attendent 30 secondes, puis reçoivent une réponse 503.

### Clones et pushs simultanés

Un clone est envoyé au fil de l'eau, sans être gardé en mémoire, et sa place reste prise jusqu'à ce que son client l'ait reçu.

| | En même temps pour l'instance | Pour un même client |
|---|---|---|
| Clones et fetchs, avec un compte ou un jeton | 32 | 8 |
| Clones et fetchs sans compte | 16 | 8 |
| Pushs | 8 | 3 |

Les suivants attendent une minute, puis reçoivent une réponse 503. Un client est un compte, un jeton de runner ou, sans compte, une adresse IP. Lire un dépôt public ne demande pas de compte : ces clones comptent donc par adresse, même quand Git envoie un jeton. Derrière un proxy, renseignez `TRUSTED_PROXY_CIDRS`, sinon tous partagent une seule adresse.

Sous Linux, chaque processus Git qui sert un clone ou reçoit un push a au plus 2 Gio de mémoire. Donnez au conteneur une limite de mémoire adaptée à la taille de vos dépôts.

### Disque presque plein

Quand il reste moins d'un vingtième du disque de stockage, avec un maximum de 5 Gio, le serveur refuse les pushs (réponse 507), les fichiers de version et les artefacts (réponse 503). Le reste continue. Surveillez la place libre dans **Admin**, et réglez au besoin une taille maximale par dépôt et un nombre de dépôts par personne : voir [Quotas des dépôts](/docs/administration/reglages#quotas-des-dépôts). Il n'y en a pas par défaut.

### Pipelines, journaux et groupes

Un·e Contributeur·rice écrit le fichier de pipeline de sa branche. Le nombre de jobs, la taille des journaux et celle des rapports ont donc aussi des limites : elles sont dans la [référence du fichier](/docs/ci-cd/reference-yaml#limites) et sur la page des [rapports](/docs/ci-cd/rapports). Les groupes s'imbriquent sur 20 niveaux au plus.

Un job s'arrête après 6 heures. Sur Kubernetes, il a 20 Gio de disque. Le reste se règle : [variables du serveur](/docs/administration/configuration#tableau-des-variables) pour Kubernetes, [variables du runner](/docs/ci-cd/runners-docker#configurer-et-lancer) pour Docker. Les jobs en attente sont servis à tour de rôle entre les dépôts : celui qui en a le moins en cours passe d'abord.

### Textes et listes

Un titre a au plus 255 caractères, une description, un commentaire ou une page de wiki 262 144, et un ticket ou une demande de fusion 2 500 commentaires. L'API donne les longues listes [par pages de 500](/docs/api/introduction#volumes-et-pagination).

## Clés d'accès et PUBLIC_URL

Une clé d'accès est liée à l'origine de `PUBLIC_URL`, c'est-à-dire à l'hôte et au schéma. Changer l'hôte invalide les clés déjà enregistrées. Elles ne fonctionnent que si `PUBLIC_URL` est en HTTPS (ou en `http://localhost`) sur un nom de domaine : avec une adresse IP, ou en `http://` sur un autre hôte, elles sont indisponibles. La connexion par application d'authentification reste possible dans tous les cas.

## Journal d'audit

Les événements de sécurité (connexions réussies et échouées, ajout ou retrait de facteurs, accès Git refusés, jetons et runners créés, changement d'adresse e-mail, actions d'administration : réinitialisations, changement de droits, suppression de compte) sont enregistrés dans la base. Un·e administrateur·rice les consulte, les filtre et les exporte dans **Admin**, **Journal d'audit**. La liste des événements est dans [Utilisateur·rices et invitations](/docs/administration/utilisateurs#le-journal-daudit). Un nom saisi est coupé à 100 caractères. Les refus (connexion, second facteur, accès Git) sont gardés 90 jours, les autres événements sans limite.

## Pages publiques et ce qu'elles exposent

Les pages publiques ne montrent que les dépôts marqués **publics**, par une API en lecture seule qui prend une décision d'autorisation unique à chaque requête. Un dépôt privé, un dépôt inconnu et un dépôt masqué parce que les pages sont désactivées reçoivent exactement la même réponse « introuvable » : rien ne révèle l'existence d'un dépôt privé. Les groupes ne sont jamais publics. Les tickets, demandes de fusion, pipelines et réglages ne sont jamais exposés. Le wiki d'un dépôt public n'a pas de page publique, mais [il se clone sans compte](/docs/utilisation/wikis).

Un·e visiteur·euse voit ce qu'un `git clone` anonyme révèle déjà, en particulier les noms et adresses e-mail des auteur·rices de commits et les noms de tous les tags : la liste est dans [Pages publiques](/docs/utilisation/pages-publiques#ce-qui-est-tout-de-même-visible). Si cela vous gêne, rendez le dépôt privé ou désactivez les pages publiques (**Admin**, **Réglages**, **Sécurité**). Désactivées, elles refusent aussi le clonage anonyme, avec la même réponse 401 qu'un dépôt privé ; les utilisateur·rices authentifié·es lisent toujours les dépôts publics.

Le référencement par les moteurs de recherche est désactivé par défaut : tant que vous ne l'activez pas, les réponses portent `X-Robots-Tag: noindex, nofollow` et `robots.txt` interdit tout.

## HTTPS

Servez toujours FerrisGit en HTTPS en production. Sans lui, mots de passe, codes, sessions et jetons Git (envoyés en HTTP Basic) transitent en clair. FerrisGit ne gère pas TLS : c'est le rôle de votre reverse proxy ou de votre contrôleur d'entrée (voir [Installation](/docs/administration/installation)). Il n'envoie pas d'en-tête `Strict-Transport-Security` : ajoutez-le au niveau du proxy.

## Inscription libre

Si vous l'activez, n'importe qui peut demander un compte. Il ne devient utilisable qu'après avoir suivi le lien envoyé à son adresse e-mail, ce qui vérifie l'adresse sans filtrer les personnes : toute adresse que quelqu'un lit peut ouvrir un compte. Un compte jamais activé est supprimé 7 jours après sa création, ce qui limite la durée pendant laquelle quelqu'un peut réserver le nom ou l'adresse d'un tiers ; cette personne reçoit au plus un e-mail de rappel par jour pendant ce temps. Le compte n'a aucun droit particulier, mais il peut créer des dépôts et, si vous avez des runners, déclencher des pipelines qui s'exécutent sur votre infrastructure. Gardez-la désactivée (c'est le défaut) sauf si c'est le but de l'instance.

## Signaler une vulnérabilité

N'ouvrez pas de ticket public. Utilisez le signalement privé de GitHub : dans le dépôt FerrisGit, onglet **Security**, puis **Report a vulnerability**.

## Liste de contrôle de durcissement

- `JWT_SECRET` et `SETTINGS_ENCRYPTION_KEY` générés aléatoirement, jamais les valeurs de `.env.example` (le serveur refuse ce `JWT_SECRET`), et sauvegardés à part.
- Mot de passe PostgreSQL fort, base non exposée (`docker-compose.override.yml` la publie sur le port 5435 de la machine : supprimez-le sur un serveur).
- Instance en HTTPS, avec `PUBLIC_URL` à l'adresse HTTPS exacte ; port 8080 non exposé directement (`127.0.0.1:8080:8080` derrière un proxy local).
- `TRUSTED_PROXY_CIDRS` limité à votre proxy, ou vide si le serveur est joint directement.
- Mot de passe de l'administrateur·rice de départ changé, adresse e-mail réelle renseignée, variables `FERRISGIT_BOOTSTRAP_ADMIN_*` retirées de la configuration.
- Au moins deux super-administrateur·rices, chacun avec ses codes de secours rangés. Voir [Utilisateur·rices et invitations](/docs/administration/utilisateurs).
- Serveur SMTP configuré et testé, pour que les alertes de sécurité (mot de passe changé, double authentification modifiée) arrivent aux utilisateur·rices.
- Inscription libre désactivée, sauf besoin explicite.
- Pages publiques et référencement réglés selon votre besoin ; dépôts sensibles en privé.
- Runners [sur la machine](/docs/ci-cd/runners-machine#ce-quun-job-peut-atteindre) réservés à des dépôts dont tous·tes les Contributeur·rices sont de confiance : rien n'y isole un job.
- Jetons de runner et jeton d'enregistrement traités comme des secrets ; runners inutilisés supprimés.
- Jeton d'enregistrement des runners créé avec **Générer un jeton**, pas choisi à la main.
- Branches qui déploient protégées. Un·e Contributeur·rice peut créer un tag, mais pas en déplacer ni en supprimer un. Avant de lancer le job manuel d'une pipeline de tag, vérifiez sur quel commit elle tourne.
- Sur Kubernetes, Pods de jobs dans un [namespace à eux](/docs/ci-cd/kubernetes#namespace), avec la [politique réseau](/docs/administration/deploiement-kubernetes#le-réseau-des-jobs) que crée le chart (ou la vôtre) et un `appIngressFrom` renseigné.
- `kubernetesExecutor.enabled` laissé à `false` dans le chart si vous n'utilisez que des runners.
- Quotas des dépôts réglés si l'inscription est libre.
- Binaires de `fgit` et du runner vérifiés après leur téléchargement : `gh attestation verify <fichier> --repo Masmarino/FerrisGit` dit s'ils viennent bien de la CI du projet. Les versions 0.1.9 et antérieures n'ont pas d'attestation.
- Limite de taille de push et limite de mémoire du conteneur cohérentes entre elles.
- Sauvegardes de la base et du stockage planifiées, et une restauration testée. Voir [Sauvegardes et mises à jour](/docs/administration/sauvegardes-et-mises-a-jour).
- Version épinglée, et lecture des notes de version avant chaque mise à jour.
- Reverse proxy qui met les requêtes en tampon et limite les connexions par client.
- Alerte sur la place libre du disque de stockage.
- Consultation occasionnelle du journal d'audit (`LoginFailed`, `GitAccessDenied`, `MfaResetByAdmin`).

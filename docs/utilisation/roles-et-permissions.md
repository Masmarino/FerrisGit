# Rôles et permissions

FerrisGit a trois rôles, du moins au plus puissant : **Lecteur·rice**, **Contributeur·rice** et **Mainteneur·euse**. Chacun inclut les droits du précédent. Un rôle s'accorde sur un dépôt (on parle alors de collaborateur·rice) ou sur un groupe (on parle de membre).

## Ce que permet chaque rôle sur un dépôt

| Action | Lecteur·rice | Contributeur·rice | Mainteneur·euse |
|---|---|---|---|
| Parcourir les fichiers, les commits, les branches, les tags | oui | oui | oui |
| Cloner et récupérer (`git clone`, `git fetch`) | oui | oui | oui |
| Lire tickets, demandes de fusion, pipelines, wiki, releases publiées | oui | oui | oui |
| Étoiler le dépôt | oui | oui | oui |
| Pousser (`git push`), y compris sur le wiki | non | oui | oui |
| Créer des tickets, les commenter, les modifier, les assigner, les fermer, déplacer les cartes du kanban | non | oui | oui |
| Créer, modifier et fermer une demande de fusion, la commenter, la relire, l'approuver, appliquer une suggestion | non | oui | oui |
| Annuler une pipeline | non | oui | oui |
| Relancer une pipeline ou un job échoué | non | oui | oui |
| Lancer une pipeline à la main, ou un job à lancer à la main | non | oui | oui |
| Relancer, lancer une pipeline ou un job à la main sur une branche protégée | non | non | oui |
| Créer et modifier étiquettes et jalons | non | oui | oui |
| Modifier une page du wiki | non | oui | oui |
| **Fusionner** une demande de fusion | non | non | oui |
| Supprimer une page du wiki | non | non | oui |
| Créer, modifier et supprimer des releases, y compris leurs fichiers joints ; supprimer un tag ; voir les brouillons | non | non | oui |
| Réglages du dépôt : pipeline, approbations requises, méthode de fusion par défaut, variables CI/CD, planifications, branches protégées | non | non | oui |
| Créer une branche protégée qui n'existe pas encore | non | non | oui |
| Webhooks | non | non | oui |
| [Runners](/docs/ci-cd/runners-docker#à-qui-sert-un-runner) du dépôt, et refus de ceux de l'instance | non | non | oui |
| Gérer les collaborateur·rices | non | non | oui |
| Déplacer ou supprimer un tag existant, avec Git ou l'interface | non | non | oui |
| Renommer le dépôt | non | non | oui |
| Transférer ou supprimer un dépôt de groupe | non | non | oui |
| Transférer ou supprimer un dépôt personnel | non | non | propriétaire seulement |

Quelques précisions :

- L'onglet **Réglages** du dépôt n'apparaît que pour les propriétaires et les Mainteneur·euses.
- Un·e Lecteur·rice lit les tickets et leurs commentaires, mais ne peut ni ouvrir un ticket ni commenter : l'interface et l'API demandent toutes deux le rôle Contributeur·rice. Sur un dépôt public, c'est aussi le cas des utilisateur·rices connecté·es qui n'ont pas de rôle.
- Une personne ne peut être assignée à un ticket que si elle est au moins Contributeur·rice sur le dépôt, directement ou par un groupe.
- L'interface n'affiche que les boutons que le serveur accepterait : par exemple, **Fusionner** n'apparaît que pour les propriétaires et les Mainteneur·euses.
- Un·e Contributeur·rice peut pousser sur n'importe quelle branche qui n'est pas protégée. Pour imposer une relecture sur la branche principale, protégez-la (voir [Branches protégées](/docs/utilisation/cloner-et-pousser#branches-protégées)) : plus personne n'y pousse directement, Mainteneur·euses compris, et ses changements passent par une demande de fusion. Réglez aussi **Approbations requises avant fusion** et ne donnez le rôle Mainteneur·euse qu'aux personnes qui fusionnent.

## Le propriétaire d'un dépôt personnel

Sur un dépôt personnel, la personne qui l'a créé est « Propriétaire ». Elle a tous les droits d'un·e Mainteneur·euse, sans qu'on ait à les lui accorder. Elle seule peut le transférer ou le supprimer. Elle ne peut pas être ajoutée comme collaborateur·rice de son propre dépôt.

Sur un dépôt de groupe, la personne qui l'a créé n'a aucun droit de plus : seuls comptent les rôles du groupe et ceux accordés directement sur le dépôt.

## Dépôts publics

Un dépôt public donne le rôle Lecteur·rice à tout·e utilisateur·rice connecté·e de l'instance, sans être collaborateur·rice. Les visiteur·euses sans compte peuvent aussi le lire si les [pages publiques](/docs/utilisation/pages-publiques) sont activées. La liste des collaborateur·rices d'un dépôt public reste visible des seuls membres qui ont un rôle explicite.

## Rôles de groupe

Un rôle donné sur un groupe vaut pour le groupe, ses sous-groupes et tous leurs dépôts.

| Action | Lecteur·rice | Contributeur·rice | Mainteneur·euse |
|---|---|---|---|
| Voir le groupe, ses sous-groupes, ses dépôts et ses membres | oui | oui | oui |
| Droits sur les dépôts du groupe | ceux d'un·e Lecteur·rice | ceux d'un·e Contributeur·rice | ceux d'un·e Mainteneur·euse |
| Créer des étiquettes et des jalons au niveau du groupe | non | oui | oui |
| Créer un sous-groupe ou un dépôt dans le groupe | non | non | oui |
| Ajouter, retirer, changer le rôle d'un membre | non | non | oui |
| Gérer les collaborateur·rices des dépôts du groupe | non | non | oui |
| Gérer les [runners](/docs/ci-cd/runners-docker#à-qui-sert-un-runner) du groupe | non | non | oui |
| Supprimer le groupe (s'il est vide) | non | non | oui |

### Règles de calcul

- Le rôle effectif est **le plus élevé** de tous ceux que vous avez : sur le groupe, sur ses groupes parents, et directement sur le dépôt.
- Un rôle plus bas sur un sous-groupe ne réduit jamais un rôle hérité d'un groupe parent.
- Un groupe garde toujours au moins un·e Mainteneur·euse dans sa hiérarchie : le dernier ne peut être ni retiré ni rétrogradé.
- Quand vous créez un groupe, vous en devenez Mainteneur·euse.

## Donner un rôle

### Sur un dépôt

1. Ouvrez le dépôt, puis **Réglages**, puis **Collaborateur·rices**.
2. Dans **Ajouter un·e collaborateur·rice**, saisissez le nom d'utilisateur·rice (cette personne doit déjà avoir un compte), choisissez le rôle (Contributeur·rice par défaut) et validez.
3. Pour changer un rôle, utilisez la liste déroulante de la ligne. **Retirer** (icône corbeille) supprime l'accès, sauf si le dépôt est public ou si la personne a un rôle par un groupe.

La personne reçoit une notification dans l'application quand elle est ajoutée, quand son rôle change et quand elle est retirée. Ces changements déclenchent aussi les [webhooks](/docs/utilisation/webhooks) du dépôt.

Pour un dépôt de groupe, le plus simple est de gérer les accès par les membres du groupe, ce qui couvre aussi tous les dépôts qu'il contient.

### Sur un groupe

Ouvrez le groupe, puis **Membres**, et utilisez **Ajouter un·e membre** (nom d'utilisateur·rice et rôle). Voir [Dépôts et groupes](/docs/utilisation/depots-et-groupes#groupes).

## Administrateur·rices

Le rôle de **Super-administrateur·rice** gère l'instance (utilisateur·rices, réglages, runners), mais ne donne aucun accès au contenu des dépôts : un·e administrateur·rice lit un dépôt privé seulement avec un rôle sur ce dépôt. Voir [Utilisateur·rices et invitations](/docs/administration/utilisateurs).

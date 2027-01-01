# Tickets, étiquettes et jalons

Les tickets suivent les bugs, les idées et les tâches d'un dépôt. Les étiquettes les classent, les jalons les regroupent autour d'une échéance, et le tableau kanban montre leur avancement. L'interface les appelle « labels » et « milestones ». Tout se trouve dans l'entrée **Tickets** du menu du dépôt, sauf les étiquettes et les jalons, qui se gèrent dans **Réglages**.

## Qui peut faire quoi

| Action | Rôle minimum |
|---|---|
| Voir les tickets et lire les commentaires | Lecteur·rice |
| Créer un ticket, commenter | Contributeur·rice |
| Modifier un ticket, changer son état, le fermer ou le rouvrir | Contributeur·rice |
| Assigner, poser des étiquettes ou un jalon | Contributeur·rice |
| Gérer les types de tickets | Mainteneur·euse |
| Créer, supprimer des étiquettes et des jalons | Contributeur·rice (API), Mainteneur·euse (interface) |

Sur un dépôt public, tout·e utilisateur·rice connecté·e est Lecteur·rice : ce rôle lit les tickets, mais ne peut ni en ouvrir ni les commenter. Pour cela, il faut le rôle Contributeur·rice sur le dépôt ou sur son groupe. Voir [Rôles et permissions](/docs/utilisation/roles-et-permissions).

## Créer et suivre un ticket

**Nouveau ticket** demande un **Titre** (obligatoire), une **Description** (facultative) et un **Type**. Le type décide du reste du formulaire : le **Ticket parent** possible, les champs à remplir et le texte de départ de la description. Voir [Types de tickets](#types-de-tickets).

La description s'écrit telle qu'elle s'affichera. Les boutons au-dessus du texte mettent en forme la sélection : titres, gras, italique, barré, code, lien, listes à puces, numérotées ou de tâches, citation et bloc de code. Les signes du Markdown marchent aussi à la frappe : `- ` commence une liste, `# ` un titre, et <code>```</code> suivi d'Entrée un bloc de code. Dans une liste, Tab crée une sous-liste et Maj+Tab en sort.

Sur téléphone, le formulaire occupe tout l'écran. Les boutons de mise en forme restent en bas, au-dessus du clavier, et défilent sur le côté. La croix ferme sans enregistrer.

La description reste enregistrée en Markdown : l'API et `fgit` la lisent et l'écrivent comme avant. Quand elle contient quelque chose que l'éditeur perdrait, du HTML par exemple, elle se modifie directement en Markdown.

Chaque ticket reçoit un numéro propre au dépôt (`#1`, `#2`…), qui sert dans son adresse. Sa page montre en haut son état, son type, le ticket dont il fait partie et sa date d'ouverture, puis la description et les commentaires (Markdown). Un panneau latéral réunit **Assigné·e**, **Champs**, **Ticket parent**, **Labels**, **Milestone** et **Participant·es**. Le bouton **Fermer le ticket** devient **Rouvrir le ticket** quand il est fermé.

**Modifier**, en haut de la page du ticket, change son titre, sa description, son type, son parent et ses champs dans la même fenêtre qu'à la création. Le reste du ticket ne bouge pas, et le bouton n'apparaît qu'à partir du rôle Contributeur·rice.

## Types de tickets

Cinq types existent d'office : **Bug**, **Fonctionnalité**, **Tâche**, **Epic** et **Sous-tâche**. Un dépôt ou un groupe peut les modifier, les désactiver et en créer d'autres.

### Trois niveaux

| Niveau | Rôle | Parent |
|---|---|---|
| Epic | Regroupe des tickets | Aucun |
| Ticket | Le travail de tous les jours | Un epic, facultatif |
| Sous-tâche | Une étape d'un ticket | Un ticket, obligatoire |

La page d'un epic liste ses tickets, celle d'un ticket ses sous-tâches, avec la part déjà fermée. **Ajouter un ticket** ou **Ajouter une sous-tâche** en crée un directement à cet endroit. Le panneau **Ticket parent** déplace un ticket existant. Fermer le dernier ticket d'un epic ne ferme pas l'epic.

Un ticket qui en contient d'autres ne peut changer de type qu'au même niveau.

### Gérer les types

Dans un dépôt : **Réglages**, puis **Types de tickets**. Dans un groupe : le bouton **Types de tickets** de sa page. Les types d'un groupe valent pour tous les dépôts du groupe et de ses sous-groupes. Il faut le rôle Mainteneur·euse.

- **Nouveau type** : un nom, un niveau, une description, une icône, une couleur, des champs et un modèle de description. Le niveau ne change plus ensuite.
- Le crayon modifie un type. Sur un type hérité, il en crée une version propre au dépôt ou au groupe ; **Revenir au type d'origine** la retire.
- L'ordre des lignes est celui des menus. Il se change en glissant une ligne, ou avec son menu, qui marche au clavier.
- **Choisir par défaut** désigne le type d'un nouveau ticket.
- **Désactiver** retire un type des nouveaux tickets. Ceux qui l'ont le gardent.
- **Supprimer** un type qui a des tickets demande lequel ils prennent à la place. Les valeurs des champs que ce dernier n'a pas sont perdues.
- **Rétablir les réglages hérités** revient à l'ordre, aux types désactivés et au type par défaut du groupe, ou à ceux de FerrisGit. Les types créés restent.

### Champs

Un type peut avoir ses propres champs, 30 au plus : texte, nombre, date, liste de choix, case à cocher ou lien. Un champ **obligatoire** empêche d'enregistrer le ticket tant qu'il est vide. Les tickets ouverts avant son ajout restent tels quels jusqu'à leur prochaine modification. La nature d'un champ enregistré ne change plus.

Les champs remplis s'affichent dans le panneau **Champs** du ticket. Ils ne servent pas encore à filtrer ni à chercher.

### Modèle de description

Le modèle d'un type remplit la description d'un nouveau ticket. Changer de type change de modèle, sauf si vous avez déjà écrit quelque chose.

### Déplacer un dépôt

Un dépôt déplacé dans un autre groupe perd les types de l'ancien. Ses tickets restent, sous le nom de la clé de leur type, jusqu'à ce que vous leur en donniez un autre.

## États

Un ticket a quatre états : **À faire**, **En cours**, **En revue**, **Terminé**. Les trois premiers sont des tickets ouverts. **Terminé** équivaut à fermé, et inversement, sauf pour les notifications (voir plus bas) :

- fermer un ticket le passe à **Terminé** et enregistre la date de fermeture ;
- le rouvrir le remet à **À faire** ;
- déplacer un ticket vers une autre colonne que **Terminé** efface sa date de fermeture.

On ne peut fermer qu'un ticket ouvert, et rouvrir qu'un ticket fermé.

## Tableau kanban

**Vue kanban** (en haut de la liste) affiche une colonne par état. Un·e Contributeur·rice change l'état d'un ticket en glissant sa carte vers une autre colonne (sur tactile, après un appui d'un quart de seconde), ou avec le menu de la carte, **Déplacer le ticket #N vers**, qui fonctionne aussi au clavier. Les lecteur·rices voient le tableau sans pouvoir le modifier.

Une carte indique le type, le numéro, la personne assignée, le titre, le ticket parent, les étiquettes, le jalon et le nombre de commentaires. Celle d'un epic montre aussi la part de ses tickets déjà fermée. L'ordre des cartes dans une colonne n'est pas enregistré : seul le changement de colonne l'est. Si l'enregistrement échoue, la carte revient à sa place.

## Liste, filtres et recherche

La liste a deux onglets, **Ouverts** et **Fermés**, avec leur nombre. Le panneau de droite propose :

- **Recherche** : filtre sur le **titre** (sans tenir compte de la casse). Elle ne regarde ni la description ni les commentaires ;
- **Trier** par date de création (plus récents d'abord par défaut) ou par titre, en croissant ou décroissant ;
- **Type** : garde les tickets d'un type ;
- **Labels** : garde les tickets qui portent au moins une des étiquettes choisies ;
- **Milestone** : garde les tickets d'un jalon.

**Réinitialiser** efface les filtres. Le tableau kanban a les mêmes filtres de recherche, de type, d'étiquettes et de jalon ; il ne reprend pas ceux de la liste. La liste est paginée par 25. Pour chercher dans les titres et les descriptions de tous vos dépôts, utilisez la [recherche globale](/docs/utilisation/notifications-et-recherche).

## Assignation

Le bouton **M'assigner** (dans la page du ticket, ou dans le menu de la liste) vous place comme responsable. Le panneau **Assigné·e** montre une seule personne.

L'interface ne permet que de s'assigner soi-même ; l'API accepte un·e autre utilisateur·rice, ou `null` pour retirer l'assignation. La personne assignée doit avoir au moins le rôle Contributeur·rice sur le dépôt, que ce rôle soit accordé directement ou hérité d'un groupe. Un·e Lecteur·rice ne peut pas être assigné.

L'assigné est notifié, sauf s'il s'assigne lui-même.

## Étiquettes

Une étiquette a un nom et une couleur. Dans **Réglages > Labels**, saisissez un nom, choisissez une couleur dans la palette (douze couleurs) et cliquez sur **Créer le label**. Le bouton de suppression demande de retaper le nom, et retire l'étiquette de tous les tickets et demandes de fusion qui l'utilisent.

Une étiquette dont le nom contient `/`, comme `Priorité/Haute`, fait partie d'un ensemble : `Priorité` s'affiche à part, devant la valeur. Un ticket ou une demande de fusion n'en porte qu'une par ensemble. Ajouter `Priorité/Basse` retire `Priorité/Haute`.

- C'est le dernier `/` qui compte : `Équipe/Serveur/API` est la valeur `API` de l'ensemble `Équipe/Serveur`.
- Les majuscules ne comptent pas : `priorité/haute` et `Priorité/Basse` sont du même ensemble.
- Avec une espace avant ou après, comme dans `UI / UX`, le `/` ne sépare rien.
- Un ticket qui portait déjà deux étiquettes d'un même ensemble les garde jusqu'à ce qu'on lui en ajoute une autre de cet ensemble.

Les étiquettes d'un dépôt se posent sur ses tickets et ses [demandes de fusion](/docs/utilisation/merge-requests) (sélecteur **Labels** du panneau latéral). L'API permet aussi des étiquettes de groupe, utilisables par tous les dépôts du groupe et de ses sous-groupes, mais l'interface ne propose que celles du dépôt. L'interface ne permet pas de renommer une étiquette (l'API le permet).

## Jalons

Un jalon a un titre, une date d'échéance facultative et un état, ouvert ou fermé. Dans **Réglages > Milestones**, **Créer le milestone** enregistre un titre et une échéance. La liste indique **Ouvert** ou **Fermé**, et **En retard** quand l'échéance est passée. Supprimer un jalon le retire des tickets et demandes de fusion concernés, après confirmation.

L'interface ne permet pas de fermer ni de modifier un jalon : l'état « fermé » ne se pose que par l'API. Comme pour les étiquettes, un jalon de groupe n'existe que par l'API.

Un ticket ou une demande de fusion n'a qu'un jalon, choisi dans son panneau latéral.

## Réactions

Sous la description et sous chaque commentaire, le bouton au visage ajoute une réaction : 👍 👎 😄 🎉 😕 ❤️ 🚀 👀. Cliquer sur une réaction déjà posée y ajoute la vôtre, ou la retire. Le survol montre qui a réagi. Toute personne qui peut lire le ticket peut réagir, et personne n'est notifié. Les [demandes de fusion](/docs/utilisation/merge-requests) ont les mêmes réactions.

## Mentions et liens

Dans la description ou un commentaire d'un ticket ou d'une demande de fusion :

- `@nom` mentionne une personne et la notifie, si elle peut lire le dépôt. Les majuscules ne comptent pas. Modifier une description ne notifie que les personnes ajoutées, et les mentions au-delà de la vingtième ne notifient personne ;
- `#12` devient un lien vers le ticket 12 du même dépôt. Les notes d'une release ont aussi ces liens.

Dans du code, entre accents graves, ces textes restent du texte.

### Fermer un ticket depuis un commit ou une demande de fusion

Un mot-clé suivi d'un numéro ferme le ticket : `closes #12`. Les mots-clés sont `close`, `closes`, `closed`, `fix`, `fixes`, `fixed`, `resolve`, `resolves` et `resolved`, sans égard aux majuscules. Un seul suffit pour plusieurs tickets : `fixes #3, #4 and #5`.

Le ticket se ferme :

- quand un commit dont le message le dit arrive sur la branche par défaut, par une poussée ou par une fusion ;
- quand une demande de fusion dont le titre ou la description le dit est fusionnée dans la branche par défaut.

Le ticket est fermé au nom de la personne qui pousse ou qui fusionne. Trois cas ne ferment rien :

- la première poussée de la branche par défaut : l'historique d'un dépôt importé parle des tickets d'un autre outil ;
- un `#12` sans mot-clé, ou vers un autre dépôt (`equipe/projet#12`) ;
- au-delà de 250 commits dans une même poussée, les plus anciens. Une poussée ou une fusion ferme 50 tickets au plus.

### Qui est prévenu

Sans mention, les personnes concernées sont aussi prévenues (voir [Notifications et recherche](/docs/utilisation/notifications-et-recherche)) :

- l'auteur·rice et l'assigné d'un ticket quand quelqu'un le commente ;
- l'auteur·rice quand quelqu'un d'autre ferme son ticket, avec le bouton, depuis un commit ou en déplaçant sa carte vers **Terminé** ;
- l'assigné quand on lui attribue un ticket.

Les [webhooks](/docs/utilisation/webhooks) peuvent aussi signaler ces trois événements. Les routes sont décrites dans [l'API des tickets](/docs/api/tickets).

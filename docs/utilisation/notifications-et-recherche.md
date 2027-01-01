# Notifications et recherche

Trois outils aident à suivre l'activité et à retrouver quelque chose : les notifications de la cloche, la recherche globale de la barre du haut, et le tableau de bord de la page **Accueil**.

## Notifications

Les notifications sont internes à FerrisGit : FerrisGit n'envoie pas d'e-mail pour l'activité des dépôts. Elles sont personnelles et ne concernent que des actions faites par d'autres. Vous ne vous notifiez jamais vous-même.

### Ce qui en déclenche une

| Vous êtes… | Notification quand… |
|---|---|
| Auteur·rice d'une demande de fusion | quelqu'un la commente, l'approuve, demande des changements, la fusionne ou la ferme |
| Assigné à un ticket | on vous l'assigne |
| Auteur·rice ou assigné d'un ticket | quelqu'un d'autre le commente |
| Auteur·rice d'un ticket | quelqu'un d'autre le ferme |
| Personne qui peut lire le dépôt | quelqu'un vous [mentionne](/docs/utilisation/tickets) avec `@votre-nom` dans un ticket, une demande de fusion ou un commentaire. Cette notification remplace alors celle du commentaire |
| Collaborateur·rice d'un dépôt | on vous ajoute, on change votre rôle ou on vous retire |
| Personne dont l'action a lancé une pipeline (poussée, fusion) | cette pipeline échoue |
| Mainteneur·euse d'un dépôt | un de ses [miroirs](/docs/utilisation/miroirs), qui marchait, n'arrive plus à pousser |

Une revue répétée à l'identique (même avis, même commit) ne génère pas de nouvelle notification. L'ouverture d'un ticket ou d'une demande de fusion ne notifie que les personnes mentionnées. Il n'existe pas de réglage pour désactiver certaines notifications.

### La cloche

La cloche en haut à droite affiche le nombre de notifications non lues, mis à jour toutes les 20 secondes. En l'ouvrant, vous voyez vos 50 dernières notifications, les non lues en évidence. Cliquer sur l'une la marque comme lue et vous amène à la page concernée (demande de fusion, ticket, pipeline, réglages des collaborateur·rices, ou liste de vos dépôts si vous avez été retiré·e). **Tout marquer comme lu** vidu compteur.

> **Note** : le lien d'une notification est construit à partir du nom du propriétaire du dépôt et du nom du dépôt. Pour un dépôt de groupe, il peut mener à un dépôt personnel de même nom du·de la créateur·rice, ou à une page introuvable.

## Recherche globale

**Rechercher ou aller à…**, en haut de chaque page, s'ouvre aussi avec ⌘K (Ctrl K hors de macOS) ou `/`. La fenêtre propose les derniers dépôts ouverts, les pages du dépôt courant, celles du menu et des actions comme **Nouveau ticket**. Pendant la frappe, après une courte pause, elle cherche aussi dans quatre catégories :

| Catégorie | Ce qui est comparé | Où |
|---|---|---|
| **Dépôts** | le nom et la description | les dépôts visibles par vous |
| **Tickets** | le titre et la description | les dépôts visibles par vous |
| **Demandes de fusion** | le titre et la description | les dépôts visibles par vous |
| **Utilisateur·rices** (administrateur·rices seulement) | le nom d'utilisateur·rice | tous les comptes |

Les dépôts visibles sont ceux que vous possédez, ceux où vous êtes collaborateur·rice ou membre d'un groupe, et tous les dépôts publics. Un résultat est un lien vers le dépôt, le ticket, la demande ou la fiche du compte.

La recherche ne porte pas sur le contenu des fichiers, les messages de commit, les commentaires, les pages de wiki ni les releases.

### Comment les mots sont compris

- Les mots sont comparés en entier, sans racine ni synonymes : `widget` ne trouve pas `widgets`, et `widg` ne trouve rien. La casse est ignorée, mais pas les accents.
- Plusieurs mots : tous doivent être présents. `crash startup` trouve un ticket qui contient les deux.
- Une expression entre guillemets (`"crash au démarrage"`) cherche ces mots à la suite.
- `or` entre deux mots accepte l'un ou l'autre, et un tiret devant un mot l'exclut (`widget -interne`).
- Les résultats sont triés par pertinence, un mot trouvé dans le titre ou le nom comptant plus qu'un mot trouvé dans la description.

La fenêtre affiche au plus 8 résultats par catégorie. **Rechercher « … » partout**, en bas de la liste, ouvre la page complète `/search?q=…`. Cette page montre les mêmes catégories, avec un onglet pour chacune, les statuts, les branches et les dates, mais le plafond de 8 par catégorie s'y applique aussi : « 8 premiers résultats affichés. Précisez la recherche pour affiner. »

Pour chercher dans le catalogue public sans compte, voir [Pages publiques](/docs/utilisation/pages-publiques).

## Tableau de bord

La page **Accueil** (« À traiter » dans le menu) montre ce qui dépend de vous, le plus rapide d'abord. Chaque élément a un bouton pour agir :

- **Fusionner** : votre demande, ou celle d'une autre personne déjà approuvée. Sa pipeline a réussi, il ne manque rien et votre rôle vous permet de fusionner. La fusion se fait sans quitter la page, avec la méthode du dépôt. En cas de conflit, la demande s'ouvre ;
- **Lancer** : un job manuel attend, dans la dernière pipeline d'une branche ou d'un tag, réussie depuis moins de 14 jours. Seul·es les Mainteneur·euses le voient ici ;
- **Relire** : une demande d'une autre personne attend votre avis, la plus courte d'abord. FerrisGit n'a pas de relecteur·rice désigné : toute demande ouverte de vos dépôts où vous n'avez pas donné d'avis y figure ;
- **Corriger** : votre demande a reçu une demande de changements, ou sa pipeline a échoué ;
- **Commencer** ou **Continuer** : un ticket vous est assigné. « Commencer » le passe en cours, puis l'ouvre.

Les points à côté d'une demande montrent où elle en est : sa pipeline, sa relecture, sa fusion. **Plus tard** met le premier élément en fin de liste jusqu'au lendemain, dans ce navigateur.

**En attente de l'équipe** réunit vos demandes et vos tickets qu'une autre personne doit faire avancer, et les demandes que leur auteur·rice doit d'abord corriger.

À droite, **Vos projets** montre quatre dépôts, vos favoris d'abord, avec un point par jour où quelqu'un a fait un commit depuis deux semaines. **Activité récente** reprend vos dernières notifications.

Le nombre d'éléments à traiter s'affiche aussi dans le menu de gauche, avec vos dépôts favoris en dessous.

Pour le contenu des éléments, voir [Demandes de fusion](/docs/utilisation/merge-requests) et [Tickets, étiquettes et jalons](/docs/utilisation/tickets). Les routes sont décrites dans [Webhooks et notifications](/docs/api/webhooks-et-notifications).

# Demandes de fusion

Une demande de fusion propose d'intégrer une branche (la source) dans une autre (la cible, en général la branche par défaut). Elle sert à relire le code, à en discuter ligne par ligne, puis à fusionner. Elle est accessible depuis l'entrée **Demandes de fusion** du menu du dépôt.

## Qui peut faire quoi

| Action | Rôle minimum |
|---|---|
| Voir la liste, la demande, ses commentaires, ses revues | Lecteur·rice |
| Créer une demande, commenter, répondre, résoudre un fil | Contributeur·rice |
| Approuver ou demander des changements | Contributeur·rice |
| Appliquer une suggestion, fermer une demande | Contributeur·rice |
| Modifier les étiquettes et le jalon | Contributeur·rice |
| Fusionner | Mainteneur·euse (ou propriétaire d'un dépôt personnel) |

Un·e Contributeur·rice peut fermer ou commenter n'importe quelle demande, pas seulement les siennes. Sur un dépôt public, tout·e utilisateur·rice connecté·e est Lecteur·rice : ce rôle lit la demande, mais ne peut pas la commenter. Les rôles sont détaillés dans [Rôles et permissions](/docs/utilisation/roles-et-permissions).

L'interface n'affiche le bouton **Fusionner** qu'aux propriétaires et aux Mainteneur·euses. Un·e Contributeur·rice voit l'état des approbations et peut approuver, commenter ou fermer, mais la fusion revient à un·e Mainteneur·euse.

## Créer une demande de fusion

Dans la liste, cliquez sur **Nouvelle demande de fusion** et remplissez :

- **Branche source** et **Branche cible** : toutes deux doivent exister et être différentes. La cible est préremplie avec la branche par défaut.
- **Titre** (obligatoire) et **Description** (facultative).

La branche source doit déjà avoir été poussée (voir [Cloner et pousser](/docs/utilisation/cloner-et-pousser)). La demande affiche les changements entre le point de départ commun des deux branches et la pointe de la source : les commits que la cible a ajoutés de son côté n'apparaissent pas.

La liste propose trois onglets (**Ouvertes**, **Fusionnées**, **Fermées**, avec leur nombre), une recherche sur le titre, un tri par date de création ou par titre, et des filtres par étiquette et par jalon. Elle est paginée par 25.

Le titre et la description ne se modifient pas dans l'interface actuelle (seule l'API le permet). En revanche, les étiquettes et le jalon se changent dans le panneau latéral de la vue d'ensemble.

## Lire et relire les changements

La page d'une demande a trois onglets :

- **Vue d'ensemble** : la description, la chronologie, le champ pour ajouter un commentaire, et un panneau latéral (**Approbations**, **Labels**, **Milestone**, **Auteur·rice**, **Participant·es**).
- **Modifications** : le diff fichier par fichier, sur une colonne (**Unifié**) ou avec l'ancienne version à gauche et la nouvelle à droite (**Côte à côte**). Les fichiers binaires sont signalés « Fichier binaire modifié. ». Seules les lignes changées, quelques lignes autour et les lignes commentées sont affichées : **Afficher tout le fichier** montre le reste. Un diff très long s'ouvre avec **Afficher le diff**.
- **Commits** : les commits que la branche source apporte, et combien de commits de la branche cible lui manquent.

Une barre en bas de la page rappelle ce qui manque avant la fusion et reprend les boutons **Approuver** et **Demander des changements**.

## Commentaires et fils de discussion

### Commentaire général

Dans la vue d'ensemble, écrivez dans **Ajouter un commentaire** puis cliquez sur **Commenter**. Les commentaires acceptent le Markdown, et des [réactions](/docs/utilisation/tickets) comme 👍, de même que la description.

### Commentaire en ligne

Dans l'onglet **Modifications**, passez sur une ligne : un bouton **+** apparaît dans la marge. Cliquez dessus pour commenter cette ligne. Pour commenter plusieurs lignes, appuyez sur le **+** et faites glisser jusqu'à la dernière ligne, du même côté et sans passer par-dessus des lignes masquées.

Vous ne pouvez commenter que des lignes présentes dans le diff, et sur l'ancienne ou la nouvelle version. Si la ligne a disparu entre-temps, l'envoi échoue et l'interface vous invite à recharger.

Chaque commentaire en ligne ouvre un **fil**. Les autres personnes répondent avec **Répondre** (un seul niveau : on répond au fil, pas à une réponse). Le fil porte les badges suivants :

- **Ouverte** ou **Résolue** : **Résoudre** marque le fil comme traité, **Rouvrir** annule. Un fil résolu se replie, avec un bouton **Afficher**. Résoudre est un choix humain : un fil non résolu n'empêche pas la fusion.
- **Périmée** : la ligne commentée n'a plus le même contenu dans le diff actuel (une poussée l'a modifiée). Le fil reste lisible, sans extrait de code.

### Suggestions

Sur la **nouvelle** version, le bouton **Proposer un remplacement** ajoute un champ « Contenu de remplacement », prérempli avec les lignes sélectionnées. Modifiez-le et envoyez : le fil porte alors un bloc **Suggestion de modification**.

Un·e Contributeur·rice peut cliquer sur **Appliquer la suggestion**. FerrisGit crée alors lui-même un commit sur la branche source :

- le message est « Apply suggestion from @nom », avec le nom et l'e-mail de la personne qui applique ;
- les lignes d'origine sont remplacées par le texte de la suggestion, tel quel. Conservez donc le retour à la ligne final, sinon la ligne suivante est collée à la dernière ligne proposée ;
- la suggestion est ensuite marquée « Suggestion appliquée dans » suivi du commit.

L'application échoue si la demande n'est plus ouverte, si la suggestion a déjà été appliquée, si la ligne ciblée a changé depuis (« outdated ») ou si la branche source a bougé pendant l'opération. Rechargez et réessayez. Comme la pointe de la branche change, les approbations déjà données deviennent obsolètes (voir plus bas). Une suggestion ne peut pas porter sur l'ancienne version, et seul le premier message d'un fil peut en contenir une.

## Revues : approbations et demandes de changements

Tout Contributeur·rice peut cliquer sur **Approuver** ou **Demander des changements**. Il n'y a pas de relecteur·rice désigné : n'importe quel Contributeur·rice convient. Chacun n'a qu'une revue par demande, qu'il remplace en en envoyant une nouvelle. L'auteur·rice d'une demande ne peut pas l'approuver, ni les personnes qui ont poussé sur sa branche source.

Une revue est liée à la pointe de la branche source au moment où elle est donnée. Si de nouveaux commits sont poussés, elle est marquée « obsolète, nouveaux commits » et ne compte plus. Si des commits arrivent pendant que vous lisez, votre revue ou votre fusion est refusée : rechargez la page pour les relire.

Le nombre d'approbations exigées se règle par dépôt, dans **Réglages > Pipeline**, carte **Demandes de fusion**, champ **Approbations requises avant fusion** (0 par défaut, ce qui signifie aucune exigence). Réglé sur 1 ou plus, la fusion est bloquée tant que :

- il n'y a pas assez d'approbations à jour (« N/M approbations requises. ») ;
- ou qu'une demande de changements à jour existe (« Des changements ont été demandés. »).

Le bouton **Fusionner** est alors grisé dans la page de la demande, et le serveur refuse aussi la fusion. Avec 0, aucune revue ne bloque, y compris une demande de changements.

## Fusionner

Le bouton **Fusionner** (page de la demande, ou menu de la ligne dans la liste) n'existe que pour les demandes ouvertes, et seulement pour les propriétaires et les Mainteneur·euses. Sur la page de la demande, une liste à côté du bouton choisit la méthode ; le menu de la liste utilise la méthode par défaut du dépôt.

| Méthode | Ce qui arrive sur la branche cible |
|---|---|
| **Commit de fusion** | Un commit à deux parents, intitulé « Merge branch 'source' into cible », signé « FerrisGit ». Les commits de la branche source gardent leur identifiant. |
| **Squash** | Un seul commit, sur la cible, qui contient tout le changement. Son message est le titre de la demande, suivi de sa description si elle en a une ; il est attribué à l'auteur·rice de la demande (FerrisGit en est le committer). |
| **Rebase** | Chaque commit de la branche source est rejoué, dans l'ordre, sur la cible, qui reste linéaire, sans commit de fusion. Chaque commit garde son auteur·rice, sa date et son message ; FerrisGit en est le committer, donc les identifiants changent. Si la cible n'a pas avancé, c'est une avance rapide : les commits gardent leur identifiant. Une branche source qui contient elle-même des commits de fusion ne peut pas être rebasée : choisissez une autre méthode. |

La méthode proposée en premier est celle du dépôt, réglée par un·e Mainteneur·euse dans **Réglages > Pipeline**, carte **Demandes de fusion** (**Commit de fusion** par défaut). Quelle que soit la méthode, la branche source n'est ni modifiée ni supprimée, et la chronologie indique une fusion par squash ou par rebase.

Après la fusion, la demande passe à **Fusionnée** et si l'intégration continue est activée sur le dépôt, une pipeline démarre sur le nouveau commit (voir [Premiers pas CI/CD](/docs/ci-cd/premiers-pas)).

Si le dépôt exige une pipeline réussie, la fusion attend que la pipeline de la demande, celle du dernier commit de la branche source, ait réussi ; la raison d'un refus s'affiche. Voir [Pipelines des demandes de fusion](/docs/ci-cd/premiers-pas#pipelines-des-demandes-de-fusion) et [Conditions de fusion](#conditions-de-fusion).

### Conditions de fusion

Le panneau **Conditions de fusion** de la page de la demande liste ce que la fusion exige, chaque condition remplie ou manquante, et le bouton **Fusionner** reste grisé tant qu'il en manque une. Le serveur applique les mêmes règles et, s'il refuse une fusion, dit lesquelles manquent. Les conditions viennent de deux endroits :

- les réglages du dépôt : **Approbations requises avant fusion** et **Exiger une pipeline réussie avant la fusion** ;
- les [branches protégées](/docs/utilisation/cloner-et-pousser#branches-protégées) qui couvrent la branche cible. Dans **Réglages > Branches protégées**, chaque règle peut exiger des **approbations requises** (s'ajoutant au réglage du dépôt : la plus grande valeur s'applique, et plusieurs règles qui couvrent la même branche se cumulent de la même façon) et des **vérifications requises**.

Une vérification est désignée par son nom. La pipeline de la demande fournit `pipeline` (l'état de toute la pipeline) et `pipeline/<job>` pour chacun de ses jobs, par exemple `pipeline/test`. Quand plusieurs [workflows](/docs/ci-cd/workflows#demandes-de-fusion) tournent sur la demande, `pipeline` réussit quand toutes leurs pipelines réussissent, et chaque workflow ajoute `workflow/<clé>` et `workflow/<clé>/<job>`. Seules comptent la pipeline et les relectures du commit actuel de la branche source : un nouveau push les remet à zéro. Une vérification qui n'a pas tourné, ou dont le nom ne correspond à rien, bloque la fusion. C'est le cas de `pipeline/<job>` quand les [`rules`](/docs/ci-cd/reference-yaml#rules) ont écarté ce job de la pipeline ; `pipeline` seule, elle, est satisfaite par une pipeline réussie sans aucun job.

Quand des approbations sont exigées, une relecture à jour qui demande des changements bloque aussi la fusion.

### Pipeline de la demande

Tant qu'elle est ouverte, la demande a sa pipeline, lancée sur la branche source fusionnée dans la cible, à la création puis à chaque nouveau commit de la branche source. Son état apparaît dans la liste des demandes et dans le panneau **Pipeline**, avec un lien vers la page de la pipeline.

### Conflits

Si Git ne peut pas fusionner automatiquement (ou, pour un rebase, rejouer l'un des commits), rien n'est écrit et la page affiche : « Conflits détectés. Mettez à jour la branche, puis réessayez. » FerrisGit ne résout pas les conflits dans l'interface. Fusionnez ou rebasez la cible dans votre branche en local, résolvez, poussez, puis relancez la fusion.

Si la branche cible a avancé pendant la fusion, celle-ci est refusée avec un message vous invitant à réessayer.

## Fermer une demande

**Fermer** abandonne la demande sans fusionner. Une demande fermée ne peut pas être rouverte : créez-en une nouvelle.

## Chronologie

La vue d'ensemble liste dans l'ordre chronologique les commentaires, les fils et les événements. Un filtre propose **Tout**, **Discussions** et **Activité**. Les événements enregistrés sont :

- une revue envoyée (approuvée, changements demandés) ;
- des étiquettes ajoutées ou retirées, un jalon défini, changé ou retiré ;
- un renommage de la demande ;
- de nouveaux commits poussés sur la branche source (avec le commit atteint) ;
- chaque pipeline de la demande, à son démarrage, avec son état actuel ;
- la fusion (avec le commit de fusion) et la fermeture.

Les fils résolus ou rouverts apparaissent dans le fil lui-même, avec la personne qui l'a résolu.

## Liens avec les tickets

Écrire `#12` dans la description ou un commentaire crée un lien vers le ticket 12, et `@nom` mentionne une personne. Avec `closes #12` dans le titre, la description ou un commit, la fusion dans la branche par défaut ferme le ticket (voir [Mentions et liens](/docs/utilisation/tickets)). Les deux partagent aussi les mêmes [étiquettes et jalons](/docs/utilisation/tickets), ce qui permet de les suivre ensemble.

## Notifications et webhooks

L'auteur·rice de la demande est notifié quand quelqu'un la commente, l'approuve, demande des changements, la fusionne ou la ferme (jamais pour ses propres actions). Les mêmes événements existent pour les [webhooks](/docs/utilisation/webhooks). Voir aussi [Notifications et recherche](/docs/utilisation/notifications-et-recherche). Les routes correspondantes sont décrites dans [l'API des demandes de fusion](/docs/api/merge-requests).

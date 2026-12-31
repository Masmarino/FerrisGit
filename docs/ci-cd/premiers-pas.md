# Premiers pas

Une pipeline FerrisGit est décrite par un fichier `.ferrisgit-ci.yml` à la racine du dépôt. Quand vous poussez, FerrisGit lit ce fichier, crée une pipeline et confie ses jobs à un moteur d'exécution : des runners Docker ou des Pods Kubernetes. Cette page vous mène du fichier minimal jusqu'aux journaux d'un job.

## Ce qu'il faut avoir avant

- Un dépôt sur lequel vous avez au moins le rôle Contributeur·rice (pour pousser).
- La CI activée sur le dépôt. Elle l'est par défaut : l'option **CI activée pour ce dépôt** se trouve dans **Réglages > Pipeline** du dépôt.
- Un moteur d'exécution prêt, choisi par un·e administrateur·rice dans **Administration > Réglages > Exécution** :
  - **Docker / runners** : au moins un runner enregistré et en ligne, voir [Runners Docker](/docs/ci-cd/runners-docker) ;
  - **Kubernetes** : un cluster configuré, voir [Moteur Kubernetes](/docs/ci-cd/kubernetes) ;
  - **Kubernetes et runners** : [les deux à la fois](/docs/ci-cd/kubernetes#kubernetes-et-runners-à-la-fois).

> **Note** : par défaut, un fichier de pipeline n'est lu que s'il est à la racine du dépôt sous le nom `.ferrisgit-ci.yml`. Un·e Mainteneur·euse peut changer ce chemin dans **Réglages > Pipeline > Chemin du fichier pipeline** (chemin relatif à la racine du dépôt).

## Écrire une pipeline minimale

Créez `.ferrisgit-ci.yml` à la racine du dépôt :

```yaml ferrisgit-ci
stages: [test]

jobs:
  hello:
    stage: test
    image: alpine:3.24
    script:
      - echo "Bonjour depuis FerrisGit"
      - uname -a
```

Ce fichier déclare une étape (`test`) et un job (`hello`) qui s'exécute dans l'image `alpine:3.24`. Les lignes de `script` sont enchaînées avec `&&` : la première qui échoue fait échouer le job. Toutes les clés sont décrites dans [la référence](/docs/ci-cd/reference-yaml).

## Le pousser

```bash
git add .ferrisgit-ci.yml
git commit -m "Ajoute la pipeline"
git push
```

Le push s'authentifie comme d'habitude avec un jeton Git, voir [Cloner et pousser](/docs/utilisation/cloner-et-pousser). FerrisGit crée la pipeline avant de répondre au `git push`.

## Quand une pipeline se déclenche

FerrisGit crée une pipeline dans cinq cas :

- **Après chaque push réussi** vers le dépôt : une pipeline pour chaque branche et chaque tag que le push crée ou déplace, sur le commit où ils pointent désormais et avec le fichier de pipeline de ce commit. Supprimer une branche ou un tag ne déclenche rien, et un même push ne lance de pipelines que pour 20 branches et tags.
- **Pour une demande de fusion ouverte**, à sa création puis à chaque nouveau commit de sa branche source : voir [Pipelines des demandes de fusion](#pipelines-des-demandes-de-fusion).
- **Après la fusion d'une demande de fusion**, sur le nouveau commit de la branche cible. Voir [Demandes de fusion](/docs/utilisation/merge-requests).
- **Quand une release crée son tag**, depuis l'interface ou par l'API, brouillon compris : une pipeline pour ce tag, comme s'il avait été poussé. Une release sur un tag qui existe déjà ne déclenche rien. Voir [Releases et tags](/docs/utilisation/releases).
- **À l'heure d'une planification** : voir [Planifier une pipeline](#planifier-une-pipeline).

Aucune pipeline n'est créée, sans message, quand :

- la CI est désactivée sur le dépôt ;
- le fichier de pipeline n'existe pas dans le commit lu ;
- les [`rules`](/docs/ci-cd/reference-yaml#rules) de ses jobs n'en laissent aucun (sauf pour une demande de fusion, voir [plus bas](#pipelines-des-demandes-de-fusion)).

Si le fichier existe mais qu'il est invalide, le push réussit et FerrisGit crée une pipeline **Échouée**, sans job, qui porte le message d'erreur : vous le lisez dans l'interface (voir [Dépannage](/docs/ci-cd/depannage#le-fichier-est-invalide)).

> **Attention** : une branche qui a une demande de fusion ouverte reçoit deux pipelines à chaque push : celle de la branche, et celle de la demande. Pour n'en garder qu'une, utilisez [`rules`](/docs/ci-cd/reference-yaml#rules), par exemple `branches: [main]` et `merge_requests: true`. Un push vers un wiki ne déclenche rien.

## Pipelines des demandes de fusion

Une demande de fusion ouverte a sa propre pipeline. Elle ne tourne pas sur la branche source seule, mais sur ce que donnerait la fusion : FerrisGit fusionne la branche source dans la branche cible, sans toucher ni à l'une ni à l'autre, et lance la pipeline sur ce commit de fusion, avec le fichier de pipeline qu'il contient.

- Elle démarre à la création de la demande, puis à chaque nouveau commit sur la branche source (un push, ou une suggestion appliquée). Un commit qui a déjà sa pipeline n'en reçoit pas une deuxième.
- Quand la branche source avance, la pipeline du commit précédent est **annulée** si elle tourne encore : elle ne dit plus rien de ce qui serait fusionné.
- Si les deux branches sont en conflit, aucune pipeline ne démarre.
- Si les [`rules`](/docs/ci-cd/reference-yaml#rules) ne laissent aucun job, la pipeline est enregistrée **Réussie** dès sa création, sans job : il n'y avait rien à vérifier, et une fusion qui exige une pipeline réussie n'est pas bloquée.
- Une avance de la branche cible ne relance rien : la pipeline suivante partira du nouvel état de la cible.

Son état s'affiche dans la liste des demandes, dans le panneau **Pipeline** de la page de la demande et dans sa chronologie, où chaque pipeline apparaît à son démarrage. Elle figure aussi dans la liste des pipelines du dépôt, marquée **Demande de fusion**.

Dans **Réglages > Pipeline**, l'option **Exiger une pipeline réussie avant la fusion** bloque la fusion tant que la dernière pipeline de la demande, celle du dernier commit de la branche source, n'a pas réussi. Sans fichier de pipeline (ou avec la CI désactivée), aucune pipeline ne tourne et la fusion reste donc bloquée.

Le commit de fusion est gardé sous la référence cachée `refs/merge-requests/<id>/merge` : un `git clone` ne la voit pas et personne ne peut y pousser, mais un runner la récupère par son identifiant (`git fetch origin <commit>`).

> **Attention** : les runners Docker d'une version précédente ne savent pas récupérer ce commit : mettez-les à jour, sinon les jobs des pipelines de demande de fusion échouent dès le `git checkout`.

## Voir la pipeline dans l'interface

Ouvrez le dépôt, puis l'entrée **Pipelines** du menu.

- La liste affiche chaque pipeline avec son numéro (`#` suivi des 8 premiers caractères de son identifiant), le message du commit, le SHA court, l'auteur·rice du déclenchement et la durée. Les onglets **Toutes**, **En cours**, **Réussies** et **Échouées** filtrent par statut ; le champ **Rechercher une pipeline** cherche par SHA ou message ; le bouton **Actualiser** recharge la liste.
- Un clic sur une pipeline ouvre sa page. Le titre dit où elle en est, par exemple « 1 test en échec sur 12 ». Dessous, chaque job a sa barre : quand il a tourné et combien de temps. **Dépendances** montre à la place quel job attend lequel. Quand un job échoue, la page donne le passage utile de son journal, les tests en échec (si le job a joint un rapport JUnit) et le commit depuis lequel la branche échoue.
- Le statut d'une pipeline est l'un de : **En attente**, **En cours**, **Réussie**, **Échouée**, **Annulée**. Celui d'un job peut aussi être **Ignoré** : le job n'a pas démarré parce qu'un job dont il dépend a échoué.
- Une pipeline dont le fichier est invalide s'affiche **Échouée**, avec le libellé « Fichier de pipeline invalide » dans la liste. Son détail montre le message d'erreur à la place des jobs.

La page d'une pipeline se rafraîchit toute seule toutes les 3 secondes tant qu'elle n'est pas terminée.

Une pipeline est **En attente** à sa création, passe à **En cours** dès qu'un de ses jobs démarre, puis se termine quand tous ses jobs sont terminés. Elle est **Échouée** si un job a échoué ou n'a pas pu démarrer, sinon **Annulée** si un job a été annulé, sinon **Échouée** si un job a été ignoré, sinon **Réussie** (voir [Statuts](/docs/ci-cd/reference-yaml#statuts)).

## Étapes et ordre des jobs

Les étapes (`stages`) s'exécutent l'une après l'autre : les jobs d'une étape ne démarrent que lorsque tous les jobs des étapes précédentes ont réussi. Les jobs d'une même étape tournent en parallèle. Un job qui déclare `needs` n'attend que les jobs qu'il liste. Si un job échoue, les jobs qui dépendent de lui (étapes suivantes comprises) ne démarrent pas : ils s'affichent **Ignoré** et la pipeline se termine **Échoué**. Voir [Ordre de lancement](/docs/ci-cd/reference-yaml#ordre-de-lancement).

À l'échec, la personne qui a poussé reçoit une notification (« La pipeline sur *sha* a échoué ») et les webhooks abonnés à l'événement `pipeline_failed` sont appelés. Voir [Webhooks](/docs/utilisation/webhooks).

## Lire les journaux d'un job

Cliquez sur un job, dans la vue **Durée** ou **Dépendances** de la pipeline. La page affiche son nom, son statut, sa durée, les jobs dont il dépend (**Dépend de**) et ses journaux. Tant que rien n'est arrivé, la zone affiche « (aucune sortie pour le moment) ».

- Avec les **runners Docker**, les lignes arrivent au fil de l'exécution. Le dépôt est d'abord cloné par le runner : les erreurs de clonage apparaissent dans ce même journal.
- Avec **Kubernetes**, les lignes du job arrivent aussi au fil de l'exécution. Les erreurs de clonage, elles, n'apparaissent qu'à la fin du job.

Un job qui ne démarre pas reste **En attente** : voir [Dépannage](/docs/ci-cd/depannage).

## Lancer une pipeline à la main

Le bouton **Lancer une pipeline**, en haut de la liste des pipelines, en démarre une sans rien pousser. Choisissez une branche (sa dernière version) ou un tag, et ajoutez si besoin des variables pour ses jobs. La pipeline garde les jobs que les [`rules`](/docs/ci-cd/reference-yaml#rules) prévoient pour cette branche ou ce tag ; une règle `changes` est toujours remplie, puisque rien n'a été poussé. Elle porte la mention « lancée à la main », et ses jobs reçoivent `CI_PIPELINE_SOURCE=web`.

Si le dépôt a des [workflows](/docs/ci-cd/workflows) que l'on peut lancer à la main, la fenêtre propose de choisir lequel, puis de remplir ses entrées.

Les variables saisies s'affichent sur la page de la pipeline : n'y mettez pas de secret. Elles ne peuvent pas prendre le nom d'une variable protégée ou masquée du dépôt, ni commencer par `CI_` ou `FERRISGIT_`. Voir [Variables saisies au lancement](/docs/ci-cd/variables-et-secrets#variables-saisies-au-lancement).

## Planifier une pipeline

Une planification lance une pipeline sur une branche à heures fixes, par exemple des tests complets chaque nuit ou un audit des dépendances chaque lundi. Un·e Mainteneur·euse les gère dans **Réglages du dépôt → Planifications**, par l'[API](/docs/api/ci-cd#planifications) ou avec [`fgit schedule`](/docs/ligne-de-commande/commandes#schedule). Chacune a :

- une **description** ;
- une **expression cron** de cinq champs : minute, heure, jour du mois, mois, jour de la semaine. `30 2 * * *` tourne chaque nuit à 2 h 30, `0 6 * * MON` chaque lundi à 6 h. Une planification tourne au plus une fois toutes les 5 minutes ;
- un **fuseau horaire**, comme `Europe/Paris`, dans lequel l'expression est lue. Les changements d'heure sont suivis : `30 2 * * *` tourne toujours à 2 h 30 heure de Paris ;
- une **branche**, dont elle lance la dernière version ;
- le **fichier** qu'elle lance : le fichier principal, ou un [workflow](/docs/ci-cd/workflows) dont `on` liste `schedule` ;
- des **variables** si besoin, reçues par les jobs comme celles d'une pipeline [lancée à la main](#lancer-une-pipeline-à-la-main) ;
- un interrupteur **Active** : en pause, elle ne lance rien et garde ses réglages.

La pipeline garde les jobs que les [`rules`](/docs/ci-cd/reference-yaml#rules) prévoient pour sa branche, plus ceux marqués `schedules: true`. Elle porte la mention « Planifiée » dans la liste des pipelines, et ses jobs reçoivent `CI_PIPELINE_SOURCE=schedule`. Pour un job qui ne doit tourner que la nuit :

```yaml
jobs:
  full-tests:
    stage: test
    image: rust:1
    script: ["cargo test --all-features -- --include-ignored"]
    rules:
      schedules: true
```

**Avec quels droits.** Une planification appartient à la dernière personne qui l'a enregistrée, et ses pipelines tournent avec les droits de celle-ci, vérifiés à chaque exécution. Il faut au moins être Contributeur·rice du dépôt, et Mainteneur·euse si la branche est protégée ; sur une branche protégée, les jobs reçoivent alors les [variables protégées](/docs/ci-cd/variables-et-secrets#variables-protégées). Si le propriétaire perd ce rôle ou que son compte est supprimé, la planification ne lance plus rien : un·e Mainteneur·euse l'enregistre pour la reprendre à son nom.

**Quand elle ne lance rien.** Si la branche n'existe plus, si le fichier ne garde aucun job ou si les droits manquent, aucune pipeline n'est créée et la raison s'affiche sous la planification, dans les réglages. Elle réessaie à l'heure suivante.

**Exécutions manquées.** Si le serveur était arrêté à l'heure prévue, la planification lance **une seule** pipeline à son redémarrage, quel que soit le nombre d'heures manquées, puis reprend son rythme. Avec plusieurs serveurs, une heure ne lance qu'une pipeline.

**Lancer maintenant.** Le bouton ▷ d'une planification lance sa pipeline tout de suite, avec les droits de la personne qui clique. L'heure suivante ne change pas.

Supprimer une planification garde les pipelines qu'elle a lancées ; elles indiquent alors « lancée par une planification supprimée ».

## Jobs à lancer à la main

Un job déclaré avec `rules: { manual: true }` ne démarre pas tout seul : il reste **À lancer**. Les étapes suivantes ne l'attendent pas ; seuls les jobs qui le citent dans `needs` attendent qu'il ait réussi. Une fois le reste terminé, la pipeline affiche son résultat, sans attendre ce job.

Sur la page de la pipeline, chaque job qui attend a son bouton **Lancer**. La page du job a le même, **Lancer ce job**. La pipeline repart alors jusqu'à la fin de ce job et de ceux qui l'attendaient, et la page du job indique qui l'a lancé.

```yaml
jobs:
  release:
    stage: deploy
    image: alpine:3
    script: ["./deploy.sh"]
    rules:
      tags: ["v*"]
      manual: true
```

Ici, `release` n'existe que dans les pipelines de tags `v*`, et y attend qu'on le lance.

## Annuler, relancer

- **Annuler** : sur une pipeline en attente ou en cours, le bouton **Annuler la pipeline** apparaît en haut de la page. Il est réservé aux rôles Contributeur·rice et supérieurs (et au propriétaire). Les jobs en attente, en cours ou à lancer passent à **Annulé**. Une pipeline déjà terminée n'est pas modifiée : ses jobs à lancer le restent.
- **Tout relancer** : le bouton apparaît en haut d'une pipeline terminée. Il crée une nouvelle pipeline sur le même commit, avec les mêmes jobs ; la première garde son résultat et ses journaux.
- **Relancer** suivi du nom du job : en haut de la page quand un seul job a échoué. Quand il y en a plusieurs, chacun a **Relancer ce job** sur sa page. La nouvelle pipeline ne relance que ce job et ceux qui l'attendaient. Les autres gardent leur résultat et leur journal.

Dans une pipeline relancée, les jobs à lancer à la main attendent de nouveau qu'on les lance, sauf le job échoué que l'on relance.

Lancer une pipeline, lancer un job à la main et relancer demandent le rôle Contributeur·rice. Sur une [branche protégée](/docs/utilisation/cloner-et-pousser#branches-protégées), il faut être Mainteneur·euse : les jobs y reçoivent les variables protégées, et relancer une ancienne pipeline peut remettre en ligne une ancienne version. Une pipeline de demande de fusion se relance tant que la demande est ouverte et que sa branche source n'a pas avancé.

> **Attention** : avec les runners Docker, annuler une pipeline marque les jobs comme annulés mais n'arrête pas un conteneur déjà lancé : il va au bout, et son résultat est ignoré. Avec Kubernetes, le Pod du job est supprimé.

## Pour aller plus loin

- [Référence de .ferrisgit-ci.yml](/docs/ci-cd/reference-yaml) : toutes les clés et règles de validation.
- [Variables et secrets](/docs/ci-cd/variables-et-secrets).
- [Exemples de pipelines](/docs/ci-cd/exemples) : Rust, Node et Angular, image Docker, déploiement.
- [Pipelines et runners (API)](/docs/api/ci-cd).

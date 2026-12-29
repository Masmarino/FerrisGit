# Miroirs

Un miroir publie certaines branches et certains tags d'un dépôt sur un autre serveur Git (GitHub, GitLab, un autre FerrisGit…), en HTTPS. FerrisGit pousse lui-même, sans job ni jeton rangé dans une variable CI : le dépôt reste ici, une copie à jour vit ailleurs.

## Qui peut les gérer

Les miroirs se gèrent dans **Réglages > Miroirs** du dépôt, avec l'[API](/docs/api/webhooks-et-notifications#miroirs) ou avec [`fgit mirror`](/docs/ligne-de-commande/commandes#mirror). Seul·es les Mainteneur·euses et le propriétaire du dépôt y ont accès. Un dépôt peut avoir 10 miroirs au plus.

## Ajouter un miroir

- **Adresse du dépôt distant** : en `https://`, sans identifiants, sans `?` ni `#`. Le dépôt distant doit déjà exister : FerrisGit ne le crée pas.
- **Nom d'utilisateur·rice** et **mot de passe ou jeton** : ceux d'un compte qui peut pousser sur le dépôt distant. Préférez un jeton limité à ce dépôt. Le mot de passe est chiffré sur le serveur et n'est plus jamais affiché ni renvoyé ; laissé vide à la modification, il ne change pas.
- **Branches** et **Tags** : des motifs séparés par des virgules, où `*` remplace n'importe quelle suite de caractères (`main`, `release/*`, `v*`). Il en faut au moins un. **Rien d'autre n'est jamais envoyé** : une branche ou un tag qu'aucun motif ne couvre reste ici.
- **Releases seulement** : voir plus bas.
- **Écraser le dépôt distant** : désactivé par défaut. Voir [Quand le distant a divergé](#quand-le-distant-a-divergé).
- **Actif** : un miroir en pause ne pousse rien, même avec « Pousser maintenant ».

L'adresse est contrôlée comme celle d'un [webhook](/docs/utilisation/webhooks) : elle ne peut pas viser la machine locale, un réseau privé, une adresse de lien local (dont celle des métadonnées cloud) ni l'espace partagé `100.64.0.0/10`. Le contrôle se refait à chaque envoi, sur l'adresse réellement résolue, et FerrisGit pousse vers cette adresse-là, sans suivre de redirection.

Pour changer l'adresse d'un miroir qui a un mot de passe, il faut saisir le mot de passe à nouveau : celui enregistré n'est envoyé qu'à l'adresse pour laquelle il a été donné.

## Quand il pousse

Un miroir actif pousse, en arrière-plan, les branches et les tags qu'il suit et qui viennent de bouger :

- après un `git push` sur le dépôt ;
- après une fusion de demande de fusion, l'application d'une suggestion ou la proposition d'un fichier de pipeline depuis l'éditeur ;
- à la création d'une release, ou quand une release brouillon est publiée.

**Pousser maintenant** (le bouton ↻, `POST …/sync`, `fgit mirror sync`) envoie tout de suite toutes les branches et tous les tags qu'il suit, et attend le résultat.

Deux envois du même miroir ne se chevauchent jamais : le second attend la fin du premier.

### Releases seulement

Avec **Releases seulement**, le miroir ne pousse qu'à la publication d'une release, jamais après un simple push. Il envoie :

- le tag de la release, s'il est couvert par un motif de tags (il en faut donc au moins un) ;
- chaque branche suivie qui contient le commit de la release, **ramenée à ce commit** : les commits poussés depuis restent ici.

Par exemple, avec les branches `main` et les tags `v*`, publier `v1.2.0` met `main` et `v1.2.0` du distant sur le commit de la release, même si `main` a avancé depuis ici. « Pousser maintenant » renvoie la release publiée la plus récente.

## Quand le distant a divergé

Par défaut, FerrisGit ne force jamais : si quelqu'un a poussé directement sur le distant et que la branche a divergé, l'envoi échoue et le dit (`the remote refused main (the remote has diverged …)`). Les autres branches et tags du même envoi peuvent être passés.

Pour que FerrisGit écrase le distant, activez **Écraser le dépôt distant**. Ce que le distant avait en plus est alors perdu.

## Suivre les échecs

Chaque miroir affiche la date de son dernier envoi réussi et, s'il a échoué, pourquoi. Quand un miroir qui marchait se met à échouer, FerrisGit :

- notifie les Mainteneur·euses du dépôt (« Échec de synchronisation d'un miroir de *dépôt* »), avec un lien vers la section Miroirs ;
- émet le webhook [`push_mirror_failed`](/docs/utilisation/webhooks#événements-disponibles).

Les échecs suivants du même miroir ne notifient plus personne, jusqu'à ce qu'il réussisse à nouveau.

## Limites

- Une branche ou un tag supprimé ici n'est pas supprimé du distant.
- Seul HTTPS est pris en charge, avec un nom d'utilisateur·rice et un mot de passe ou un jeton ; pas de SSH.
- Un envoi s'arrête au bout de 5 minutes.

# Artefacts

Un artefact est un fichier qu'un job garde une fois terminé : un binaire compilé, un site construit, un rapport de tests. FerrisGit en fait une archive `.tar.gz` par job, gardée sur le serveur jusqu'à son expiration, et téléchargeable depuis la page de la pipeline, avec `fgit` ou par l'API. Les artefacts marchent avec les runners Docker comme avec le moteur Kubernetes.

## Déclarer des artefacts

```yaml
jobs:
  build:
    stage: build
    image: rust:1
    script:
      - cargo build --release
    artifacts:
      paths:
        - target/release/app
        - "reports/*.xml"
      expire_in: 1 week
      when: on_success
```

| Clé | Obligatoire | Valeur par défaut | Effet |
|---|---|---|---|
| `paths` | oui | aucune | Les chemins à garder, relatifs au dossier du dépôt. 50 au plus. |
| `expire_in` | non | `30 days` | Combien de temps l'archive est gardée. |
| `when` | non | `on_success` | Quand le job garde ses fichiers : `on_success`, `on_failure` ou `always`. |

Une autre clé dans `artifacts` fait refuser le fichier.

## Les chemins

Un chemin se lit comme dans le shell, depuis le dossier où le dépôt est cloné :

- `*` remplace n'importe quelle suite de caractères dans un nom, `?` un seul caractère. Ils ne franchissent pas un `/` : `reports/*.xml` ne prend pas `reports/unit/a.xml`.
- `*` et `?` ne prennent pas un nom qui commence par un point, comme dans le shell : `*` ne prend pas `.env`. Écrivez `.env` ou `.*` pour le garder.
- Un chemin qui désigne un dossier garde tout ce qu'il contient, fichiers cachés compris. Un `/` final, comme `dist/`, ne retient que les dossiers.
- Un chemin qui ne correspond à rien est ignoré. Si aucun ne correspond, le journal le dit, rien n'est envoyé et le statut du job ne change pas.

Un chemin est refusé s'il commence par `/`, `~` ou `-`, s'il contient un segment `.` ou `..`, ou l'un des caractères `\ [ ] { } $` et l'accent grave : un job ne peut garder que ce qui se trouve dans son dossier.

Un lien symbolique est gardé tel quel, comme un lien, et n'est jamais suivi : un lien vers un fichier de la machine ne l'emporte pas dans l'archive.

## Expiration

`expire_in` est un nombre suivi d'une unité : `minutes` (ou `min`, `m`), `hours` (`h`), `days` (`d`) ou `weeks` (`w`), au singulier ou au pluriel : `45 minutes`, `12h`, `30 days`, `1w`. La durée va d'une minute à 365 jours.

Une fois l'archive expirée, la page de la pipeline ne la propose plus et le téléchargement répond 404. Un balayage la supprime du disque au démarrage du serveur, puis toutes les heures. La suppression d'un dépôt supprime aussi ses artefacts.

## Quand un job garde ses fichiers

| `when` | Le job réussit | Le job échoue |
|---|---|---|
| `on_success` | Gardés | Non |
| `on_failure` | Non | Gardés |
| `always` | Gardés | Gardés |

Un job tué avant la fin de son script (mémoire épuisée, par exemple) compte comme échoué. Un job annulé ne garde rien.

Si l'envoi de l'archive échoue, le job échoue, avec la raison dans son journal : l'archive dépasse la taille maximale de l'instance, ou le serveur n'a pas pu être joint.

## Taille maximale

Une archive ne peut pas dépasser la **taille maximale d'une archive** que l'administrateur·rice règle (100 Mio par défaut, voir [Réglages](/docs/administration/reglages#artefacts-des-jobs)). Au-delà, l'envoi est refusé, le job échoue et rien n'est gardé.

## Télécharger les artefacts

- **Page de la pipeline** : la page d'un job qui a gardé des fichiers propose **Télécharger les artefacts**, avec la taille de l'archive et sa date d'expiration. Un job terminé qui n'a rien à donner l'indique.
- **Ligne de commande** : `fgit pipeline artifacts --job build` enregistre `build-artifacts.tar.gz` dans le dossier courant. `-o fichier` choisit le nom, `-o -` écrit sur la sortie standard : `fgit pipeline artifacts --job build -o - | tar -xz`.
- **API** : `GET /api/pipelines/{id}/jobs/{job_id}/artifacts`, voir [Pipelines et runners](/docs/api/ci-cd#get-apipipelinesidjobsjob_idartifacts).

Il suffit de pouvoir lire la pipeline : le rôle Lecteur·rice suffit.

## Relancer une pipeline

Les artefacts restent attachés au job qui les a produits. Une pipeline relancée en crée de nouveaux pour les jobs qui tournent de nouveau ; un job repris tel quel dans la nouvelle pipeline, sans tourner, n'en a pas. Ceux de l'ancienne pipeline restent téléchargeables depuis sa page jusqu'à leur expiration.

## Comment les fichiers arrivent au serveur

- **Runners Docker** : après le script, le runner cherche les fichiers dans le dossier du job, fait l'archive et l'envoie au serveur avant de rapporter le résultat.
- **Kubernetes** : le Pod d'un job qui déclare `artifacts` a un deuxième conteneur, `artifacts`, qui lit le dossier du job sans pouvoir y écrire. Il attend la fin du script, puis fait l'archive et l'envoie avec le jeton du job, que le conteneur du script ne reçoit jamais. Son journal suit celui du job. Il utilise la même image que le clonage, qui doit donc pouvoir joindre le serveur (voir [Moteur Kubernetes](/docs/ci-cd/kubernetes)).

Les artefacts ne passent pas d'un job à l'autre : un job ne reçoit pas ceux des jobs qu'il attend. Pour garder des fichiers d'une pipeline à l'autre sur Kubernetes, voir [Caches](/docs/ci-cd/caches).

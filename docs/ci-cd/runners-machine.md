# Runners sur la machine

Certains jobs ont besoin du système lui-même : compiler et signer avec Xcode sur un Mac, empaqueter une application sous Windows. Un runner peut exécuter ses jobs directement sur sa machine, sans conteneur. Il fonctionne sous macOS, Linux et Windows.

> **Attention** : rien n'isole ces jobs de la machine. Lisez [Ce qu'un job peut atteindre](#ce-quun-job-peut-atteindre) avant d'en installer un.

C'est le même programme que pour les [runners Docker](/docs/ci-cd/runners-docker), qui s'enregistre au même endroit et suit les mêmes [portées](/docs/ci-cd/runners-docker#à-qui-sert-un-runner). C'est sa configuration, sur la machine, qui en fait un runner de ce type ; un fichier de pipeline ne peut pas le demander.

## Les jobs qu'il prend

Un job destiné à une machine n'a pas d'`image` et déclare des `tags` :

```yaml ferrisgit-ci
stages: [test, package]
jobs:
  tests:
    stage: test
    image: rust:1
    script:
      - cargo test
  mac:
    stage: package
    tags: [macos]
    script:
      - xcodebuild -scheme App -configuration Release
  windows:
    stage: package
    tags: [windows]
    script:
      - dotnet publish -c Release
```

Ici, `tests` tourne dans un conteneur, `mac` et `windows` sur les machines qui portent ces étiquettes.

| Le job | Runner sur la machine | Runner Docker |
|---|---|---|
| a une `image` | jamais | oui, s'il a ses `tags` |
| n'a pas d'`image`, et a des `tags` | oui, s'il les porte tous | jamais |
| n'a ni `image` ni `tags` | refusé à la lecture du fichier | refusé à la lecture du fichier |

Un runner sans étiquette ne reçoit donc aucun job : donnez-lui-en au moins une, en l'enregistrant ou plus tard. Sur une instance qui n'utilise que Kubernetes, une pipeline qui contient un job sans `image` échoue dès sa création, avec un message qui le dit.

## Installer et lancer

La machine a besoin de `git`, et des outils que vos jobs utilisent. Enregistrez le runner comme un [runner Docker](/docs/ci-cd/runners-docker#enregistrer-le-runner), récupérez [le programme](/docs/ci-cd/runners-docker#obtenir-le-binaire), puis lancez-le avec `FERRISGIT_RUNNER_EXECUTOR=host`.

Sous macOS et Linux :

```bash
FERRISGIT_SERVER_URL=https://git.example.com \
FERRISGIT_RUNNER_TOKEN=fgr_... \
FERRISGIT_RUNNER_EXECUTOR=host \
ferrisgit-runner
```

Sous Windows, dans PowerShell :

```powershell
$env:FERRISGIT_SERVER_URL = 'https://git.example.com'
$env:FERRISGIT_RUNNER_TOKEN = 'fgr_...'
$env:FERRISGIT_RUNNER_EXECUTOR = 'host'
.\ferrisgit-runner.exe
```

| Variable | Défaut | Rôle |
|---|---|---|
| `FERRISGIT_RUNNER_EXECUTOR` | `docker` | `host` pour exécuter les jobs sur la machine. |
| `FERRISGIT_WORKDIR_ROOT` | `/tmp/ferrisgit-runner`, ou `ferrisgit-runner` dans le dossier temporaire sous Windows | Où sont créés les dossiers des jobs. |
| `FERRISGIT_HOOK_BEFORE_JOB` | aucun | [Programme lancé avant chaque job](#avant-et-après-chaque-job). |
| `FERRISGIT_HOOK_AFTER_JOB` | aucun | Programme lancé après chaque job. |

Les autres variables sont [celles des runners Docker](/docs/ci-cd/runners-docker#configurer-et-lancer), sauf `FERRISGIT_JOB_MEMORY` et `FERRISGIT_JOB_CPUS`, qui n'ont pas d'effet ici. Dès sa première connexion, la page **Runners** affiche « Sur la machine » à côté du runner.

### Au démarrage de la machine, sous macOS

Un agent `launchd` tourne dans la session du compte, ce qu'il faut pour accéder à son trousseau et signer. Dans `~/Library/LaunchAgents/ferrisgit-runner.plist` :

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>ferrisgit-runner</string>
  <key>ProgramArguments</key>
  <array><string>/usr/local/bin/ferrisgit-runner</string></array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key><string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
    <key>FERRISGIT_SERVER_URL</key><string>https://git.example.com</string>
    <key>FERRISGIT_RUNNER_TOKEN</key><string>fgr_...</string>
    <key>FERRISGIT_RUNNER_EXECUTOR</key><string>host</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict>
</plist>
```

Le fichier contient le jeton : retirez-en la lecture aux autres utilisateur·rices avec `chmod 600`, puis chargez-le avec `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/ferrisgit-runner.plist`.

### Au démarrage de la machine, sous Windows

Le runner n'est pas un service Windows. Une tâche planifiée le lance à l'ouverture de la session. Mettez les lignes PowerShell ci-dessus dans un script, avec le chemin complet du programme. Il contient le jeton : placez-le dans un dossier de votre compte, `%LOCALAPPDATA%\ferrisgit-runner\runner.ps1`, et non à la racine de `C:`, où les autres comptes de la machine pourraient le lire et le modifier. Puis :

```powershell
$script = "$env:LOCALAPPDATA\ferrisgit-runner\runner.ps1"
$action = New-ScheduledTaskAction -Execute powershell.exe -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$script`""
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit 0 -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName ferrisgit-runner -Action $action -Settings $settings -Trigger (New-ScheduledTaskTrigger -AtLogOn)
```

Sous Linux, [l'exemple `systemd`](/docs/ci-cd/runners-docker#linstaller-comme-service) convient, sans `docker.service`.

## Comment un job se déroule

1. Le runner crée un dossier neuf pour le job, clone le dépôt, se place sur le commit et supprime `.git`.
2. Il lance le script dans ce dossier :
   - sous macOS et Linux avec `sh`, les commandes enchaînées par `&&`, comme dans un conteneur ;
   - sous Windows avec Windows PowerShell (`powershell.exe`), une commande après l'autre. La première qui lève une erreur, ou le premier programme qui rend un code non nul, arrête le job.
3. Le script reçoit l'environnement du runner, sans ses propres réglages (toutes les variables `FERRISGIT_*`, dont le jeton), puis les variables du job et les [variables CI](/docs/ci-cd/variables-et-secrets). Les valeurs masquées le sont aussi dans ces journaux.
4. Quand le script se termine, tout ce qu'il a laissé tourner est arrêté.
5. Les [artefacts](/docs/ci-cd/artefacts) sont envoyés, puis le dossier est supprimé.

Les différences avec un conteneur : `cache` n'a pas d'effet, [Docker dans les jobs](/docs/ci-cd/runners-docker#docker-dans-les-jobs) non plus (le script utilise ce qui est installé sur la machine), et `CI_JOB_IMAGE` n'existe pas.

### Annulation

Quand la pipeline est annulée, le runner l'apprend en quelques secondes et arrête le script avec tous les processus qu'il a lancés. Il en va de même si le runner lui-même est arrêté proprement (Ctrl+C, `SIGTERM`) : le job échoue et son journal le dit.

Un processus qu'un job fait démarrer **par un service du système** échappe au runner : une tâche `launchd` ou planifiée, un service Windows, un conteneur Docker. Sous macOS, un programme du système qui se détache entièrement de son parent, avant la fin du job, lui échappe aussi. Un [programme lancé après chaque job](#avant-et-après-chaque-job) peut s'en charger.

## Avant et après chaque job

Le propriétaire de la machine peut faire lancer un programme avant et après chaque job, par exemple pour vérifier la place disponible ou vider un simulateur. Donnez le chemin absolu d'un fichier exécutable, ou d'un `.ps1` sous Windows. Les runners Docker les acceptent aussi.

Il reçoit :

| Variable | Valeur |
|---|---|
| `FERRISGIT_JOB_ID`, `FERRISGIT_JOB_NAME`, `FERRISGIT_JOB_STAGE` | Le job. |
| `FERRISGIT_JOB_REPOSITORY`, `FERRISGIT_JOB_COMMIT` | Le dépôt (`alice/app`) et le commit. |
| `FERRISGIT_JOB_DIR` | Le dossier du job, encore vide avant. |
| `FERRISGIT_JOB_STATUS` | Après seulement : `success`, `failed` ou `canceled`. |

- Ses messages vont dans le journal du job, que voient les lecteur·rices du dépôt.
- S'il échoue avant le job, le script n'est pas lancé et le job échoue. S'il échoue après, le job échoue aussi.
- Celui d'après est toujours lancé, même après un échec ou une annulation.
- Il est arrêté au bout de 10 minutes, avec tout ce qu'il a lancé.
- Il ne reçoit ni les variables du fichier de pipeline ni les variables CI : une pipeline ne peut pas changer ce qu'il fait.

## Ce qu'un job peut atteindre

Un job tourne avec **tous les droits de l'utilisateur·rice qui lance le runner**. Il peut :

- lire et modifier les fichiers de cet·te utilisateur·rice : clés SSH, trousseau déverrouillé, autres projets ;
- lire le jeton du runner, dans son fichier de configuration ou dans la mémoire de son processus, et donc cloner tous les dépôts que ce runner sert ;
- joindre tout ce que la machine joint sur le réseau ;
- laisser des fichiers hors de son dossier, y compris pour piéger le job suivant : un `~/.gitconfig` ou un programme du `PATH` modifié.

Quiconque peut pousser une branche dans un dépôt que le runner sert peut donc faire tout cela. Pour limiter les dégâts :

- enregistrez le runner pour [un dépôt ou un groupe](/docs/ci-cd/runners-docker#à-qui-sert-un-runner) dont vous connaissez tous·tes les Contributeur·rices, plutôt que pour l'instance ;
- donnez-lui un·e utilisateur·rice à part, sans droits d'administrateur·rice, qui ne sert qu'à cela ;
- réservez-lui une machine, ou une machine virtuelle que vous remettez à zéro ;
- gardez les clés de signature dans des [variables protégées](/docs/ci-cd/variables-et-secrets), que seules les branches protégées reçoivent.

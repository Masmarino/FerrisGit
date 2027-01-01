# Changelog

Every notable change to FerrisGit. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the
versions follow [SemVer](https://semver.org/). Each section is the text of the GitHub release of the same number: see
"Publishing a version" below.

## [Unreleased]

### Added

- `ferrisgit-scan`, the analysis engine the next features build on. It reads a folder, lists its findings and can write
  them as SARIF, with a fingerprint that survives edits elsewhere in the file. Its first analyser finds merge conflicts
  committed before they were resolved. It has to be built from the sources for now.
- The findings of `ferrisgit-scan` are followed from a commit to the next, once a job attaches its SARIF report. Each
  branch keeps a baseline: a finding that is gone is closed, one that comes back is reopened. A merge request is
  compared with its target branch, to tell what it brings from what was already there. Read through the API for now, and
  kept for a bounded time.
- An issue's title, description and type can be changed from its page, with the Contributor role. Until now only
  `fgit issue edit` and the API could.
- Issue types can be managed, in the settings of a repository or for every repository of a group: name, icon, colour,
  description, order, default type, and types no longer offered. A type can have a description template and its own
  fields (text, number, date, choice list, checkbox, link), which can be required.
- Issues have three levels: an epic groups issues, and an issue has sub-tasks, a new type. Each page lists what is under
  the issue and how much of it is closed, and the lists filter by type.
- `fgit issue types` lists the types of a repository, `fgit issue parent` puts an issue under another one, and
  `issue create` and `issue edit` take `--parent` and `--field`.
- Scoped labels: with a name such as `Priority/High`, an issue or a merge request carries at most one label per scope,
  and adding another replaces it. The scope is shown apart from the value. Labels that already have a `/` in their name
  become scoped, unless there is a space beside it; an issue that carries two of a scope keeps them until another is
  added.
- Reactions: an emoji among eight can be left on an issue, a merge request and each of their comments, by whoever can
  read them. Nobody is notified.
- `@name` in an issue, a merge request or a comment notifies that person when they can read the repository, and `#12`
  links to the issue.
- A commit that reaches the default branch closes the issues its message names after a word such as `closes` or `fixes`
  (`closes #12`), and so does a merge request with its title and description. The first push of a repository closes
  nothing: its history speaks of the issues of another tracker.

### Changed

- The form that creates an issue is wider, and its description is written in a visual editor: the text shows formatted
  as it is typed, with buttons and shortcuts for headings, lists, links, code and the rest. It is still stored as
  Markdown, and a description that holds something the editor would lose, such as raw HTML, is edited as Markdown.
  On a phone the form takes the whole screen, with the buttons right above the keyboard.
- The pages of issues and merge requests are easier to read. Beside an issue or a merge request, the details are in one
  card, without the status and the dates that the top of the page already gives. In the lists and on the board, only
  labels are coloured, the type, the parent and the milestone are plain text, and a phone shows titles in full.

### Security

- `zbus` 5.19.3, which `fgit` uses on Linux to keep its token in the keyring, fixes a deadlock (RUSTSEC-2026-0752).

## [0.2.2] - 2026-12-31

Nothing to do to upgrade from 0.2.1, and no migration. From a version older than 0.2.0, read "Before you upgrade" in
0.2.0 first.

### Added

- The tags of a runner can be changed, together with its name, from its row in every list of runners and through the API.
  They count from the next job the runner asks for, with nothing to change on its machine.

### Changed

- The *All* tab of the repositories page no longer lists a second time the repositories and subgroups that are inside a
  group shown there: open the group to see them. Searching still finds them, and a repository whose group you aren't a
  member of stays listed.

### Fixed

- On Kubernetes, the log of a job shows up while it runs instead of all at once at its end.

## [0.2.1] - 2026-12-31

Nothing to do to upgrade from 0.2.0, and no migration. From an older version, read "Before you upgrade" in 0.2.0 first.

### Fixed

- After an upgrade the interface no longer shows keys such as `theme.label` instead of its new texts: the browser could
  keep the translations of the previous version. It now checks them, and every file that keeps its name, at each visit.
- A runner that stops or loses its connection right after it reports a failed job no longer makes the server drop the
  rest: the pipeline gets its outcome, and the notification and the webhook of its failure are sent.
- The installed application shows its crab at the same size whichever icon the system takes, 72 % of the width, like
  ArtiFerris: a Mac could show it much smaller in its Dock. The maskable icon of the website follows.

## [0.2.0] - 2026-12-31

**Before you upgrade.** Every CI variable a repository already has becomes protected: only the jobs of its protected
branches, and of tags made by a Maintainer, still receive it. In a repository that protects no branch, no branch job gets
its variables any more. For each repository whose pipelines use CI variables, protect the branch that needs them, or open
the variables that aren't sensitive to every branch, under *Settings → CI/CD variables*. The migration is
`0013_protected_ci_variables.sql`; Docker runners don't have to be upgraded.

An instance that still uses the `JWT_SECRET` of `.env.example` no longer starts: set a random one, which signs everyone out.

Then, depending on what you use:

- **Helm with the Kubernetes engine.** Set `kubernetesExecutor.enabled=true` before you upgrade: it is now off by default,
  and jobs would no longer start. The Pods of jobs only reach the DNS, the server and public addresses: list a private
  registry or mirror under `kubernetesExecutor.jobNetworkPolicy.extraEgress`. If a CI account with limited rights deploys
  the chart, let it manage the `NetworkPolicy` objects of the jobs' namespace.
- **Jobs.** They stop after 6 hours, and on Kubernetes they have 20 GiB of disk and `sudo` no longer works in them. The
  limits are set with `FERRISGIT_JOB_TIMEOUT_MINUTES` on a runner and `JOB_TIMEOUT_MINUTES` and `JOB_DISK_LIMIT` on the
  server.
- **Scripts that call the API.** Creating a Git token, an access token or a personal runner, and changing one's e-mail
  address, take `currentPassword`. Creating accounts or runners, and resetting a password, take a session.
  Merging and applying a suggestion take `repositories:write` with `merge-requests:write`. Issues, merge requests, pipelines and releases come
  500 at a time, with `?page=`.
- **`fgit` with `FERRISGIT_TOKEN`.** Set `FERRISGIT_HOST` too when the instance comes from the Git remote.
- **Going back.** The server writes the secrets in a form an older version can't read: keep a backup of the database.

### Added

- The documentation shows how a pipeline publishes an npm package or a container image to an ArtiFerris registry when a
  version tag is pushed, with a token held in a protected CI variable. The page of pipeline examples no longer says that
  jobs lack the commit, artifacts, a manual start or CI variables on Kubernetes, which they all have.
- `GET /api/openapi.json` describes the REST API in the OpenAPI 3.1 format, for client generators and tools such as
  Postman. It is worked out from the code, so it always matches the version that answers: the parameters, body and answer
  of every route under `/api`, and the scopes an access token needs. It needs no sign-in. The reference in the
  documentation stays, for what the types can't say, and is now checked against it, method by method.
- The texts of the interface are rewritten in the five languages: shorter, more direct, with one word for each thing
  (French says *demande de fusion*, *planification*, *tag*). An error says what could not be done and what to do next.
  French is written inclusively, with the middle dot (*administrateur·rice*), in the interface, the e-mails and the
  documentation. The number of unread notifications is now announced in the reader's language.
- Pages made for a phone. A bar at the bottom leads to what awaits you, the repositories, and the merge requests and
  pipelines of the last repository you were in; the crab opens the menu, which keeps the rest. A merge request opens on
  a summary: what it brings, its checks, its reviews and whether it is ready, with a line for its files, its discussion
  and its commits, and the two decisions under it. A pipeline shows its jobs over time, the lines that say why it failed
  and the button to run that job again. The filters of a list fold above it, and the buttons are taller.
- A merge request has a *Commits* tab with what its source branch brings, and says how many commits of the target branch
  it lacks. `GET /api/merge-requests/{id}/commits` gives both.
- Durations are written the same way everywhere, such as « 1 min 23 ».
- The home page puts first what only you can move: a merge request to merge, a manual job to start, a review, something
  to fix, an issue. The quickest comes first and each has its button; merging and starting a job don't leave the page.
  Below is what you wait for from others, and beside it your repositories over two weeks. The navigation counts what
  awaits you and lists your starred repositories, and the account menu opens from your avatar. `GET /api/dashboard` says
  more about each merge request and gives the manual jobs that wait (`waitingJobs`); `GET /api/dashboard/projects` is new.
- The page of a pipeline says in its title what became of it, down to the number of tests that failed, and shows its jobs
  over time: what ran together, what waited, and which jobs made it last. A failed one shows the part of the log that says
  why, the tests that failed, and the commit since which its branch fails. While it runs, it says about how long is left.
  *Dependencies* draws which job waits for which: jobs that wait for the same ones share a card, and links never run
  under one. The list of jobs on the side and the numbered stages are gone.
- The pipeline editor is a workshop in two parts: the board, and beside it the file it writes, or the job being set,
  which no longer hides the board. A link is drawn by pulling the edge of a card to the job that must wait for it, and
  removed with the cross that shows on it. The cards and links are those of a pipeline's page, and a card says when its
  job runs. Pointing at a card marks its lines in the file. A job's settings start with what every job needs; the rest
  is folded, with its value in sight.
- The page of a repository opens on its recent life: the default branch with its tags, the branches merged into it, and
  those still open, each with its author and the state of its merge request. What awaits you is in orange. On a phone the
  open branches are listed. The choice of a branch is now with the files, and the description under the name. The API
  gives the same with `GET /api/repositories/by-id/{id}/graph`.
- A new page to review a merge request. The files come in the order to read them, the code first, then its tests and its
  documentation, and each one can be marked read, which is remembered in the browser until the file changes. The diff
  shows in one column with coloured code, or side by side. The discussions stand in the margin, level with their lines,
  with their authors. A bar says all along what is left before the merge. J and K go from file to file, V marks one read.
- The e-mails are written in the language of their recipient, in French, English, Spanish, Italian and German, instead of
  French only: the language chosen on the account, else the one of the interface when the person acts, else the one they
  last signed in with. An invitation and its reminders use the language of the administrator who sends it. The date an
  account is deleted on is written in full. `Accept-Language` gives scripts the same choice.
- The page the server sends announces the reader's language, from `Accept-Language`, before its scripts run, with
  `Content-Language` and `Vary`. **English replaces French** for a reader whose languages FerrisGit isn't translated
  into, for robots, and in e-mails to an account whose language is unknown. The documentation says that it is only in
  French for now when the interface is in another language. The migration is `0026_user_last_language.sql`.
- An audit log page in the administration. The security events the server already recorded, sign-ins, refused Git
  accesses, changes of a second factor and administrator actions, are listed newest first, with a search by username or
  repository, a filter by event and a period. *Export as CSV* saves every event the filters keep; a value a spreadsheet
  would run as a formula is turned into text. A failed sign-in shows the account it aimed at, never as the person who
  acted. `GET /api/admin/audit-log` and `GET /api/admin/audit-log/export` give the same to scripts, with the
  `admin:read` scope. The migration is `0025_audit_log_index.sql`.
- The interface's theme is a setting: *System*, *Light* or *Dark*, in the account menu, on the *Account* page and in the
  header of the public pages. It applies at once and is saved on the account, so it follows it to every device; a
  visitor's choice stays in the browser. The page opens in the chosen theme, without a flash of the other one.
  `PUT /api/auth/me/theme` sets it and `GET /api/auth/me` returns it as `theme`. Until a theme is chosen, the interface
  follows the system, as before. The migration is `0024_user_theme.sql`.
- Runners that run jobs directly on their machine, on macOS, Linux and Windows, for what a container can't do: Xcode
  builds, signing, Windows packaging. `FERRISGIT_RUNNER_EXECUTOR=host` on the runner chooses it, never the pipeline file.
  `image` becomes optional for a job that has `tags`: without one, only such a runner takes the job, and it takes no
  other. The script runs with `sh`, or PowerShell on Windows, in a new folder that is removed afterwards; every process
  the job started is stopped when it ends or is canceled. `FERRISGIT_HOOK_BEFORE_JOB` and `FERRISGIT_HOOK_AFTER_JOB` run
  a program of the machine's owner around each job, with either kind of runner. Nothing isolates such a job from the
  machine: the documentation says what it can reach. Releases now include `ferrisgit-runner` for Linux, macOS and
  Windows. On an instance that only uses Kubernetes, a job without an image fails its pipeline with an explanation.
  Docker runners don't have to be upgraded. The migration is `0023_host_runners.sql`.
- Kubernetes and runners at the same time: a third execution engine, *Kubernetes and runners* (*Admin → Settings →
  Execution*, `kubernetes-and-runners` in the API), sends a job with `tags` to a runner that has them all, and runs the
  others in the cluster, in the same pipeline. Instances keep the engine they have: on *Kubernetes* alone, `tags` are
  still ignored. The Runners page shows whenever some jobs go to runners. With any engine, a job that no registered
  runner can take says so on the pipeline's page, and `noMatchingRunner` in the API. The limit of simultaneous jobs no
  longer counts the jobs running on Kubernetes. The migration is `0022_kubernetes_and_runners.sql`.
- Runners of a repository, a group or a user: besides the instance's runners, a Maintainer registers runners for a
  repository (*Settings → Runners*) or a group (its *Runners* page), and anyone for their personal repositories (*My
  account → Runners*). Such a runner only receives the jobs and CI variables of the repositories it serves, and its
  token only clones those. A job goes to the closest runner that is ready: the repository's, its groups', its owner's,
  then the instance's. A repository can refuse the instance's runners, which then can't clone it either. Each scope has
  its own registration token for `POST /api/runner/register`, which now always answers `invalid registration token` to a
  wrong one. Runners can be renamed and revoked from the interface, and administrators see those of every scope. The
  limit of simultaneous jobs applies to the instance's runners only. Runners registered so far remain the instance's
  and don't have to be upgraded. The migration is `0021_scoped_runners.sql`.
- Pipeline reports: a job attaches SARIF, LCOV, Cobertura, CycloneDX and JUnit reports to its pipeline by posting them
  to `/api/jobs/{job_id}/reports/{format}` with its new `CI_JOB_TOKEN`. Each report is checked against its format when
  it arrives (an XML one can't declare a DOCTYPE), kept with the pipeline, listed in a new *Reports* section of the
  pipeline's page, and downloaded there, with `fgit pipeline reports`, or from `/api/pipelines/{id}/reports`; reading
  the pipeline is enough. Later versions read them to show findings and coverage. `CI_JOB_TOKEN` attaches reports to
  its own job only, until the job ends, and is masked in the logs with either engine. Up to 50 reports of 50 MiB per
  job. The migration is `0020_job_reports.sql`.
- Pipeline artifacts: a job declares `artifacts` (`paths`, `expire_in`, `when`) to keep files once it is over, such as a
  build or test reports. They are kept as one `.tar.gz` per job until they expire (30 days by default), and downloaded
  from the job's page in the pipeline, with `fgit pipeline artifacts --job <name>`, or from
  `/api/pipelines/{id}/jobs/{job_id}/artifacts`; reading the pipeline is enough. Paths read like the shell's and stay in
  the job's folder, and a symbolic link is kept as a link, never followed. Docker runners upload the archive themselves;
  on Kubernetes, a second container of the job's Pod does, with the job's token, which the job's own container never
  sees. An archive over the instance's new limit (*Admin → Settings → Execution*, 100 MiB by default) makes the job fail.
  Expired artifacts are deleted every hour, and with their repository. The visual editor keeps `artifacts` as written.
  Docker runners must be upgraded to upload artifacts; an older runner ignores them. The migration is
  `0019_job_artifacts.sql`.
- Push mirrors: a Maintainer publishes some branches and tags of a repository to another Git server over HTTPS, from the
  repository settings (Mirrors), with `/api/repositories/{id}/push-mirrors`, or with `fgit mirror`. Branch and tag
  patterns say what is sent, and nothing else ever is. A mirror pushes after a push, a merge or a release that moves what
  it follows, or at once with "Push now"; with "releases only", it pushes only when a release is published: its tag, and
  the followed branches moved to its commit. It never force-pushes unless told to: a remote that has diverged makes the
  push fail and say so. Each mirror shows its last result and error, and a mirror that starts failing notifies the
  repository's Maintainers and sends the new `push_mirror_failed` webhook. The password or token is stored encrypted and
  never shown again, and is only ever sent to the address it was given for; the address is checked like a webhook's, so
  it can't reach the server's own network. Deleting a branch or a tag is not mirrored. The migration is
  `0018_push_mirrors.sql`.
- Several pipeline files per repository: besides `.ferrisgit-ci.yml`, each `.ferrisgit/workflows/<key>.yml` is a
  workflow with its own pipelines. A file's `name` is shown with them, and its `on` (`push`, `tag`, `merge_request`,
  `schedule`, `manual`) says what starts it; without `on`, everything does, as before. A file started by hand declares
  typed `inputs` (string, boolean, choice, with a default and a description), which its jobs receive as variables. The
  run dialog, `GET /api/repositories/{id}/workflows`, `POST /api/repositories/{id}/pipelines` with `workflow` and `ref`,
  `fgit workflow list` and `fgit pipeline run <workflow> --ref main -f key=value` list and start them; a schedule can
  start one too. A job with `workflow: <key>` calls another workflow as a step of its pipeline, with `with` for its
  inputs: its jobs take the call's place, and receive only the repository variables that `secrets` names. A merge
  request runs every file whose `on` lists it, and its `pipeline` check passes once they all do; a workflow adds the
  checks `workflow/<key>` and `workflow/<key>/<job>`. The migration is `0017_workflows.sql`.
- Scheduled pipelines: a Maintainer sets, in the repository settings (Schedules), with
  `/api/repositories/{id}/pipeline-schedules`, or with `fgit schedule`, a cron expression, a time zone, a branch and
  variables; the pipeline then starts on its own and shows as scheduled. Its jobs get `CI_PIPELINE_SOURCE=schedule`, and
  `rules: { schedules: true }` keeps a job for scheduled pipelines only. A schedule runs with the rights of whoever saved
  it last, checked at each run, at most every 5 minutes; runs missed while the server was down start one pipeline, not
  one each. "Run now" starts it at once with the caller's rights. The migration is `0016_pipeline_schedules.sql`.
- Run a pipeline by hand on a branch or a tag, with variables for its jobs, from the pipeline list, with
  `POST /api/repositories/{id}/pipelines`, or with `fgit pipeline run`. Its jobs get `CI_PIPELINE_SOURCE=web`. The
  variables can't take the name of a protected or masked variable of the repository, nor start with `CI_`.
- Jobs to start by hand: with `rules: { manual: true }`, a job waits until someone starts it from the pipeline page,
  with `POST /api/pipelines/{id}/jobs/{job_id}/play`, or with `fgit pipeline play --job`. Only the jobs that `needs` it
  wait with it, and the pipeline finishes without them. The job shows who started it. Contributors can, and on a
  protected branch only Maintainers; a manual job of a tag pipeline gets the protected variables when a Maintainer
  starts it. The migration is `0015_manual_pipelines.sql`.
- Run a finished pipeline again, or one failed job with what waited on it, from the pipeline page, with
  `POST /api/pipelines/{id}/rerun` and `/pipelines/{id}/jobs/{job_id}/rerun`, or with `fgit pipeline rerun`. It makes a
  new pipeline on the same commit, and the first one stays as it was. Contributors can, and on a protected branch only
  Maintainers.
- Predefined CI variables: a job now knows its commit, branch or tag, pipeline, merge request and repository, on both
  engines. They have GitLab's names (`CI_COMMIT_SHA`, `CI_COMMIT_BRANCH`, `CI_MERGE_REQUEST_ID`…) and win over a variable
  of the same name.
- Protected CI variables, the default for a new one. The protection changes from the settings, with
  `PATCH /api/repositories/{id}/ci-variables/{variable id}`, or with `fgit variable set --protected` and `--unprotected`,
  and replacing a value keeps it.
- A pipeline records the branch or the tag it was created for, shown in the interface and in the API (`branch`, `tag`).

### Changed

- The app and the website move to Gabarit 1.0, with a flatter look, light or dark. Menus and popovers open above their
  button when there is no room below, and stay inside the window.
- `GET /api/merge-requests/{id}/diff` sends the changed lines with 3 lines around them, and the commented ones, instead
  of every line of the changed files. `full=true` gives the whole files, `path` a single one, `bounded=true` leaves out
  the rows of the longest, and `hiddenRows` counts what is left out. `fgit mr diff` shows the shorter diff too.
- The website describes 0.2.0 in its five languages: `fgit` and how to install it, workflows, schedules, runners, reports
  and the visual editor, with new screenshots, a roadmap whose first version is ticked, and the memory of an empty instance
  measured again (about 90 MiB, on another machine than the 70 MiB of 0.1.2).
- The website looks like the application: the colours, ground, cards, tabs, buttons and badges of Gabarit 1.0.11, in the
  light theme and the dark one. Its header, titles and footer are no longer dark in the light theme.
- Rust 1.101.0 everywhere, and every crate updated, `kube` 5.3, `k8s-openapi` 0.29, `gix` 0.91,
  `jsonwebtoken` 12 and `webauthn-rs` 0.6 among them. Passkeys registered before the upgrade keep working. OpenSSL is no
  longer a dependency, and the Docker image is built without it. `fgit` reads tokens and secret values with `rpassword` 8.
- Angular 22.3.4 (CDK 22.3.6; CLI, build and SSR 22.3.2), `@masmarino/gabarit` 1.0.11, Storybook 11.1,
  `@analogjs/vite-plugin-angular` 3 and jsdom 31, and Node.js 26.15.1 for every build.
- Images: Alpine 3.25 for the application, PostgreSQL 18.7 on Alpine 3.25 (Helm chart 0.6.0, CI, `docker-compose.yml`),
  the current `docker:29-dind` daemon and the `alpine/git` v2.56.1 clone image of jobs.
- GitHub Actions: `actions/setup-node` 7.2.0, `azure/setup-helm` 5.1.0, `anchore/scan-action` 7.4.3,
  `docker/login-action` 4.8.0, `github/codeql-action/upload-sarif` 4.39.7 and the current `dtolnay/rust-toolchain`.

### Fixed

- A merge request opened by the pipeline editor gets its pipeline, like any other. Without one, a repository that requires
  a successful pipeline could never merge it.
- Creating an account, or changing one's e-mail, with an address another account already has answers 409 `email already in
  use`, whatever its case, instead of a server error, and the *Account* page says so.
- A repository with some twenty branches or tags can be cloned: Git then compresses its request, which the server didn't
  understand.
- Merging a merge request whose source or target branch was deleted says which one is gone, instead of a server error.
- Moving a card to *Done* on the board closes the issue like the button does: its author is notified and the
  `issue_closed` webhook is sent.
- On Kubernetes, the pipeline of a merge request finds its commit. It runs on a merge commit that no branch holds, so the
  clone didn't bring it and every job failed before its script.
- In the log of a Docker runner, a masked value that contains a shorter one is masked whole. Its end could stay readable.
- The reason a test e-mail could not be sent is in English like every message of the server, instead of French.
- The documentation is checked against the code, page by page: missing errors, fields and limits are added, and what the
  latest features changed is corrected.
- The description and the comments of a merge request are shown as the Markdown they are written in, like those of a
  ticket. A single line break stays one.
- Some twenty labels stayed in French in the other languages: the links to a group's members, the state of a webhook or
  of a milestone, the reviews of a merge request, the empty list of tickets, and others.
- The server answers 200 for the pages of the interface instead of 404, which kept search engines and uptime checks away
  from them. A missing file and an unknown API route still get a 404, the latter as JSON rather than as a page.
- The Modifications tab of a large merge request opens and responds without delay. The page built every line of every
  changed file before showing anything, even on the overview. It now shows the changes only, builds files as they come
  near the screen, and opens a very long one, or the unchanged lines of a file, when asked.
- The Modifications tab no longer says that nothing changed while the diff loads or when it can't be loaded.

### Security

- The code was audited before this version: the report, with what was fixed and what is left to the administrator, is in
  `security/audit-0.2.0.md`.
- Whatever gives a lasting access to an account asks for the password again, is told by e-mail and is in the audit log: Git
  tokens, access tokens, personal runners. A reset by an administrator revokes them all. A new e-mail address takes the
  password too, and the former one is told.
- A review and a merge are for the commit that was read: they are refused when others were pushed since. Whoever pushed to a
  merge request can't approve it.
- Only Maintainers move or delete a tag, and only its owner transfers or deletes a personal repository.
- Protected variables only go to pipelines started on a branch that was already protected, or on a tag when everyone who
  started something in it is a Maintainer. Waiting pipelines that start after the upgrade keep the former rule.
- Masked values that have several lines are hidden line by line, and a former value stays hidden for a week on Kubernetes.
- `SETTINGS_ENCRYPTION_KEY` can be replaced: give the former key as `SETTINGS_ENCRYPTION_KEY_PREVIOUS` for one start. Each
  secret is also bound to its place in the database.
- An administrator can limit the size of a repository and the number each person creates. The runners are shared out between
  the repositories that wait.
- Titles have 255 characters at most, texts 262 144, and an issue or a merge request 2 500 comments.
- Refused sign-ins and Git accesses leave the audit log after 90 days, and refused Git requests are limited to 60 a minute per
  address. The owner of an account is told when its second factor keeps being failed.
- The containers of `docker-compose.yml` have a read-only file system and no capability they don't need. Base images are
  pinned by digest, and the binaries of a release have a signed provenance: `gh attestation verify`.
- The server refuses to start with the `JWT_SECRET` of `.env.example`, which anyone can read, and no longer creates the first
  administrator with the example password. The example `SETTINGS_ENCRYPTION_KEY` logs an error at each start.
- A few unfinished Git requests, sent without an account, no longer hold up every clone and push: the access is decided before
  the body is read, and a body that stops coming is given up.
- What the server reads in a repository is limited, so that a small push can't exhaust its memory or a processor: files of more
  than 1 MiB are neither shown nor compared, and a merge request says when it is too large to be compared.
- Clones are sent as they are prepared instead of being held in memory, 32 at once. The ones after wait a minute, then get a 503.
- Only branches and tags can be pushed: other references can change what Git reads in place of a commit. The server ignores the
  replacements a repository may already have.
- The `git` commands of a merge, a suggestion or an edit in the browser are limited in time and, on Linux, in memory. A merge
  takes exactly the commit that was checked, and a rebase 500 commits at most.
- A pipeline has 500 jobs at most, and its YAML aliases are counted. The log of a job stops at 4 MiB, a CI variable is 64 KiB at
  most and a repository has 200 of them. The reference of the pipeline file has the whole list.
- Groups are nested 20 levels deep at most, and the names of accounts, groups and repositories have 100 characters.
- On Kubernetes, the jobs that receive the protected CI variables have their own caches, which no other branch can write to.
  They start empty after the upgrade. The former volumes stay, for the other jobs.
- A push moves 5 000 branches and tags at most, and a repository has 20 000 at most. A push that the server can't read, a signed
  one included, is refused.
- One account, runner or address has 8 clones and 3 pushes at once at most, so that slow clients no longer block the others.
  Without `TRUSTED_PROXY_CIDRS`, everyone behind a proxy who doesn't sign in shares one address. Each `git` process that serves a
  clone or receives a push has 2 GiB of memory at most, on Linux.
- Pushes, release files and artifacts are refused once less than a twentieth of the disk is free, 5 GiB at most.
- A repository has 500 pipelines waiting or running at most, a pipeline calls 20 workflows and names 20 cache keys at most, and what
  it holds is counted with the workflows it calls. The migrations are `0027_job_queue_indexes.sql` and
  `0028_trust_logs_and_quotas.sql`.
- Release files are written as they arrive, and the limits of CI variables hold for CI secrets too.
- Signing out in a tab signs the others out. Markdown no longer shows SVG nor MathML, and the API asks browsers to keep nothing.
- The default work folder of a runner is closed to the other users of the machine, and a runner warns when its server isn't
  reached over HTTPS. `fgit` no longer takes a folder name from the server without a check.
- Runner registration is limited to 30 requests a minute per address, sign-in bodies to 16 KiB, and the names given to failed
  sign-ins to 100 characters in the audit log.
- Masked values that overlap or touch are hidden together in the logs, and the token of a job is always hidden on Kubernetes.
- A job's `image` that starts with `-` is refused: Docker would read it as an option.
- `docker-compose.override.yml` publishes PostgreSQL on this machine only.
- `zbus`, `zvariant` (`fgit`) and `minimatch` (website) are updated for published advisories. `cargo audit` no longer
  ignores any advisory.
- The image of the website no longer has `curl`, which nothing used and which had open advisories.
- `zbus` 5.19.1 in `fgit` (RUSTSEC-2026-0724: on Linux, a local program could cut `fgit` off from the keyring).
- Since 0.1.9 every pushed branch runs its own pipeline file, so anyone who could push a branch could read every CI
  variable of the repository, by printing or sending it from a job. Protected variables no longer reach those jobs.
  Rotate the sensitive ones if you don't trust everyone who could push.
- `lettre` 0.11.26 (eleven advisories, among them SMTP command and header injection: RUSTSEC-2026-0561, RUSTSEC-2026-0668
  and RUSTSEC-2026-0669), `serde_json` 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650, RUSTSEC-2026-0659), `url` 2.5.9
  (RUSTSEC-2026-0592) and `kube-client` (RUSTSEC-2026-0600).
- `dompurify` 3.5.2 in the web app, which sanitises rendered Markdown (CVE-2026-144292, GHSA-qm7q-q8h9-jg8q).
- Build and development tools, none of them shipped: `vite` 8.3.8 (critical, GHSA-p4f5-76q4-ffq7: remote code execution
  through a development server exposed to the network), `cross-spawn` 7.1.2, `css-what` 8.1.0 and `minimatch` 11.0.20.

### Migrations

Sixteen migrations apply at startup, with no command to run. An older version no longer starts on the database afterwards:
going back means restoring a backup. Only `0013` changes what an instance does already, see "Before you upgrade" above.

- `0013_protected_ci_variables`: the protection of CI variables, and the branch or tag of a pipeline.
- `0014_pipeline_reruns`, `0015_manual_pipelines`, `0016_pipeline_schedules`, `0017_workflows`: how pipelines start.
- `0018_push_mirrors`: mirrors to another Git server.
- `0019_job_artifacts`, `0020_job_reports`: what a job keeps.
- `0021_scoped_runners`, `0022_kubernetes_and_runners`, `0023_host_runners`: where jobs run.
- `0024_user_theme`, `0026_user_last_language`: the theme and the language of an account.
- `0025_audit_log_index`, `0027_job_queue_indexes`: indexes.
- `0028_trust_logs_and_quotas`: the pipelines that may receive protected variables, the logs of jobs and the quotas. It
  measures the log of every job that is kept, so it takes longer on an instance with many.

## [0.1.9] - 2026-11-05

### Added

- `rules` on pipeline jobs: run a job only on some branches (`branches`), tags (`tags`), in merge request pipelines
  (`merge_requests`) or when certain files changed (`changes`). An unknown key in `rules` is an error, and the visual
  editor reads and edits them. A job that `needs` a job left out by its rules is left out too. When no job remains, a
  push creates no pipeline, and a merge request gets a pipeline that has already succeeded, so that it doesn't wait for
  a required one forever.
- `fgit`, a command-line client for people, scripts and AI agents (crate `ferrisgit-cli`): sign-in, repositories, issues,
  merge requests, pipelines and job logs, releases, CI variables and secrets, and raw API calls. `--json` and `--jq` on
  every command, no prompt without a terminal, results on stdout and messages on stderr, documented exit codes, `--help`
  with examples on every command. Binaries for Linux, macOS and Windows (x86_64 and arm64) are attached to each release,
  and it installs with `brew install masmarino/tap/fgit` or a one-line script on each system.
- API tokens (`fga_`), next to session JWTs on the REST API: scoped per area and level, always expiring, listed and
  revocable in Mon compte. A token reaches the intersection of its scopes and its owner's rights, can't manage
  credentials or the account, and any route without a rule is refused to it. Tokens also open Git over HTTP within their
  `repositories` scope. `fg_` Git tokens are unchanged, and still only open Git.
- Signing a terminal in from the web interface (device authorization, `/account/device`). The second factor is asked again
  on confirmation, and the token is only created when the terminal collects it, so it is never stored in clear.
- CI secrets on the REST API (`/repositories/{id}/ci-secrets`), by name. A secret is a masked CI variable, in the same
  list, so jobs and the web interface see no difference. These routes only touch secrets and refuse an empty value.
- A "Ligne de commande" section in the documentation.

### Changed

- A push now creates one pipeline for each branch and tag it creates or moves, on that commit and with that commit's
  pipeline file, instead of one pipeline on `HEAD` whatever was pushed. A work branch is now tested when it is pushed,
  a push to a branch with an open merge request runs two pipelines (use `rules` to keep one), and deleting a ref runs
  nothing. A push creates at most 20 pipelines.
- A release that creates its tag, through the web interface or the API and drafts included, now runs a pipeline for that
  tag as a pushed tag does, so that `rules: { tags: [...] }` jobs run for it. A release on an existing tag runs nothing.
- A pipeline file with no job at all no longer gives a pipeline that stays pending forever.
- A refusal for a token's scope answers 403. It's the first use of that status: everything else stays as documented.
- `POST /repositories/{id}/ci-variables` with `"masked": false` on the name of a secret answers 409 instead of unmasking it.

### Fixed

- A `git push` larger than `http.postBuffer` (1 MiB by default) no longer fails with a 403 on a repository that has
  protected branches, whichever branch it updates: the probe git sends first, a lone flush packet, was refused as a push
  that could not be checked. Protected branches are still checked on the push that follows.

### Migrations

One migration applies at startup, with no manual step: `0012_access_tokens` (API tokens, and the sign-ins of terminals
waiting for a confirmation).

## [0.1.8] - 2026-10-23

### Security

- Node.js 26.12.1 for every build of the web app and the site (Docker images, CI, `.nvmrc`, `engines`), from the
  October 21, 2026 security release: CVE-2026-111497 (out-of-bounds write in the Brotli decoder, remote code
  execution), CVE-2026-105482 (`dns.resolve` truncates names at a NUL character), CVE-2026-105483 and CVE-2026-106069
  (TLS certificate hostname check bypassed for IP addresses written in fullwidth digits or loosely resolved), and six
  medium and low ones (CVE-2026-105481, CVE-2026-106070 to CVE-2026-106074). Node.js only builds the static files and
  runs the tests: neither image runs it.
- `vite` 8.3.5 in `frontend/` and `website/`, through an npm override, since `@angular/build` 22.2.4 still pins 8.3.0
  (GHSA-587h-7wmj-h5pm, GHSA-9jrq-w75r-8gcw, GHSA-rq7h-c2jc-7f22, GHSA-vfpm-58rq-9qcg, GHSA-698v-4r3x-3vcv,
  GHSA-r825-w8mm-5pxw: development server only).
- `ctutils` 0.4.5 (RUSTSEC-2026-0385: non-constant-time mask generation and `u128` comparisons).

### Changed

- Helm chart 0.5.1 (the bundled PostgreSQL moves to 18.6).
- Rust 1.99.1 everywhere (`rust-toolchain.toml`, CI, the Docker image and FerrisGit's own pipeline), and every crate
  updated within its range, `gix` 0.90 among them (`hyper` 1.12, `aws-lc-rs` 1.18.2, `uuid` 1.29).
- Angular 22.2.4 (CLI, build, CDK, SSR), Storybook 10.6.3, `@analogjs/vite-plugin-angular` 2.9.2 and
  `typescript-eslint` 8.72.0; the lockfiles are regenerated.
- Images: PostgreSQL 18.6 (Helm chart and CI, pinned by digest), the `docker:29-dind` daemon and the `alpine/git`
  v2.54.0 clone image of jobs on their current digests, and FerrisGit's own pipeline on `rust:1.99.1`, `node:26.12.1`
  and the current `alpine:3.24`.
- The pipeline editor and the documentation suggest current images: `alpine:3.24` (instead of 3.20, past its end of
  life), `node:24`, `python:3.14`, `golang:1.27` and `docker:29-cli`.
- GitHub Actions: `Swatinem/rust-cache` 2.9.3, `github/codeql-action/upload-sarif` 4.39.1 and the current
  `dtolnay/rust-toolchain`.

## [0.1.7] - 2026-10-23

### Added

- Kubernetes jobs work on their repository like runner jobs: an init container clones the pipeline's commit into
  `/workspace` with a token that only reads that repository while the job runs, the repository's CI variables reach the
  job through a Secret created for it and deleted with its Pod, and masked values are hidden in its logs. The Pods reach
  the server at the new `JOB_SERVER_URL` (by default `PUBLIC_URL`; the Helm chart sets the in-cluster Service and lets the
  job Pods through its NetworkPolicy). The engine's Role may now create Secrets, never read or list them.
- Docker in jobs: an admin setting (Admin > Réglages > Exécution, off by default) that gives every job its own Docker
  daemon, a privileged `docker:dind` container removed with the job, with either engine: a native sidecar on Kubernetes,
  a container per job started by the runner. The job reaches it through a socket shared with it only, and finds the
  `docker` client with buildx and compose whatever its image (`dockerInJobs` in `GET /api/settings/public` and
  `PUT /api/admin/settings`).

### Changed

- The pipeline editor no longer greys out the tiles that need the repository or its secrets when the instance runs
  jobs with Kubernetes, and an empty pipeline offers its templates and proposal there too. The image tile builds with
  the job's own Docker daemon, or with a remote one named by the `DOCKER_HOST` secret, and says so when the instance
  gives jobs no Docker.
- Helm chart `0.5.0`: `JOB_SERVER_URL` set to the in-cluster Service, the job Pods let through the NetworkPolicy to the
  server, and the engine's Role allowed to create Secrets.

### Fixed

- A runner job of a group repository cloned from the owner's path instead of the group's, and failed.

### Migrations

One migration applies at startup, with no manual step: `0011_job_containers` (the "Docker in jobs" setting, and the
clone tokens of Kubernetes jobs).

## [0.1.6] - 2026-10-22

### Added

- Choosing the interface language: it still opens in the browser's language, and now switches on the fly from a
  language menu on the public pages and the sign-in page, kept in the browser for a visitor, and from *Mon compte >
  Profil*, saved on the account so that every device it signs in on follows it (*Langue du navigateur* goes back to the
  browser's). Dates, numbers and relative times switch along with the text. `GET /api/auth/me` returns `language`
  (`null` while the account follows the browser) and `PUT /api/auth/me/language` saves it.
- Required approvals and checks on protected branches: a protection rule can require a number of approvals (on top of
  the repository's setting, the higher one applying) and named checks that must have succeeded on the merge request's
  current source commit: `pipeline` for its pipeline, `pipeline/<job>` for one of its jobs, so later quality gates and
  scans can plug in by name (`requiredApprovals` and `requiredChecks` on `/api/repositories/{id}/protected-branches`,
  editable with `PUT`). `GET /api/merge-requests/{id}/mergeability` lists each condition, met or missing; a refused
  merge names every missing one, and the merge request page shows them in a *Conditions de fusion* panel, with
  *Fusionner* disabled until they are met.
- Protected branches: under *Réglages > Branches protégées*, Maintainers protect branches by name or with a `*` pattern
  (`release/*`). Nobody pushes to a protected branch, its owner included: an update, a force push or a deletion is
  refused over Git HTTP, and `git push` prints why (`branch 'main' is protected: push to another branch and open a merge
  request`). Changes arrive through a merge request, whose merge still moves the branch; a Maintainer may create a
  protected branch that does not exist yet, so `main` can be protected before the first push. A push touching a
  protected branch is refused as a whole, and a suggestion cannot be applied to a protected source branch. The rules are
  served at `/api/repositories/{id}/protected-branches`.
- Merge request pipelines: an open merge request runs a pipeline on its source branch merged into its target branch,
  when it is opened and at each new commit of the source branch (push or applied suggestion). The merge commit is kept
  under a hidden ref, `refs/merge-requests/<id>/merge`, that clients neither see nor push to and that runners fetch by
  id. A new source commit cancels the run of the previous one if it is still going. The status shows in the merge
  request list, in a *Pipeline* panel of the merge request page and in its timeline, and the pipeline list marks these
  runs. *Réglages > Pipeline* can require the latest one to succeed before a merge (`pipelineMustSucceed`), and a
  refused merge now says why. Docker runners must be upgraded to fetch the merge commit.
- Squash and rebase merges: next to *Fusionner*, a merge request can land as a merge commit, as one squashed commit
  (titled after the merge request and credited to its author) or rebased onto the target (each commit replayed, keeping
  its author, date and message, with no merge commit; a branch holding merge commits is refused). Each repository picks
  its default method under *Réglages > Pipeline* (`defaultMergeMethod`), used when a merge names none
  (`POST /api/merge-requests/{id}/merge` takes an optional `{ "method": … }`). The source branch is never rewritten, and
  the timeline says when a merge was a squash or a rebase.
- Renaming and transferring a repository: under *Réglages > Informations > Nom et emplacement*, a Maintainer changes a
  repository's name, or moves it to their own namespace or to a group they maintain (`PATCH
  /api/repositories/by-id/{id}` with `name` and/or `namespace`). The repository and its wiki move on disk, and the old
  path is kept as a redirect: Git clones, fetches and pushes through it, the API and `/api/resolve` answer with the
  repository as it is now (`path` gives its current address), and the interface, public pages included, moves to the
  new address. A redirect ends once another repository takes that path.
- A visual pipeline editor: from a repository's pipeline list, or the quick search, "Éditer la pipeline" opens the
  stages as columns and the jobs as cards to drag between them, or the YAML itself, the two views describing the same
  file. Contributors and above are offered it. The server's own parser reads, writes and checks it
  (`POST /api/pipeline-definitions/parse` and `/render`), reports every mistake at once instead of the first, and the
  editor says what a rewrite would lose (comments, keys FerrisGit does not know). Typed YAML is saved as it is, comments
  included.
- Working in the editor is safe to try: every change to the cards can be undone and redone, from the toolbar or with ⌘Z
  and ⇧⌘Z (Ctrl+Z and Ctrl+Y), keystrokes in one field making one step. Leaving the editor, or closing the tab, with
  changes that were not proposed asks first; "Revenir au fichier du dépôt" asks too, and is only offered once something
  changed. A job's ⋮ menu edits, duplicates, moves or deletes it. A card shows the job's main (last) command, and pointing
  at one marks in indigo the jobs it waits for (full border) and those that wait for it (dashed); a job the server
  refuses is tinted red. The produced file is coloured like the code browser, with line numbers.
- The editor draws each job's `needs` as curves between the cards, the same as a running pipeline's page; the ties of
  the pointed job stand out in indigo, and a need the server refuses (on a job of a later stage) is dashed red.
- The editor proposes a pipeline made for the repository: it reads the default branch's projects (Rust, Node and its
  frameworks, Go, Python, up to three folders down) and lays out check, test and build jobs for each, with the versions,
  package manager and scripts the project names (`GET /api/repositories/{id}/pipeline-definition/profile`), saying which
  files it read. A Dockerfile or a Helm chart is pointed at with the tile that would ship it. On a pipeline that has
  jobs, "Ajouter un job" offers first the predicted jobs it lacks.
- The cards view is meant to build a whole pipeline without writing YAML: starting templates (Rust, Node or Angular, Go,
  an application published as an image), a catalogue of ready-made job tiles by purpose (compile, test, check the code,
  package, deploy and notify, or an empty job), commands as an editable list, common images and caches to pick, and a
  help bubble on every notion, opened by a click so it also works on a phone.
- Deploying from the editor: tiles with a short form for building and publishing a Docker image (against a remote
  daemon, since runners give jobs no Docker of their own), deploying to a virtual machine over SSH (running commands, or
  copying a folder with rsync, with the server's fingerprint checked by default), and deploying to Kubernetes
  (`kubectl apply`, changing the image of a Deployment or restarting it and waiting for it, Helm). The form shows the
  commands as the answers change, checks every answer that ends up in a command, and lists the secrets the job reads,
  saying which the repository has. Two templates chain tests, image and deployment. When the instance runs jobs with
  Kubernetes, whose Pods get neither the repository's secrets nor a copy of the repository, the tiles that need either
  are greyed out with the reason, and an empty pipeline offers neither templates nor a proposal but says why.
- Variables and secrets in the editor: an "Insert a variable" menu that writes `$NAME` at the cursor, a warning on a job
  variable that looks like a secret with a button that saves it as an encrypted secret of the repository and removes it
  from the file, the secrets the jobs read and the repository lacks, which jobs read each secret, and a notice when the
  instance runs Kubernetes, which does not pass repository secrets to jobs. Creating the secrets is for maintainers.
  The secret form of the repository settings refuses a name an environment variable cannot have, and so does the server
  (`POST /api/repositories/{id}/ci-variables` answers `400`).
- "Proposer la modification" saves the file the way any change is made: on a new `pipeline-editor/…` branch, in a commit
  by the author, with a merge request into the default branch, which is never written directly
  (`GET /api/repositories/{id}/pipeline-definition` and `POST …/pipeline-definition/proposal`). The file is read from,
  and written to, the path the repository's settings name. A file that changed on the default branch since the editor
  was opened is refused with `409` instead of overwritten.
- Helm chart: an external PostgreSQL, such as a CloudNativePG cluster, instead of the bundled one
  (`postgres.enabled: false` with `externalDatabase.existingSecret`, or `externalDatabase.url`). The production deploy
  keeps it with the `FERRISGIT_DATABASE_SECRET` repository variable.
## [0.1.5] - 2026-10-07

### Added

- The application can be installed from Safari's "Ajouter au Dock", a phone's home screen or Chrome's "Installer", and
  then opens in its own window. iOS shows the crab and the name FerrisGit instead of the first letter of the page title;
  Android gets an icon it can crop to its own shape. The bars take the graphite of the shell's header in both themes.
- FerrisGit is licensed under the Apache License 2.0 (`LICENSE`).

### Fixed

- The API documentation describes `POST /api/auth/logout-all` and the `createdAt` field of `GET /api/auth/me`.

## [0.1.4] - 2026-10-06

### Added

- A quick search, opened with ⌘K (Ctrl K on Windows and Linux), `/` or the search button in the header. Before anything
  is typed it offers the repositories opened last in this browser, the current repository's pages and, to those who
  can write, its "Nouveau ticket", "Nouvelle demande de fusion" and "Nouvelle page de wiki"; then the menu's pages and
  the global actions ("Nouveau dépôt", "Nouveau groupe", "Déconnexion"). Typing filters them at once, accents ignored,
  then adds the repositories, tickets and merge requests the server finds, and a link to the full results page. The
  administration pages, and the users found, are only offered to administrators.
- The account page says since when the account exists, and ends on a "Sessions" card: "Se déconnecter partout" ends
  every session of the account, this one included (`POST /auth/logout-all`, recorded as a security event); the Git
  access tokens stay.

### Changed

- The interface's text moved out of the code into a translation file, `frontend/public/i18n/fr.json`, read with
  Transloco and loaded before the first page; dates, durations, sizes and numbers follow the language's locale instead
  of a fixed `fr-FR`, and plurals its own rules (« 0 dépôt », « 2 dépôts »). The tests fail on a missing or unused
  key, and on a language whose keys or parameters differ from French.
- The interface is translated into English, Spanish, Italian and German, and shown in the browser's language when it
  is one of them (French otherwise). The French wording of failures is now the same everywhere ("Impossible de …",
  "… n'a pas pu être …"), and a date written in full gets its "le" (or "on", "el"…) whatever the language.
- The "Exécution" settings only show the chosen engine's: the runners' for Docker, the cluster's for Kubernetes.
  "Exécution" and "Sécurité" now keep their changes until "Enregistrer", which sends them in one request and confirms
  with a notification, or says it failed and keeps them; "Annuler les modifications" puts everything back as saved.
- The administration menu is named "Administration" and opens on its "Tableau de bord": Tableau de bord, Utilisateurs,
  Santé, then Réglages.
- The interface takes the Ferris family's design from Gabarit 2.0: the palette, IBM Plex (now served from the package),
  the graphite shell and the sign-in page. The local theme, its map onto Gabarit's tokens and the shell's overrides are
  gone; the shell's breadcrumb, the repository switcher and the commit graph behind the sign-in panel stay. A few
  shades move slightly so every text reaches 7:1 on the page and on a panel: lighter secondary text in the dark theme,
  a slightly darker danger button.
- An administrator invites someone by e-mail address only: the invitee chooses their username, along with their
  password, on the page the invitation mail links to (`/invitation`). Until then the user list shows them by their
  address, and the API sends `username: null`. A registered account's link still goes to `/activate`, which only asks
  for the password. The interface uses Gabarit 2.2.1.

## [0.1.3] - 2026-10-05

### Added

- A "Ressources" documentation page with the memory, size and start-up figures of an empty instance, and how to
  measure them. An instance administrator cannot read other users' private repositories, through the API or through
  Git: a test now guards the rule.

### Changed

- The public website is rebuilt as a reference document: one page per subject (product, CI/CD, installation, security,
  roadmap), formal copy in the five languages, the measured footprint of an instance on the home page and the security
  headers of a real response on the security page. A page whose code cannot be fetched now loads again once instead of
  staying blank.

## [0.1.2] - 2026-10-03

### Added

- Accounts nobody activated are cleaned up, whether they came from an invitation or from a registration. When the link
  of the last mail has expired, a reminder with a fresh link and the deletion date is sent, which makes one a day, and
  the account is deleted 7 days after it was created, freeing its username and address. Activating is the only thing
  that stops it, and a resent invitation does not extend the delay. The server checks every hour; a reminder that
  cannot be sent leaves the stored link untouched and is retried. Without mail configured there are no reminders but
  the deletion still applies, and accounts already waiting when the server starts are covered too: those created more
  than 7 days ago are deleted at the first check.

### Changed

- Free registration now confirms the e-mail address. `POST /api/auth/register` takes a username and an address only,
  creates the account inactive (its password is unusable) and mails a link, valid for 24 hours and single use, to choose
  a password through `POST /api/auth/activate`. It answers `204` with no session, so nobody can register with an address
  they do not read. The sign-up page asks for the two fields and shows "Consultez votre boîte mail".
- Registering again with the name and address of an account nobody has activated sends a new link and invalidates the
  previous one, instead of answering `409`, so that a lost message does not lock the name.
- Registration needs mail to be configured. Without SMTP, `GET /api/auth/config` reports `registrationEnabled: false`
  even when the switch is on, and `POST /api/auth/register` answers `503`. A confirmation message that cannot be sent
  also answers `503`, without the SMTP error.

## [0.1.1] - 2026-10-02

### Added

- Documentation at `/docs`, open to everyone and independent of the public pages switch: a user guide, the CI/CD
  reference, administration and self-hosting, and the REST API reference, in French, with search.
- A Helm chart in `helm/ferrisgit` (server, PostgreSQL, execution engine `Role`, `NetworkPolicy`, Traefik `Ingress` with
  a `letsencrypt-http` certificate by default, or cert-manager), which replaces the former `k8s/` manifests. The CI
  lints it on every push and deploys each version tag to Kubernetes with `helm upgrade --install --atomic`, pinned to the
  digest of the image it just pushed.
- `GET /healthz` (the process runs) and `GET /readyz` (the database answers within 2 seconds, `503` otherwise) next to
  `GET /health`, for the chart's startup, liveness and readiness probes.
- A repository's description and visibility can be edited (`PATCH /api/repositories/by-id/{id}`), and a root group can
  be created from the interface.
- The runners registration token, the concurrent jobs limit and the log retention have fields in the admin settings.
  The retention is now applied: a daily sweep clears the logs of finished jobs older than the limit.
- A pushed pipeline file that is present but invalid creates a failed pipeline carrying the parser's message, shown in
  the interface, instead of a line in the server log. A `needs` cycle is refused by the parser.
- The server shuts down gracefully on `SIGTERM`.

### Changed

- Stages are barriers. A job without `needs` waits for every job of the earlier stages, and the jobs that can no longer
  start after a failure are `skipped`, so a pipeline ends instead of waiting forever. A pipeline is `running` as soon as
  a job has started.
- Anonymous Git reads of a public repository, and of its wiki, follow the "Pages publiques" switch: switched off, they
  get the same answer as a private repository.
- Creating and commenting on an issue needs the Contributor role. Assignees and collaborator management take the role
  inherited from a group into account.
- The Merge button only shows for the people the server lets merge, and the token screens say a token is for Git over
  HTTPS, not for the REST API.

### Migrations

Two migrations apply at startup, with no manual step: `0003_pipeline_errors` (the error of an invalid pipeline file,
and the `skipped` job status) and `0004_job_log_retention` (which job logs the retention sweep has cleared).

### Upgrading from 0.1.0

- A pipeline whose stages relied on running in parallel now runs stage after stage: add `needs` between jobs, or put
  the jobs in the same stage, if that is not what you want.
- To deploy with the Helm chart instead of the `k8s/` manifests, follow "Déploiement sur Kubernetes" in the
  documentation: the chart needs an image that serves `/healthz` and `/readyz`, so `0.1.1` or later.

## [0.1.0] - 2026-10-01

First release.

### Added

**Hosting and collaboration**

- Git over HTTP (smart protocol): clone, fetch and push, authenticated with your username and a personal API token.
- Repositories owned by a user or nested inside hierarchical groups, public or private, with per-repository and
  per-group roles (Reader, Contributor, Maintainer).
- Merge requests with threaded inline comments, code suggestions that can be applied from the interface, approvals and
  change requests, conflict detection and a timeline.
- Issues with labels, milestones, assignees and a kanban board.
- Wikis stored as a Git repository of their own, releases with attached assets, and repository stars.
- Webhooks for merge request, collaborator, pipeline and issue events, with secrets encrypted at rest.
- In-app notifications, search, a personal dashboard and repository language statistics.
- Public pages: visitors without an account can browse public repositories read-only (catalogue, README, files,
  commits, releases and release assets). An administrator switches them off, and search engine indexing is a separate
  switch that is off by default (`X-Robots-Tag` and `/robots.txt`).

**CI/CD**

- Pipelines described in a `.ferrisgit-ci.yml` file at the root of the repository.
- Two execution engines: Docker runners (the `ferrisgit-runner` binary polling the server) or Kubernetes, where each
  job runs as a Pod.
- Per-repository CI variables, encrypted at rest, and per-job caches.

**Accounts and administration**

- Mandatory multi-factor authentication for every account: TOTP, passkeys (WebAuthn) and single-use backup codes.
- Free registration behind an administrator switch, or accounts created by e-mail invitation.
- Administrator tooling: user list and detail pages, invitations, password resets sent by e-mail, MFA resets,
  promotion and demotion of administrators, and deletion of a user with anonymisation of their contributions.
- Instance settings edited in the interface (SMTP, registration, public pages, execution engine, retention), a metrics
  dashboard and a health page.
- Personal API tokens.

**Security and operations**

- Passwords hashed with Argon2; secrets at rest (CI variables, webhook secrets, the SMTP password, TOTP secrets)
  encrypted with AES-GCM.
- A Content-Security-Policy on every response, per-IP rate limiting of the sign-in, registration, activation,
  password-reset, MFA and public endpoints, and audit events for administrator actions.
- A Docker image (`masmarino/ferrisgit`), Kubernetes manifests in `k8s/`, and a CI/CD pipeline that scans the sources
  and the image before publishing.

### Migrations

Two migrations apply at startup, with no manual step: `0001_init` (the schema) and `0002_public_pages` (the two public
pages switches in `system_settings`). See "Upgrades" in the README.

## Publishing a version

1. Set `version` in `[workspace.package]` of `Cargo.toml` to the new number and refresh `Cargo.lock`.
2. Add a `## [X.Y.Z] - YYYY-MM-DD` section at the top of this file, in the same format as above.
3. Merge to `main`, then push the tag `vX.Y.Z` on that commit.

The CI/CD workflow builds and publishes the image, then creates the GitHub release `vX.Y.Z` with the text of the matching
section, attaches the `fgit` binaries and their checksums, and updates the Homebrew formula in `Masmarino/homebrew-tap` if
the secret `HOMEBREW_TAP_TOKEN` exists. If the section is missing, only the release job fails (the
image is not affected): add it, then rerun the job.

To publish `fgit` on crates.io, run `cargo publish -p ferrisgit-cli` from that commit. The CI doesn't do it, since it would
need a registry token.

[0.2.2]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.2.2
[0.2.1]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.2.1
[0.2.0]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.2.0
[0.1.9]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.9
[0.1.8]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.8
[0.1.7]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.7
[0.1.6]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.6
[0.1.5]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.5
[0.1.4]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.4
[0.1.3]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.3
[0.1.2]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.2
[0.1.1]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.1
[0.1.0]: https://github.com/Masmarino/FerrisGit/releases/tag/v0.1.0

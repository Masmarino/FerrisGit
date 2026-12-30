# Security audit before 0.2.0

Issue [#153](https://github.com/Masmarino/FerrisGit/issues/153), December 2026. The code read is the one 0.2.0 ships, after the
clean-up of #152. To report a vulnerability, don't open an issue: use *Report a vulnerability* in the *Security* tab of the
repository.

**Result of the two passes: no critical finding, 16 high, 11 medium, 33 low.** The sixteen high findings are fixed. What is still
open is medium or low, and is marked so below.

The first pass went area by area. The second one went attacker by attacker, started from the fixes of the first, and found that
some of them were incomplete: H1, H2 and H3 below are corrected accordingly, and four findings are now rated high.

## Threat model

What is worth protecting: the code of private repositories, the CI variables (above all the protected ones, which deploy),
the accounts, and the server being there for everyone.

| Attacker | Has | Must not get |
|---|---|---|
| Anonymous visitor | The public pages, the sign-in form and Git over HTTP | A private repository or the proof that it exists, an account, a server that stops answering |
| Reader | An account and the read access to a repository | A write to it, its CI variables, another repository |
| Contributor | Pushes to unprotected branches, writes the pipeline that runs there | The protected variables, a protected branch, the rights of a Maintainer |
| The script of a job | A machine or a Pod of the runner, a token for its own repository, its variables | Another job's variables, another repository, the server's own secrets |
| A compromised runner | The token of a runner: reads what it serves, receives the variables of its jobs | A repository it doesn't serve, a push, an account |
| Another tenant of the cluster | The network of the cluster | The database, the jobs' Secrets, the server's Secrets |

Trusted: the administrators of the instance, whoever holds the server's environment variables, and the reverse proxy listed in
`TRUSTED_PROXY_CIDRS`. A runner that runs jobs directly on its machine isolates nothing, by design: the documentation says so.

## How it was done

Each area of #153 was read route by route: authentication, authorization, CI, Git, web, data, deployment, supply chain.
The second pass read it again from the side of each attacker, and called 125 operations of the API as five different roles on a
throwaway server: no wrong access was found. Every finding was then checked again in the code. *Reproduced* means a test fails without the fix; *read* means the code
confirms it; *to confirm* means it is likely and hasn't been measured or tested.

Severity: **critical**, an anonymous visitor takes over a default instance; **high**, a limited attacker gets protected secrets or
an administrator's rights, or stops the server for everyone; **medium**, the same with a condition or a helping hand, or a lasting
loss of control; **low**, limited effect or unlikely conditions.

## High findings, all fixed

### H1. A few unfinished requests blocked all Git access

- **Who**: anyone, without an account.
- **Cause**: the body of a Git request was read before the caller was authenticated, in one of eight places, with no timeout.
- **Reproduce**: `unfinished_anonymous_requests_do_not_hold_up_the_others` (`ferrisgit-api`, `git_availability_flow`).
- **Fix**: the access is decided first. A body is given up after a minute without a byte, or an hour in all, and only an
  authenticated push takes a place, which it keeps until Git has stored it. A fetch may send 10 MiB in two minutes. Whoever
  finds no place for a minute gets a 503.
- **What remains** (low): the places are shared by the whole instance. An account that can push somewhere can still hold the
  eight places of pushes by sending very slowly, and a visitor those of clones.

### H2. A tiny push could hold millions of paths

- **Who**: a Contributor, or anyone who can create a repository. Anyone could then trigger the walk on a public one.
- **Cause**: folders that contain each other several times cost nothing to store, and every walk followed them to the end.
- **Reproduce**: `a_few_trees_that_hold_millions_of_paths_are_not_walked_to_the_end`, `folders_nested_too_deep_are_not_followed`
  and `empty_folders_count_in_what_the_languages_are_worth_reading` (`ferrisgit-infrastructure`, `gix_reader`).
- **Fix**: one budget for every walk (200 000 entries, 32 MiB of paths, 128 levels), and identical folders are no longer compared.
  The second pass added submodules and wiki pages to what is counted.

### H3. Large files were loaded whole

- **Who**: the same as H2.
- **Cause**: the size of a file was never read before its content, and a diff had no time limit.
- **Reproduce**: `a_file_too_large_to_be_shown_is_never_loaded` (`gix_reader`).
- **Fix**: 1 MiB for a file that is shown, compared or read as a pipeline; 64 MiB for any object; a diff stops at 32 MiB,
  400 000 lines or 10 seconds. The merge request says which files are too large. This only covered what the server reads by
  itself: H8 covers the `git` commands it starts.

### H4. On Kubernetes, any branch could poison the cache of protected jobs

- **Who**: a Contributor, on an instance that uses the Kubernetes engine and caches.
- **Cause**: a cache volume belonged to a repository and a key, whatever the branch.
- **Check**: `a_protected_job_never_shares_a_cache_whatever_the_key` (`kubernetes/cache.rs`). Not tried on a real cluster.
- **Fix**: the jobs that receive the protected variables have their own volumes.

### H5. The server started with the example secrets

- **Who**: anyone, on an instance that kept the values of `.env.example`.
- **Cause**: the example `JWT_SECRET` is public and long enough to be accepted, and it signs the sessions.
- **Check**: `the_example_jwt_secret_is_refused` (`ferrisgit-api`, `config.rs`) and
  `skips_bootstrap_when_the_password_is_the_example_one`.
- **Fix**: the server refuses to start with that `JWT_SECRET` and doesn't create the first administrator with the example
  password. The example `SETTINGS_ENCRYPTION_KEY` only logs an error: it can't be changed without losing what it encrypted,
  so refusing it would lock out an instance that already uses it.

### H6. A push could change what Git reads in place of a commit

- **Who**: a Contributor.
- **Cause**: every kind of reference was accepted from a push, those Git uses to replace an object included.
- **Check**: `only_branches_and_tags_are_pushed` (`git_hosting_flow`) and the replacement test of `gix_reader`.
- **Fix**: only branches and tags are pushed, and the server ignores replacements wherever it reads, those already there too.

### H7. The texts of a commit had no limit

- **Who**: a Contributor, or anyone who can create a repository.
- **Cause**: the subject and the author of a commit were sent whole, once per commit or per file of a page.
- **Check**: the test of long subjects and authors of `gix_reader`.
- **Fix**: 1 000 bytes for a subject, 255 for a name or an address.

### H8. The `git` commands the server starts had no limit

- **Who**: a Contributor, with a merge, a suggestion or an edit in the browser.
- **Cause**: the budget of H2 only covered the reads that don't go through the `git` command.
- **Check**: the tests of `git_merge_executor` and `gix_reader` on trees measured first.
- **Fix**: the trees are measured before `git` is started. A command stops after two minutes, eight run at once, and each has
  1 GiB of memory on Linux. A rebase takes 500 commits at most.

### H9. Masking a log could take very long

- **Who**: a Maintainer who chooses the variables, or a Contributor whose job prints a lot.
- **Cause**: the first fix of L16 kept every place where a value was found. Values that overlap a lot made that list huge.
- **Check**: `many_overlapping_values_in_a_long_log_are_hidden_quickly` (server) and its twin in `ferrisgit-runner`.
- **Fix**: one pass over the log for each value, with one mark per byte. A variable is 64 KiB at most, and a repository has 200.

### H10. A pipeline could have any number of jobs

- **Who**: a Contributor.
- **Cause**: jobs were compared with one another, again and again, and a workflow was read once per job that called it.
- **Check**: `a_pipeline_with_too_much_in_it_is_refused_before_the_other_checks` and
  `the_jobs_of_the_largest_pipeline_are_sorted_out_quickly` (`ferrisgit-domain`).
- **Fix**: 500 jobs, called workflows included, 100 stages and 1 000 `changes` patterns; dependencies are worked out once.

### H11. A small pipeline file could stand for a huge one

- **Who**: any account, through the pipeline editor.
- **Cause**: YAML aliases were replaced without counting what they stand for.
- **Check**: `what_aliases_stand_for_is_counted` (`ferrisgit-domain`, `yaml_budget`).
- **Fix**: what the file holds is counted first, without keeping it: 100 000 values and 4 MiB of text.

### H12. Groups could be nested without end

- **Who**: any account.
- **Cause**: the list of the groups one can write to asked for the ancestors of each of them, with every description.
- **Check**: `groups_have_a_limited_depth_name_and_description` (`ferrisgit-application`).
- **Fix**: 20 levels, 100 characters for a name, 2 000 for a description, and a single query for the list.

### M1, M9, M10 and L10, raised to high

Reading them from the attacker's side showed that one account, or none at all, was enough to stop the server. They keep their
number in the tables below, and are fixed.

The code behind H1 to H3, H5 to H8, H10 to H12, M1, M10 and L10 was in 0.1.9 already, at least in part.

## Medium findings

| # | Finding | Who | Evidence | Status |
|---|---|---|---|---|
| M1 | **High. Clones were buffered whole in memory**, with no limit on how many ran at once. They are now streamed, 32 at once, and a client that stops reading is dropped after a minute. | Anonymous, on a large public repository | Tested | Fixed |
| M2 | **The audit log can be filled up.** The name given to a failed sign-in or Git access is stored whatever its length, sign-in accepts bodies of 2 MB, failed Git access isn't rate limited, and nothing is ever purged. | Anonymous | Read | Fixed for the length and the body size; the Git rate limit and the retention are open |
| M3 | **A stolen session becomes lasting access.** Creating a Git token, an API token or a personal runner asks for neither the password nor the second factor. A new Git token or runner sends no e-mail and isn't in the audit log. All of them survive a password or MFA reset by an administrator, who can't revoke tokens. | Whoever holds a session | Read | Open |
| M4 | **The e-mail address changes with a session alone**: no password, no confirmation of the new address, no notice to the old one, nothing in the audit log. A later reset link goes to the new address. | Whoever holds a session | Read | Open |
| M5 | **Runner registration tokens can be guessed without limit.** Serious only for a short token typed by an administrator: the generated one has 256 bits. | Anonymous | Read | Fixed with a limit per address; a minimum length is open |
| M6 | **Merging and approving aren't tied to the commit that was reviewed.** A push that arrives while the page is open is merged unseen, and whoever pushes to someone else's merge request can approve it. Fix: send the expected commit with the merge and the review, answer 409 when it moved, merge exactly that commit. | Contributor | Tested for the server's part | Fixed in part: the commit that is merged is the one whose pipeline and approvals were checked. A push made while the page is open, and approving one's own push, are open |
| M7 | **A Contributor can move or delete any tag with `git push`**, a release's included, and an active push mirror forwards it. The documentation reserves deleting tags to Maintainers. Fix: protected tags, or at least those of releases. | Contributor | Read | Open |
| M8 | **A tag pipeline prepared by a Contributor gets the protected variables when a Maintainer starts its manual job.** Neither who started the pipeline, nor its run variables, nor who made the tag is shown at that moment. The same holds when a Maintainer runs the pipeline again: it keeps the commit and the run variables of the Contributor. Fix: require that a Maintainer started the pipeline as well, or show all of it before starting. | Contributor, with a Maintainer's click | Read | Open |
| M9 | **High. One report upload could use a lot of memory.** Up to 50 MiB of JSON was parsed into a full tree just to check its header. Only the header is kept now, and eight reports are received at once. | Any job | Read | Fixed |
| M10 | **High. Job logs had no limit**, and each new piece reloaded the whole log. A log now stops at 4 MiB, those of a pipeline are sent within 32 MiB, and a runner groups its lines and cuts one at 256 KiB. | Contributor | Tested | Fixed |
| M11 | **A push gave its place back before Git had stored it**, so more than eight could be held in memory, and the bodies of fetches weren't counted at all. | Contributor; anonymous for fetches | Read | Fixed |
| M12 | **Submodules weren't counted** by the budget of H2. | Contributor | Read | Fixed |
| M13 | **The pipeline of a tag could run for another commit than the one pushed**, when the tag moved in between. | Contributor | Tested | Fixed |
| M14 | **A collaborator who is a Maintainer can transfer or delete a personal repository**, away from its owner. Whether only the owner should be able to is a product decision. | Maintainer of someone else's repository | Read | Open |

## Low findings

| # | Finding | Evidence | Status |
|---|---|---|---|
| L1 | Whoever knows a password can use up the attempts at the second factor, which are shared with the owner's own password change: the owner is locked out of it meanwhile. Repeated failures don't alert the owner. | Read | Open |
| L2 | An API token can create credentials that outlive it: a runner with `pipelines:write` and `repositories:write`, an administrator account with `admin:write`. | Read | Open |
| L3 | With open registration, registering the same pending name and address again sends the e-mail again each time, and cancels the previous link. | Read | Open |
| L4 | The answer to a Git request may take longer for a private repository than for an unknown one, which would reveal its name. | To confirm | Open |
| L5 | A sign-in already under way during a password change may stay valid. The second factor is still required. | To confirm | Open |
| L6 | A job left waiting on an unprotected branch gets the protected variables if a rule covers the name of its branch before it starts. | Read | Open |
| L7 | A job's `image` that starts with `-` is read by Docker as an option. | Read | Fixed |
| L8 | On Kubernetes, logs are masked with the values at the end of the job: one replaced or deleted while the job runs is stored in clear. | Read | Open |
| L9 | On a Docker runner's machine, the runner's token is in the `git clone` command line, and the job's folder isn't closed to other local users. | Read | Open |
| L10 | **High.** Listing a folder with many files looked for the last commit of each one separately. One walk now serves the whole folder, for 2 seconds and 5 000 entries at most. Anonymous on a public repository. | Tested | Fixed |
| L11 | The older Git protocol, file by file, is served too and may show the hidden merge request refs. Some unusual requests are classified differently by FerrisGit and Git; no way to push was found. | To confirm | Fixed |
| L12 | The error for a refused webhook or mirror address contains the internal IP address it resolves to. | Read | Open |
| L13 | Someone who lost access to a repository still gets notifications, with titles, for the issues and merge requests they wrote. | Read | Open |
| L14 | The pipeline editor creates its branch without checking branch protection, for example with a `*` rule. | Read | Open |
| L15 | Merging and applying a suggestion write to a branch with an API token that only has `merge-requests:write`. The owner's role still applies. | Read | Open |
| L16 | When two masked values overlap in a log, the end of the second one stays readable. | Read | Fixed |
| L17 | On Kubernetes, a short masked value found inside a printed `CI_JOB_TOKEN` keeps the token from being masked. | Read | Fixed |
| L18 | `docker-compose.override.yml` publishes PostgreSQL on every network interface. | Read | Fixed |
| L19 | The containers of `docker-compose.yml` don't use a read-only file system, dropped capabilities or `no-new-privileges`. The Helm chart does. | Read | Open |
| L20 | In the Helm chart, job Pods run by default in the server's namespace, have no egress policy, and the whole cluster can reach the server unless `appIngressFrom` is set. | Read | Open |
| L21 | Base images are pinned by version, not by digest, and the release binaries have checksums but no signature. | Read | Open |
| L22 | Published advisories: RUSTSEC-2026-0740 (`zbus`), RUSTSEC-2026-0741 (`zvariant`), GHSA-p9q2-3w37-w9wr (`minimatch`, website only). | Read | Fixed |
| L23 | `SETTINGS_ENCRYPTION_KEY` can't be rotated (documented). | Read | Open |
| L24 | A Contributor can start the manual job of a tag pipeline that a Maintainer created. That job gets no protected variable, but the ones that `needs` it then start by themselves, with them. | Read | Open |
| L25 | Several lists have no pages, and several texts (issues, comments, releases, wiki pages) no limit of their own. | Read | Open |
| L26 | The history of a wiki page was read to its first commit. | Read | Fixed: 10 000 commits, 500 revisions |
| L27 | Changing one's e-mail address tells whether another account has it, and accepts addresses that are only loosely checked. | Read | Open |
| L28 | The right to push is checked before the body is received and not again after, which can be an hour later. | Read | Open |
| L29 | An administrator can't delete the account of someone who is the only member of a group. | Read | Open |
| L30 | An instance that already has an administrator with the example password isn't told so. | Read | Open |
| L31 | On Kubernetes, cancelling a pipeline that is being started can let its last jobs start. | Read | Open |
| L32 | An upload of artifacts that broke off could leave its unfinished file on the disk. | Read | Fixed |
| L33 | The example `10.42.0.0/16` for trusted proxies covers every Pod of a k3s cluster, those of the jobs included. | Read | Documented |
| L34 | The secrets that publish to Docker Hub and Homebrew aren't in a protected GitHub environment. | Read | Open |

## Hardening

- Demoting and removing the last Maintainer of a group are checked, but not atomically.
- A root group can take the name of a user with another case (`Alice` and `alice`).
- Encrypted secrets aren't bound to the row they belong to.

## Found sound

Password hashing, session signature and revocation, TOTP, backup codes and passkeys, reset and invitation links; the role check of every route, with no access to another repository's data and no way to raise one's role; protected variables on merge requests and unprotected branches; SQL, shell and path injection; XSS, CSRF and open redirects; address checks of webhooks and mirrors; secrets at rest; pinned GitHub Actions; a non-root image, and no cluster token in job Pods.

## Limits of this audit

It is mostly a reading of the code. Nothing was tested on a real cluster or against a running production instance, and the
container image was scanned by the CI only. The advice for administrators is in
[docs/administration/securite.md](../docs/administration/securite.md).

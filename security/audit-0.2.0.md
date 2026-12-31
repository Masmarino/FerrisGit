# Security audit before 0.2.0

Issue [#153](https://github.com/Masmarino/FerrisGit/issues/153), December 2026. The code read is the one 0.2.0 ships, after the
clean-up of #152. To report a vulnerability, don't open an issue: use *Report a vulnerability* in the *Security* tab of the
repository.

**Result of the three passes: no critical finding, 25 high, 19 medium, 53 low.** The twenty-five high findings are fixed, and so are
the medium ones. Of the low ones, four are fixed in part or only documented (L20, L27, L33, L34), because the rest can't be
decided in the code: their status says what is left to do.

The first pass went area by area. The second one went attacker by attacker, started from the fixes of the first, and found that
some of them were incomplete: H1, H2 and H3 below are corrected accordingly, and four findings are now rated high.

The third pass did the same with the fixes of the second, then read what had been read least: `fgit`, the runner, the web
interface, the deployment and the CI. Most of its nine high findings (H13 to H21) are a limit put in one place while another
place did the same work without it. It found none of that rank in the areas read last.

Everything that was medium or low was then fixed in the same branch instead of being filed for later. These last fixes were
tested, but no new pass read them.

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
throwaway server: no wrong access was found. The third one was four separate readings of the code (the second pass's fixes, `fgit`
and the runner, the web interface, the deployment and the CI), then a search for every path that reaches the same work as a fix. Every finding was then checked again in the code. *Reproduced* means a test fails without the fix; *read* means the code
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
- **What remained** was rated low, wrongly: see H20.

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
  itself: H8 covers the `git` commands it starts, and H16 how many reads run at once.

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
  1 GiB of memory on Linux. A rebase takes 500 commits at most. Clones, pushes and mirrors were left out: see H15.

### H9. Masking a log could take very long

- **Who**: a Maintainer who chooses the variables, or a Contributor whose job prints a lot.
- **Cause**: the first fix of L16 kept every place where a value was found. Values that overlap a lot made that list huge.
- **Check**: `many_overlapping_values_in_a_long_log_are_hidden_quickly` (server) and its twin in `ferrisgit-runner`.
- **Fix**: one pass over the log for each value, with one mark per byte. A variable is 64 KiB at most, and a repository has 200:
  this was checked on one of the two routes only, see H14.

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

### H13. Calling workflows multiplied the limits of a pipeline

- **Who**: a Contributor.
- **Cause**: H10 and H11 measured each file. What a call repeats for each job it brings, its `needs`, inputs and secrets, wasn't
  counted, and a file could call hundreds of others, each with a budget of its own.
- **Check**: `what_calls_stand_for_is_counted_before_they_are_replaced` and `a_need_named_twice_counts_once`
  (`ferrisgit-domain`, `workflow`).
- **Fix**: the whole is worked out before it is built: 500 jobs and 8 MiB in all, 20 different workflows called, 20 cache keys,
  and names of 100 characters.

### H14. CI secrets escaped the limits of CI variables

- **Who**: a Maintainer of any repository, so any account.
- **Cause**: secrets and variables are the same rows, written by two routes. H9 only limited one.
- **Reproduce**: `secrets_have_the_same_limits_as_variables` (`ferrisgit-api`, `ci_secrets_flow`).
- **Fix**: both go through the same check.

### H15. Clones, pushes and mirrors ran `git` without a memory limit

- **Who**: whoever chooses the content of a repository, then anyone who clones it.
- **Cause**: H8 only covered the commands the server starts for itself.
- **Check**: `the_memory_limit_holds_for_what_the_command_starts` (`ferrisgit-infrastructure`, `git_cli`).
- **Fix**: 2 GiB for each process on Linux, two threads and 256 MiB of window each to prepare a clone, and files over 50 MiB are
  no longer compared with others.

### H16. Any number of reads of a repository ran at once

- **Who**: anyone, on a public repository.
- **Cause**: each read had limits (H2, H3), and nothing limited how many there were. One whose client had left went on, too.
- **Fix**: sixteen at once. The others wait for thirty seconds, then get a 503. Read, no test of its own.

### H17. The files of a release were held whole in memory

- **Who**: a Maintainer of any repository, so any account.
- **Cause**: an upload of 100 MiB was read to its end before it was written, with no limit on how many came at once.
- **Check**: `a_file_that_breaks_off_leaves_nothing_behind` (`local_release_asset_storage`).
- **Fix**: written as it comes, and removed when it breaks off.

### H18. A repository could have any number of branches and tags

- **Who**: a Contributor.
- **Cause**: nearly every page lists them all, and followed a tag that names another tag without end.
- **Check**: `a_push_that_moves_too_many_refs_is_not_read_to_the_end` (`git_receive_pack`),
  `a_repository_has_room_for_so_many_refs` and `a_tag_of_a_tag_is_followed_and_a_long_chain_is_not` (`gix_reader`).
- **Fix**: 5 000 per push and 20 000 per repository, which only stops new ones; ten levels of tags.

### H19. Waiting pipelines slowed down every runner

- **Who**: a Contributor.
- **Cause**: a runner asks for a job every few seconds, and each time the server read all the jobs that waited, scripts included.
  Nothing limited how many could wait, nor how many merge requests of one branch a push started a pipeline for.
- **Check**: `past_the_most_that_can_wait_a_push_gets_a_failed_pipeline_and_a_person_an_error` (`create_pipeline`) and
  `a_claim_goes_past_the_pipelines_that_have_nothing_for_it_and_brings_the_script` (`job_store`).
- **Fix**: 500 pipelines waiting or running per repository, 20 merge request pipelines per push, and a claim that reads the jobs
  of twenty pipelines at a time, without their scripts.

### H20. A few slow clones blocked all Git access

- **Who**: anyone, on a public repository.
- **Cause**: a clone keeps its place until its client has read it, two hours at most, and the 32 places were everyone's. The
  first request of a push needs one too.
- **Check**: `no_client_can_have_all_the_places` (`ferrisgit-api`, `git_http`).
- **Fix**: eight clones and three pushes at once for one account, one token or one address. Those who don't sign in have places
  of their own, sixteen in all, and the lists of refs have others that no client can hold.

### H21. One account could fill the disk

- **Who**: any account.
- **Cause**: nothing limits what a repository, its releases and its artifacts take in all, and the database is often on the same
  disk.
- **Reproduce**: `nothing_large_is_taken_once_the_disk_is_nearly_full` (`ferrisgit-api`, `git_availability_flow`).
- **Fix**: pushes, release files and artifacts are refused once less than a twentieth of the disk is free, 5 GiB at most. The
  server goes on, but nobody can push until an administrator makes room: M22 is about quotas.

### M1, M9, M10 and L10, raised to high

Reading them from the attacker's side showed that one account, or none at all, was enough to stop the server. They keep their
number in the tables below, and are fixed.

The code behind H1 to H3, H5 to H8, H10 to H12, M1, M10 and L10 was in 0.1.9 already, at least in part. Where the findings of the
third pass were hasn't been checked version by version.

## Medium findings

| # | Finding | Who | Evidence | Status |
|---|---|---|---|---|
| M1 | **High. Clones were buffered whole in memory**, with no limit on how many ran at once. They are now streamed, 32 at once, and a client that stops reading is dropped after a minute. | Anonymous, on a large public repository | Tested | Fixed |
| M2 | **The audit log can be filled up.** The name given to a failed sign-in or Git access is stored whatever its length, sign-in accepts bodies of 2 MB, failed Git access isn't rate limited, and nothing is ever purged. | Anonymous | Read | Fixed: bounded names and bodies, 60 refused Git requests a minute per address, refusals kept 90 days |
| M3 | **A stolen session becomes lasting access.** Creating a Git token, an API token or a personal runner asks for neither the password nor the second factor. A new Git token or runner sends no e-mail and isn't in the audit log. All of them survive a password or MFA reset by an administrator, who can't revoke tokens. | Whoever holds a session | Read | Fixed: the password is asked, an e-mail is sent, the audit log records it, and a reset by an administrator revokes them. `a_session_alone_creates_no_lasting_access` |
| M4 | **The e-mail address changes with a session alone**: no password, no confirmation of the new address, no notice to the old one, nothing in the audit log. A later reset link goes to the new address. | Whoever holds a session | Read | Fixed: the password is asked, the former address is told, the audit log records it. The new address isn't confirmed. `changing_the_address_takes_the_password_and_tells_the_former_one` |
| M5 | **Runner registration tokens can be guessed without limit.** Serious only for a short token typed by an administrator: the generated one has 256 bits. | Anonymous | Read | Fixed: a limit per address, and 20 characters at least |
| M6 | **Merging and approving aren't tied to the commit that was reviewed.** A push that arrives while the page is open is merged unseen, and whoever pushes to someone else's merge request can approve it. Fix: send the expected commit with the merge and the review, answer 409 when it moved, merge exactly that commit. | Contributor | Tested for the server's part | Fixed: the review and the merge carry the commit that was read, and whoever pushed can't approve. `a_push_after_the_diff_was_read_stops_the_review_and_the_merge` |
| M7 | **A Contributor can move or delete any tag with `git push`**, a release's included, and an active push mirror forwards it. The documentation reserves deleting tags to Maintainers. Fix: protected tags, or at least those of releases. | Contributor | Read | Fixed: only Maintainers move or delete a tag. `a_contributor_creates_tags_and_leaves_the_existing_ones_alone` |
| M8 | **A tag pipeline prepared by a Contributor gets the protected variables when a Maintainer starts its manual job.** Neither who started the pipeline, nor its run variables, nor who made the tag is shown at that moment. The same holds when a Maintainer runs the pipeline again: it keeps the commit and the run variables of the Contributor. Fix: require that a Maintainer started the pipeline as well, or show all of it before starting. | Contributor, with a Maintainer's click | Read | Fixed: everyone who started the pipeline, the job or a manual job before it has to be a Maintainer |
| M9 | **High. One report upload could use a lot of memory.** Up to 50 MiB of JSON was parsed into a full tree just to check its header. Only the header is kept now, and eight reports are received at once. | Any job | Read | Fixed |
| M10 | **High. Job logs had no limit**, and each new piece reloaded the whole log. A log now stops at 4 MiB, those of a pipeline are sent within 32 MiB, and a runner groups its lines and cuts one at 256 KiB. | Contributor | Tested | Fixed |
| M11 | **A push gave its place back before Git had stored it**, so more than eight could be held in memory, and the bodies of fetches weren't counted at all. | Contributor; anonymous for fetches | Read | Fixed, completed by M15 |
| M12 | **Submodules weren't counted** by the budget of H2. | Contributor | Read | Fixed |
| M13 | **The pipeline of a tag could run for another commit than the one pushed**, when the tag moved in between. | Contributor | Tested | Fixed |
| M14 | **A collaborator who is a Maintainer can transfer or delete a personal repository**, away from its owner. Whether only the owner should be able to is a product decision. | Maintainer of someone else's repository | Read | Fixed: only the owner can. `only_its_owner_transfers_or_deletes_a_personal_repository` |
| M15 | **What follows a push was lost when its client left**, pipelines and protected merge requests' updates included, and its place was given back while Git still worked. | Contributor | Read | Fixed: a request goes on without its client |
| M16 | **A Kubernetes job has no resources, no deadline and no limit on its temporary volume**, and each cache key keeps a volume of 5 GiB. Defaults would stop jobs that work today. | Contributor | Read | Fixed: 6 hours and 20 GiB of disk by default, 20 cache keys. Limits of processor and memory are the administrator's to set. `a_pod_has_an_end_a_share_of_the_disk_and_no_way_to_more_rights` |
| M17 | **The runner's work folder, in `/tmp`, was open to the other users of the machine**, who could prepare it first. | A local user of the runner's machine | Tested | Fixed for the default folder |
| M18 | **A job in a Docker container has no limit of memory, processor or time**, and goes on after a cancellation (documented). | Contributor | Read | Fixed: 6 hours and 8 192 processes. Limits of processor and memory are the administrator's to set. A canceled job still goes on until its end or that limit (documented) |
| M19 | **`fgit repo clone` used the name sent by the server as a folder**, without a check. | A hostile server | Tested | Fixed |
| M20 | **`FERRISGIT_TOKEN` alone goes to the instance of the current folder's remote.** `fgit auth status` even sent it over plain HTTP, which the other commands refuse. | Whoever prepares the repository | Read | Fixed: refused without `FERRISGIT_HOST`. `a_remote_alone_does_not_choose_who_receives_the_token_of_the_environment` |
| M21 | **The documentation put the Windows runner's script, with its token, in a folder every account can write to.** | A local user of the runner's machine | Read | Fixed |
| M22 | **No quota per account or repository**, on the disk nor on the shared runners. | Any account | Read | Fixed: an administrator can limit the size of a repository and how many each person creates (no limit by default), and runners are shared out between repositories. `a_repository_and_a_person_can_be_given_a_limit` |

## Low findings

| # | Finding | Evidence | Status |
|---|---|---|---|
| L1 | Whoever knows a password can use up the attempts at the second factor, which are shared with the owner's own password change: the owner is locked out of it meanwhile. Repeated failures don't alert the owner. | Read | Fixed: separate budgets, and the owner is told. `failing_the_second_factor_warns_the_owner_once_and_leaves_them_their_settings` |
| L2 | An API token can create credentials that outlive it: a runner with `pipelines:write` and `repositories:write`, an administrator account with `admin:write`. | Read | Fixed: these need a session. `an_administrators_token_creates_nothing_that_outlives_it` |
| L3 | With open registration, registering the same pending name and address again sends the e-mail again each time, and cancels the previous link. | Read | Fixed: a link every 10 minutes at most. `registering_again_at_once_neither_sends_nor_cancels_a_link` |
| L4 | The answer to a Git request may take longer for a private repository than for an unknown one, which would reveal its name. | To confirm | Fixed: both go through the same checks; the time itself wasn't measured. `a_repository_that_does_not_exist_is_refused_like_a_private_one` |
| L5 | A sign-in already under way during a password change may stay valid. The second factor is still required. | To confirm | Fixed: a session belongs to the password that was checked |
| L6 | A job left waiting on an unprotected branch gets the protected variables if a rule covers the name of its branch before it starts. | Read | Fixed: the branch has to be protected when the pipeline starts. `protecting_a_branch_later_trusts_nothing_that_already_started_on_it` |
| L7 | A job's `image` that starts with `-` is read by Docker as an option. | Read | Fixed |
| L8 | On Kubernetes, logs are masked with the values at the end of the job: one replaced or deleted while the job runs is stored in clear. | Read | Fixed: a former value stays masked for 7 days. `a_masked_value_is_remembered_for_a_while_after_it_changes` |
| L9 | On a Docker runner's machine, the runner's token is in the `git clone` command line. | Read | Fixed: it goes through the environment |
| L10 | **High.** Listing a folder with many files looked for the last commit of each one separately. One walk now serves the whole folder, for 2 seconds and 5 000 entries at most. Anonymous on a public repository. | Tested | Fixed |
| L11 | The older Git protocol, file by file, is served too and may show the hidden merge request refs. Some unusual requests are classified differently by FerrisGit and Git; no way to push was found. | To confirm | Fixed |
| L12 | The error for a refused webhook or mirror address contains the internal IP address it resolves to. | Read | Fixed |
| L13 | Someone who lost access to a repository still gets notifications, with titles, for the issues and merge requests they wrote. | Read | Fixed. `losing_access_ends_the_notifications` |
| L14 | The pipeline editor creates its branch without checking branch protection, for example with a `*` rule. | Read | Fixed. `the_pipeline_editor_creates_no_protected_branch_for_a_contributor` |
| L15 | Merging and applying a suggestion write to a branch with an API token that only has `merge-requests:write`. The owner's role still applies. | Read | Fixed: `repositories:write` is needed too. `what_writes_to_a_branch_takes_the_scope_of_a_push` |
| L16 | When two masked values overlap in a log, the end of the second one stays readable. | Read | Fixed |
| L17 | On Kubernetes, a short masked value found inside a printed `CI_JOB_TOKEN` keeps the token from being masked. | Read | Fixed |
| L18 | `docker-compose.override.yml` publishes PostgreSQL on every network interface. | Read | Fixed |
| L19 | The containers of `docker-compose.yml` don't use a read-only file system, dropped capabilities or `no-new-privileges`. The Helm chart does. | Read | Fixed. The hardened server container wasn't run |
| L20 | In the Helm chart, job Pods run by default in the server's namespace, have no egress policy, and the whole cluster can reach the server unless `appIngressFrom` is set. | Read | Fixed in part: a network policy keeps the Pods of jobs away from the private network. The chart can't guess `appIngressFrom`, and says so when it is empty; a namespace of their own is advised |
| L21 | Base images are pinned by version, not by digest, and the release binaries have checksums but no signature. | Read | Fixed: pinned by digest, and the binaries have a signed provenance |
| L22 | Published advisories: RUSTSEC-2026-0740 (`zbus`), RUSTSEC-2026-0741 (`zvariant`), GHSA-p9q2-3w37-w9wr (`minimatch`, website only). | Read | Fixed |
| L23 | `SETTINGS_ENCRYPTION_KEY` can't be rotated (documented). | Read | Fixed: `SETTINGS_ENCRYPTION_KEY_PREVIOUS`. `replacing_the_key_renews_every_secret_and_each_store_still_reads_its_own` |
| L24 | A Contributor can start the manual job of a tag pipeline that a Maintainer created. That job gets no protected variable, but the ones that `needs` it then start by themselves, with them. | Read | Fixed, as M8. `who_started_what_a_job_runs_after_is_found_through_the_jobs_in_between` |
| L25 | Several lists have no pages, and several texts (issues, comments, releases, wiki pages) no limit of their own. | Read | Fixed: pages of 500 for issues, merge requests, pipelines and releases, and a limit on every text. `long_lists_come_by_pages_and_long_texts_are_refused` |
| L26 | The history of a wiki page was read to its first commit. | Read | Fixed: 10 000 commits, 500 revisions |
| L27 | Changing one's e-mail address tells whether another account has it, and accepts addresses that are only loosely checked. | Read | Fixed in part: the password is asked first. A taken address is still refused as such, as at registration |
| L28 | The right to push is checked before the body is received and not again after, which can be an hour later. | Read | Fixed: checked again once the body is received |
| L29 | An administrator can't delete the account of someone who is the only member of a group. | Read | Fixed: the group goes to that administrator. `a_group_with_no_other_member_goes_to_the_acting_admin` |
| L30 | An instance that already has an administrator with the example password isn't told so. | Read | Fixed: said in the server's logs at each start |
| L31 | On Kubernetes, cancelling a pipeline that is being started can let its last jobs start. | Read | Fixed: the start stops, and a Pod created meanwhile is deleted. Not tried on a cluster |
| L32 | An upload of artifacts that broke off could leave its unfinished file on the disk. | Read | Fixed |
| L33 | The example `10.42.0.0/16` for trusted proxies covers every Pod of a k3s cluster, those of the jobs included. | Read | Documented |
| L34 | The secrets that publish to Docker Hub and Homebrew aren't in a protected GitHub environment. | Read | Fixed in the workflow, which uses the environment `publish`. Protecting it and moving the secrets there is done in the settings of the repository |
| L35 | Thousands of nested quotes in a comment broke the page that shows it. | Tested | Fixed: shown as written |
| L36 | Markdown let SVG and MathML through, which most ways around a sanitizer use. None was found here. | Tested | Fixed |
| L37 | The page's security policy didn't say where a form may send its content. | Read | Fixed |
| L38 | Signing out in a tab left the others signed in. | Tested | Fixed |
| L39 | The answers of the API didn't ask the browser not to keep them. | Read | Fixed |
| L40 | `fgit` printed some texts of the server as they came, and let through the invisible characters that reorder a line. | Read | Fixed |
| L41 | The documentation installed the runner without checking its checksum. | Read | Fixed |
| L42 | The runner said nothing when its server's address isn't HTTPS. | Read | Fixed: a warning |
| L43 | A runner doesn't mask a value that spans several lines. | Read | Fixed: each line of 8 characters or more. `a_value_of_several_lines_is_masked_line_by_line_too` |
| L44 | Deleting a repository left its Kubernetes jobs running, with their secrets. | Read | Fixed, for those deleted with an account too |
| L45 | A NUL byte in a log kept its job from ending. | Tested | Fixed |
| L46 | A cancellation stopped at the first job it could not stop. | Read | Fixed |
| L47 | The containers of Kubernetes jobs have no security context. | Read | Fixed: no way to more rights, and the default seccomp profile |
| L48 | The Helm chart gives the server the rights to run jobs, Secrets included, even when the engine isn't used. | Read | Fixed: off by default |
| L49 | Pushing a version tag again publishes its images and binaries over the former ones, whatever the commit. | Read | Fixed: refused when the version was published from another commit. A ruleset that protects `v*` tags is still advised |
| L50 | A `git` command that is stopped can leave a lock file, which blocks the next ones until it is removed. | Read | Fixed: removed after 3 hours. `what_a_stopped_git_left_is_removed_once_old_and_nothing_else_is` |
| L51 | One job can hold the eight places of reports by sending slowly. | Read | Fixed: two at once per job. `a_job_sends_two_reports_at_once_and_others_keep_their_turn` |
| L52 | Each piece of a log rewrites the whole log in the database. | Read | Fixed. `a_log_written_in_small_pieces_stays_whole_wherever_it_goes` |
| L53 | A push that the server couldn't read went through when no branch was protected. Signed pushes are among them, and started no pipeline. | Read | Fixed: refused |
| L54 | The jobs of the instance's runners are given in order of arrival: one repository can keep the others waiting. | Read | Fixed: the repository with the least running goes first. `a_repository_with_nothing_running_goes_before_one_that_keeps_runners_busy` |

## Hardening

Not findings, but done with them:

- Demoting and removing the last Maintainer of a group are checked and done one at a time.
- A root group can't take the name of a user with another case (`Alice` and `alice`).
- An encrypted secret is bound to the row it belongs to: copied elsewhere, it can't be read.
- Git checks the format of the objects it receives, except for old mistakes that existing repositories have.

## Known in the base image, not fixed upstream

The scans of the CI fail on what has a fix. Without that filter, Grype also lists these in the system packages of the
image, as of 2026-12-31. Alpine has no fixed package yet, not even in `edge`. The image takes the current packages each
time it is built, so the fix comes with the first build after Alpine publishes it.

| Advisory | Package | Severity | Why FerrisGit isn't exposed |
|---|---|---|---|
| CVE-2026-120664 | OpenSSL 3.5.10 | High | It takes a program that accepts certificates whose verification failed. The server doesn't use OpenSSL; `git` does, through curl, and refuses them |
| CVE-2026-157324 | BusyBox 1.38.0 | High | It is in the `httpd` server of BusyBox, which nothing starts |
| CVE-2026-157325 | BusyBox 1.38.0 | Medium | It leaks credentials written in the URL given to `wget`. The server never runs `wget`, and the artifacts container of a Kubernetes job sends its token in a header, to the FerrisGit server |

`cargo audit` ignores nothing any more: the two advisories it used to skip (RUSTSEC-2023-0071, `rsa`, and
RUSTSEC-2026-0724, `zbus`) are fixed in the locked versions.

## Found sound

Password hashing, session signature and revocation, TOTP, backup codes and passkeys, reset and invitation links; the role check of every route, with no access to another repository's data and no way to raise one's role; protected variables on merge requests and unprotected branches; SQL, shell and path injection; XSS, CSRF and open redirects; address checks of webhooks and mirrors; secrets at rest; pinned GitHub Actions; a non-root image, and no cluster token in job Pods.

## Limits of this audit

It is mostly a reading of the code, and each pass found what the one before had missed: another one likely would too. Nothing was tested on a real cluster, with a real Docker runner or against a running production instance. The server's
image was built, scanned without a filter and started once with the hardened settings of `docker-compose.yml`. The advice for administrators is in
[docs/administration/securite.md](../docs/administration/securite.md).

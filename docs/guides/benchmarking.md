---
description: 'Create benchmark scenarios from historic commits, run them locally, store each measured run as a sample, grade its result and compare samples with the recent baseline.'
---

# Benchmark a workflow

A benchmark measures how a workflow solves a task that you can repeat. The task is a scenario: a
start commit and a run input. Replaying a change your project already made is the typical one. Each
measured run is stored as a sample with its outcome, resulting change and a breakdown of the time,
tokens and cost of each node.

Scenarios are JSON files in `.zeroshot/benchmarks/` at the root of the checkout. Creating and listing
them needs Git, but no account, target or network access. Running one is a normal
[local run](../concepts/targets.md) with the connections and costs of its workflow. The result stays
on your machine unless you ask for a [push or a pull request](#push-the-result-or-open-a-pull-request).
A [grader](#grade-the-result) can judge the resulting change. The stored samples show how a scenario
developed over time and [what an experiment changed](#compare-samples).

## Create a scenario from a commit

Name the commit whose change you want to replay:

```console
zeroshot bench add-scenario --from-commit 3f9c2ab --name status-json
```

This writes `.zeroshot/benchmarks/status-json.json` and prints the scenario's `name`, `path`,
`repository`, `startCommit` and `referenceCommit`. `repository` is `null` when the scenario has none.

- The start commit is the parent of the named commit. For a merge commit it is the first parent. A
  commit without a parent cannot be replayed.
- The run input is `{"task": "MESSAGE"}` with the full commit message, which fits the built-in
  templates. Pass `--input FILE` to embed your own JSON instead. Check the message first: it may
  describe the solution instead of the task.
- Names have 1–64 letters, digits, `_` or `-` and start with a letter or digit. Without `--name`,
  the name is `commit-` and the first 12 characters of the commit hash.
- An existing scenario is never overwritten. Choose another name or delete the file.

To share scenarios, commit the files. If your project ignores `.zeroshot/`, adjust that rule or add
them with `git add -f`.

## Scenario file

```json
{
  "schema": "zeroshot.benchmark-scenario/v1",
  "repository": "https://github.com/acme/widgets.git",
  "startCommit": "8d1f0c7be2a94356f1d20c9b7a4e6835d0c1f2ab",
  "referenceCommit": "3f9c2ab4d5e60718293a4b5c6d7e8f9012345678",
  "input": {
    "task": "Add JSON output to the status command"
  }
}
```

| Field             | Required | Content                                                                        |
| ----------------- | -------- | ------------------------------------------------------------------------------ |
| `schema`          | yes      | Format version, exactly `zeroshot.benchmark-scenario/v1`                       |
| `repository`      | no       | Remote URL without credentials; left out when no single remote can be selected |
| `startCommit`     | yes      | Full hash of the commit to start from                                          |
| `referenceCommit` | no       | Full hash of the historic change                                               |
| `input`           | yes      | Run input as embedded JSON                                                     |
| `graph`           | no       | Path of a graph JSON file                                                      |
| `profile`         | no       | Saved profile as `[SCOPE:]NAME`, like `zeroshot run --profile`                 |
| `runtimePlan`     | no       | Path of an exact runtime plan JSON file, like `zeroshot run --runtime-config`  |
| `grader`          | no       | What [grades the result](#grade-the-result) of each measured run               |

The file name without `.json` is the scenario name. Unknown fields are rejected.

`bench add-scenario` stores the remote of the checked-out branch's upstream as `repository`. If the
branch has no upstream, or its remote is not usable, for example because the URL holds credentials,
the only usable remote is stored. With none or several, the field is left out. To record a specific
remote, configure an upstream before you run `bench add-scenario` or edit the file.

## Choose a graph, profile or runtime plan

`bench add-scenario` leaves out `graph`, `profile` and `runtimePlan`. The scenario then stands for
what a normal run uses: your default profile. Edit the file to choose something else:

| Fields                      | Meaning                                    |
| --------------------------- | ------------------------------------------ |
| none                        | The default profile                        |
| `profile`                   | The named profile                          |
| `runtimePlan`               | The default profile with this runtime plan |
| `profile` and `runtimePlan` | The named profile with this runtime plan   |
| `graph` and `runtimePlan`   | This graph with this runtime plan          |

`graph` cannot be combined with `profile`, and it needs a `runtimePlan` because a graph file has no
default runtime. Both paths are relative to the checkout root and must stay inside it: absolute
paths, `..` and symbolic links that lead outside the checkout are rejected. See the
[RuntimePlan reference](../reference/runtime-plan.md) for the exact runtime format.

To try something else for a single run, leave the file as it is and
[override the selection](#try-another-profile-or-runtime) with options of `bench run`.

## List scenarios

```console
zeroshot bench list
```

The JSON output holds every scenario's `name`, `startCommit` and whether it is `valid`. An invalid
scenario also has a `problem` that says what is wrong and how to fix it. The most common one is a
start commit missing from a shallow clone; `git fetch --unshallow` fetches it.

The check covers the file, the start commit, the grader's form and the files named by `graph` and
`runtimePlan`, also those of the grader. It does not check that a profile exists, since profiles
belong to you and not to the checkout, and it does not replace the admission checks of a run.

## Run a scenario

```console
zeroshot bench run status-json
```

The command starts a local run of the scenario, waits for its end and stores one sample. Meanwhile it
[streams its progress](#follow-the-progress) to stdout as newline-delimited JSON (NDJSON). The last line
holds the sample and its folder. Warnings and errors go to stderr.

| Option                          | Effect                                                                                                                    |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `--experiment NAME`             | Records the sample as part of this experiment. Without it, the sample is a baseline                                       |
| `--tag KEY=VALUE`               | Stores a label with the sample. Repeat it for several labels; each key may occur once                                     |
| `--profile NAME`                | Runs this [saved local profile](#try-another-profile-or-runtime) instead of the scenario's workflow. Needs `--experiment` |
| `--runtime-config FILE`         | Runs with this [exact runtime plan](#try-another-profile-or-runtime). Needs `--experiment`                                |
| `--uniform-runtime-config FILE` | Gives all agent nodes this [one configuration](#uniform-runtime-configuration). Needs `--experiment`                      |
| `--warmup`                      | First runs the scenario once without measuring it, for example to fill dependency caches                                  |
| `--push`                        | Pushes the result branch of the measured run to your Git remote                                                           |
| `--allow-pr`                    | Pushes the result branch and opens a draft pull request for it                                                            |
| `--source-provider`             | With `--allow-pr`: selects the [forge of the remote](#remote-and-login)                                                   |
| `--source-base-url`             | With `--source-provider`: the base URL of that forge                                                                      |

To measure a change to your workflow, run the scenario once without `--experiment` and once with it,
then [compare the samples](#compare-samples). One sample on each side is already useful. Agents solve
the same task differently every time, so more samples make the result firmer, but you never have to
repeat a run.

The warm-up is a complete run with its own token costs. It leaves no sample, branch or patch. If it
fails, the command reports that and still performs the measured run.

### Follow the progress

Each line of stdout is one JSON object, written as soon as something happens. With `--warmup`, `--push`
and a [review as grader](#grade-the-result), the stream looks like this, shortened:

```{ .text .docs-wide }
{"event":"stage_started","stage":"warmup"}
{"runId":"0199f3…01","stage":"warmup"}
{"recordedAt":…,"subscriptionId":"…","runId":"0199f3…01",…,"cursor":"…","status":{"phase":"running",…},"stage":"warmup"}
{"event":"stage_started","stage":"measured"}
{"runId":"0199f3…02"}
{"recordedAt":…,"subscriptionId":"…","runId":"0199f3…02",…,"cursor":"…","status":{"phase":"running",…}}
{"recordedAt":…,"subscriptionId":"…","runId":"0199f3…02",…,"cursor":"…","status":{"phase":"finished",…}}
{"event":"stage_started","stage":"delivery","sampleId":"0199f4…03","branch":"zeroshot-bench/…","remote":"https://…"}
{"event":"stage_started","stage":"grading","sampleId":"0199f4…03"}
{"runId":"0199f4…04","stage":"grading"}
{"recordedAt":…,"subscriptionId":"…","runId":"0199f4…04",…,"cursor":"…","status":{"phase":"finished",…},"stage":"grading"}
{"path":"…/benchmarks/status-json/0199f4…03","sample":{…}}
```

| Line          | How to recognise it                | Meaning                                                            |
| ------------- | ---------------------------------- | ------------------------------------------------------------------ |
| Stage start   | `event` is `stage_started`         | `stage` begins: `warmup`, `measured`, `delivery` or `grading`      |
| Run submitted | `runId` without `status`           | The run has started; follow it with `zeroshot watch RUN_ID`        |
| Run status    | `runId` with `cursor` and `status` | A status event, in the format of `zeroshot run`                    |
| Result        | `path` and `sample`                | The last line, whenever a sample was stored: its folder and record |

- The lines of the measured run are exactly those of a foreground `zeroshot run`. The lines of the
  warm-up and of a review also have a `stage`, `warmup` or `grading`.
- A stage that does not take place has no line. A check command has only the start of its stage; what
  it writes goes to stderr.
- If a submission fails but the run may have started all the same, the line with only its `runId` is
  missing. stderr has the ID, and so do the status events.
- If the command can no longer follow the events of a run, it says so on stderr, waits for the end of
  the run and measures it as usual.

To get only the sample, take the last line:

```console
zeroshot bench run status-json | tail -n 1
```

A pipeline has the exit code of its last command. In Bash, set `set -o pipefail` first to see that the
benchmark failed. Then check that the line has a `sample`, because without one it is only the last event.

Ctrl-C in a terminal also ends `tail`, before the last line arrives. The sample of the stopped run is then
only in the [state folder](#read-a-sample), and the exit code of `bench run` is not 0.

A slow reader affects neither the benchmark nor its measurements nor Ctrl-C. The command ends only when its
last lines have been read or the pipe is closed.

### Try another profile or runtime

An experiment often changes only the profile, or the harness, provider, model or effort of the agents.
Name the change on the command line; the scenario file stays as it is:

```console
zeroshot bench run status-json --experiment two-reviewers --profile two-reviewers
zeroshot bench run status-json --experiment cheaper-model --uniform-runtime-config cheaper.json
zeroshot bench run status-json --experiment cheaper-writer --runtime-config cheaper-writer.json
```

The options take the same names and files as those of `zeroshot run`. `--profile` accepts only local
profiles, as `NAME` or `local:NAME`. The paths are relative to the folder in which you start the
command and may lie outside the checkout, unlike the paths in the scenario. Everything is checked
before anything starts, and a warm-up uses the same workflow as the measured run.

All three options need `--experiment NAME`. Without it, the command is refused before anything starts,
because the sample would count as normal behavior of your project in later comparisons. If the change is
your new normal workflow, change the scenario or your default profile instead.

An option wins over the field of the scenario that it replaces. The table shows each option on its own:

| Scenario fields                          | `--profile NAME`           | `--runtime-config FILE`                           | `--uniform-runtime-config FILE`                                        |
| ---------------------------------------- | -------------------------- | ------------------------------------------------- | ---------------------------------------------------------------------- |
| none                                     | `NAME` with its saved plan | The default profile with `FILE`                   | The default profile, `FILE` applied to its saved plan                  |
| `profile`                                | `NAME` with its saved plan | The scenario's profile with `FILE`                | The scenario's profile, `FILE` applied to its saved plan               |
| `runtimePlan`, with or without `profile` | Rejected as ambiguous      | The scenario's or the default profile with `FILE` | The scenario's or the default profile, `FILE` applied to `runtimePlan` |
| `graph` and `runtimePlan`                | `NAME` with its saved plan | The scenario's graph with `FILE`                  | The scenario's graph, `FILE` applied to `runtimePlan`                  |

These rules apply when you combine options:

- `--profile NAME --runtime-config FILE` runs that profile with this plan, whatever the scenario names.
- `--profile NAME --uniform-runtime-config FILE` applies the file to the plan saved with that profile. If
  the scenario has a `runtimePlan` without a `graph`, this is rejected as ambiguous, like `--profile`
  alone.
- `--runtime-config` and `--uniform-runtime-config` exclude each other.

The plan in `--runtime-config` names only the nodes of the graph as you wrote it. If that graph imports
other profiles, their nodes keep the runtime saved with them. To change those agents as well, use
`--uniform-runtime-config`.

`--profile` is ambiguous when the scenario has a `runtimePlan` without a `graph`, also when it names the
scenario's own profile: you could mean that plan or the one saved with the profile. Only
`--runtime-config` with the full plan to use resolves this. To use the saved one, store the `runtime`
that `zeroshot profile show NAME` prints in a file. `--uniform-runtime-config` does not resolve it,
because it changes only the agents of a plan and does not say which plan. Put the agent settings into a
copy of the plan that you mean, and pass that copy with `--runtime-config`.

The sample records the graph and the runtime plan that were really used in its
[starting conditions](#starting-conditions). The scenario's digest does not depend on them, so
`bench compare` can compare the sample with the baseline and lists what differs. A
[grader](#grade-the-result) keeps its own graph and runtime plan.

#### Uniform runtime configuration

`--uniform-runtime-config` changes the agents and keeps the rest of the workflow. The file has the
fields of a runtime plan and of one [`agent` binding](../reference/runtime-plan.md#agent), without
`nodes`:

```json
{
  "harness": "codex",
  "provider": "openai",
  "model": "gpt-5.6",
  "effort": "low"
}
```

- Every agent node gets this harness, provider, model and effort, and also the `harnessConfig`,
  `contextWindow`, `maxTokens` and `connections` of the file. Nothing of its earlier configuration
  remains, except for the session scope. This includes the agent nodes of imported profiles.
- `sessionScope` applies to all agent nodes if the file states it. Otherwise each node keeps the scope
  that it has in the replaced plan.
- Script, decision and request nodes keep their bindings. `zeroshot run` differs here: it builds the
  plan from the graph alone.
- The settings of the whole run come from the file: `size`, `maxConcurrency`, `workspaceCheckpoints`,
  `activeMemory` and `globalAgents`. Those that it omits get their
  [defaults](../reference/runtime-plan.md#document-fields), not the values of the replaced plan. State them when the
  model should be the only difference.

### Workflows that deliver

The workflow of a benchmark must not publish anything itself; only the
[options of the command](#push-the-result-or-open-a-pull-request) do that. A graph with a node that
delivers to a repository, comment or issue is refused before anything starts, also when it comes from
your default profile and also with `--push` or `--allow-pr`. Select a workflow without delivery: name
another `profile`, or a `graph` with its `runtimePlan`, in the scenario. For an experiment, you can also
name the profile with `--profile` and `--experiment`. Save such a profile with
[`zeroshot profile set`](../zeroshot-cli.md#zeroshot-profile-set).

A script that declares an external
[`effect`](../reference/runtime-plan.md#durable-script-effects) is refused for the same reason. A
benchmark would really perform the action, and later runs would find it in your effect journal and
skip their own. Select a `graph`, `profile` or `runtimePlan` without the effect in the scenario. For an
experiment, you can also use `--profile` or `--runtime-config`, together with `--experiment`.

### What the run sees

Each run works in a new temporary checkout outside your repository. It contains the start commit, the
history before it and the patterns of your `.git/info/exclude`. It does not contain:

- later commits, among them the reference commit, and other branches, tags or remotes
- uncommitted, untracked or ignored files, such as installed dependencies or `.env`
- the repository's local Git configuration
- the content of submodules and of Git LFS files, which stay pointer files

A normal run would find the solution in the history if it were there. The scenario's input and lessons
from earlier runs can still describe it.

[Active Memory](active-memory.md) recalls the lessons of your repository as configured in the runtime
plan. The [postmortem](active-memory.md#configuration) is always off, so repeated runs of one task
neither change your lessons nor pay for learning them. `zeroshot memory init` skips benchmark runs.

Your files, index, current branch, stash and configured remotes stay unchanged. The only additions to
your repository are the result branch and its objects.

## Push the result or open a pull request

Without these options, the command contacts no remote and reads no login for one. To look at a result
on your forge, or to share it, ask for it:

```console
zeroshot bench run status-json --push
zeroshot bench run status-json --allow-pr
```

`--push` pushes the result branch after the measured run, under the same name. `--allow-pr` also opens
a draft pull request titled `[Benchmark] SCENARIO SAMPLE-ID`. It includes the push, so you need only
one of the two. Failed runs are delivered as well, the warm-up is not.

These things leave your machine:

- the result branch `zeroshot-bench/SCENARIO/SAMPLE-ID`
- for a pull request, its base branch `zeroshot-bench/SCENARIO/base` with the start commit
- with either branch, all history of the start commit that the remote does not have yet, for example
  commits that you never pushed
- in the text of the pull request, the names of the scenario and the sample, the run ID, the start
  commit and the outcome, but not the scenario's input

Tags, other branches and submodules are not pushed. Your `pre-push` hook does not run. Pushed branches
and pull requests can trigger CI and send notifications, like any others in that repository.

### Remote and login

The command uses the remote and URL that `git push` uses for the current branch. The first of these Git
settings that exists names the remote:

1. `branch.NAME.pushRemote`
2. `remote.pushDefault`, also with a detached `HEAD`
3. `branch.NAME.remote`, the remote of the branch's upstream

If none of them does, the command uses the only remote and stops if there are several. A branch that
tracks another local branch counts as having no remote.

The remote needs exactly one push URL, as `git remote get-url --push --all NAME` shows it, and that must
be an HTTPS or SSH URL without credentials. Everything uses this URL, also reading and the pull
request. If it is unusable, for example because you blocked pushes with `no_push`, the command stops
before the run. It never uses the fetch URL or another remote instead. The scenario's `repository` is
never used, because a shared file must not decide where your code goes.

- `--push` works with every Git host and uses your normal Git login for that remote.
- `--allow-pr` also needs a [supported forge](forge-delivery.md) and your login for it. GitHub offers
  draft pull requests in private repositories only with its Team and Enterprise plans; use `--push`
  with the others.

`--allow-pr` takes the forge login from the same sources as a local run that opens a pull request. The
first one that exists is used:

1. for GitHub.com with `ZEROSHOT_GITHUB_TOKEN_FILE` set: `GH_TOKEN`, otherwise that file
2. the connection that you saved under the provider's
   [default name](forge-delivery.md#docker-and-platform), for example with
   `zeroshot connection set github --field GH_TOKEN`
3. the token variables of the forge, then your login with `gh`, `glab` or `az`

It reads the login again when the run has ended, so a token that you or a tool renewed in the meantime
is used.

Like a run, `--allow-pr` identifies GitHub.com, GitLab.com and Azure DevOps Services by the remote and
other hosts by your `gh` or `glab` login. Select any other forge yourself, and also a host that both
tools have a login for. Forgejo always needs this. Its login is the saved connection `forgejo` or, as
here, `FORGEJO_HOST` and `FORGEJO_TOKEN`:

```console
export FORGEJO_HOST=https://forge.example FORGEJO_TOKEN=...
zeroshot bench run status-json --allow-pr \
  --source-provider source.forgejo --source-base-url https://forge.example
```

The base URL includes the installation path when there is one. These options select the forge of the
remote; they do not change the remote. See [forge delivery](forge-delivery.md) for the providers and
their logins.

Before anything runs, the command checks the remote, your login, its permission to push and branches
that would be in the way, so a long run does not end at a problem that was there from the start. The
check starts a push without completing it, so it leaves nothing on the remote. Branch protection rules
and server hooks answer only to the real push and can still refuse it.

### Base branch

All pull requests of a scenario go into `zeroshot-bench/SCENARIO/base`, never into your default
branch. That branch stays at the start commit, so a pull request shows exactly what the run changed.
The first pull request creates it, and it is never moved.

If it exists at another commit, for example because you edited `startCommit`, the command stops before
the run. Rename the scenario to keep the older pull requests, or delete the remote branch if you no
longer need them.

If a run changed nothing, its branch is pushed, but there is no pull request, because forges refuse
one without commits.

### Delete remote benchmark branches

The command never deletes remote branches. Close the pull requests, then delete the branches of a
scenario. Both commands use the push URL, which is where the benchmark pushed. Replace `origin` if your
remote has another name:

```console
url="$(git remote get-url --push origin)"
git ls-remote --heads "$url" 'refs/heads/zeroshot-bench/status-json/*' | cut -f 2 | xargs git push "$url" --delete
```

## Grade the result

A run can succeed and still solve the task badly. A grader judges the quality of the resulting change.
It is either a command that passes or fails, or a review that counts findings. `bench add-scenario`
writes none; add a `grader` to the scenario file:

```json
"grader": { "kind": "check", "command": ["sh", "-c", "npm ci && npm test"] }
```

```json
"grader": {
  "kind": "review",
  "graph": "benchmarks/review.graph.json",
  "runtimePlan": "benchmarks/review.runtime.json"
}
```

Both paths follow the same rules as those of the scenario. `bench run` checks the grader before
anything starts, because a long run should not end at a grader that cannot work. For a review, that
includes the version of its harness and the connections of its runtime plan. It then grades the
result of every measured run after the delivery, also when the run failed. It does not grade a warm-up,
a run that you interrupted or a result that could not be collected.

The grader works in a new temporary checkout and never in the one that the agents used. The checkout
is made from the start commit and the stored patch, with the result as one commit on the branch
`main`. It lacks everything that [the run did not see](#what-the-run-sees) and also everything that Git
ignored in the run, such as installed dependencies and build output. It is deleted afterwards. Your
repository stays unchanged.

The time, tokens and cost of a grader are stored [with its grading](#gradings) and are never part of
the sample's own measurements.

### Check command

`command` holds the program and its arguments, up to 128 entries. No shell is involved, so use
`["sh", "-c", "..."]` for shell syntax. The check passes when the command ends with exit code 0. Every
other exit code is a failed check.

- **It must install what it needs**, for example with `npm ci`, because the checkout has no
  dependencies.
- **It has no time limit.** Press Ctrl-C to stop it, or use a program such as `timeout`.
- It gets the environment of a [script node](../reference/runtime-plan.md) without connections: basic
  variables such as `PATH` and `HOME`, but no other variables of your shell.
- Its input is empty, and it cannot ask anything on the terminal: a prompt, for example for a password
  or an SSH host key, fails. Everything it writes goes to stderr of `zeroshot`; nothing of it is stored.
- A program with a relative path such as `./check.sh` is the one in the checkout of the result.

!!! warning "A check runs code that agents wrote"

    Tests, build scripts and installers of the result run on this machine with your user's rights and
    network access. Use a container or a separate machine if you do not trust the result.

### Review

A review is a local run of its own with your connections and at your cost. Its graph must not deliver
anything, like [that of the benchmark](#workflows-that-deliver). The postmortem is off, and Active
Memory recalls lessons as the grader's runtime plan says.

The graph gets exactly this input, so its `initialInput` is a record with these three required fields:

| Field          | Type                   | Content                                                   |
| -------------- | ---------------------- | --------------------------------------------------------- |
| `input`        | the scenario's `input` | Run input of the benchmark, usually `{"task": "MESSAGE"}` |
| `startCommit`  | string                 | Commit that the run started from                          |
| `resultCommit` | string                 | Commit with the result, which is checked out              |

`git diff startCommit resultCommit` shows the change. Both commits are the same when the run changed
nothing. The grader does not learn the reference commit, so that it judges the result and not its
likeness to one solution.

Every `succeed` node must output a record with a required array `findings`. Its items are records with
a required enum `severity` that has no other labels than `high`, `medium` and `low`. More fields are
allowed. Zeroshot stores only the number of findings per severity; read their text with
`zeroshot status RUN_ID`.

This example is complete and fits scenarios whose input is `{"task": "MESSAGE"}`:

| File                                                                    | Purpose                                                      |
| ----------------------------------------------------------------------- | ------------------------------------------------------------ |
| [`review.graph.json`](../assets/benchmark-review/review.graph.json)     | One reviewer that reports findings                           |
| [`review.runtime.json`](../assets/benchmark-review/review.runtime.json) | Its harness, provider and model; change them to what you use |

Use the same grader for all samples that you want to compare. Agents also review differently every
time, so grade a sample more than once if a small difference matters. A
[comparison](#compared-gradings) still counts that sample once.

### Grade a stored sample

`zeroshot bench grade` adds a grading to a sample that already exists, for example with a better
grader or after an interruption:

```console
zeroshot bench grade SAMPLE-ID
zeroshot bench grade SAMPLE-ID --grader benchmarks/check.json
zeroshot bench grade SAMPLE-ID --like OTHER-SAMPLE-ID
```

- Without options it uses the `grader` that the scenario file has now.
- `--grader FILE` uses the grader in a JSON file, the same object as `grader` in a scenario. Its paths
  are relative to the checkout root.
- `--like OTHER-SAMPLE-ID` repeats the configuration recorded with the newest grading of another
  sample: its command, or its graph and runtime plan.

Run the command in a checkout of the measured repository that has the sample's start commit. It
contacts no remote itself. While the repository still has the sample's `headCommit`, the command
refuses a `result.patch` that does not give the files of that commit.

A sample does not store the input of its run. A review therefore needs the scenario file with an
unchanged task, that is, with the same [`digest`](#read-a-sample). A check with `--grader` or `--like`
works without the file.

The command prints one JSON document with the `path` and ID of the `sample` and the new `grading`. With
`--like` it also has `differences`, because not everything can be repeated exactly. Each entry names a
`part` with its `recorded` value and the one `used` now:

```json
{
  "part": "nodes.reviewer.harnessVersion",
  "recorded": "0.155.0",
  "used": "0.156.0"
}
```

The version of Zeroshot or of a harness, the lessons of Active Memory and the
[resolved models](#resolved-models) can differ. A harness version, `lessonsDigest` or `resolvedModels`
that is unknown on either side is listed as well, because nobody can tell whether it is the same. Its
value is `null` then.

An `effort` that the grader's runtime plan does not set is not `null` there but
`{"state": "harness_default"}` or `{"state": "reasoning_not_enabled"}`. A harness default on both sides
is listed unless the [rest of the node confirms it](#effort-that-is-not-set). If you want gradings to be
confirmed as equal, choose a harness that [reports its model](#what-each-harness-reports) and set
`effort` in the grader's runtime plan. Differences do not fail the command.

Zeroshot does not know the versions of the programs that a check command uses, such as `npm` or
`cargo`, so it neither records nor compares them. An empty `differences` says nothing about them. Pin
the versions in the command or in the project if results must be comparable.

## Read a sample

Samples are private files in the [Zeroshot state folder](active-memory.md#persistence-and-run-completion),
by default `~/.local/state/zeroshot` on Linux and macOS:

```text
benchmarks/SCENARIO/SAMPLE-ID/sample.json
benchmarks/SCENARIO/SAMPLE-ID/result.patch
```

A folder without `sample.json` is not a sample. It is left over from an interrupted command. The file
`sample.lock` beside it only keeps two commands from changing a sample at the same time.

| Field            | Content                                                                                  |
| ---------------- | ---------------------------------------------------------------------------------------- |
| `schema`         | Format version, `zeroshot.benchmark-sample/v1`                                           |
| `id`             | Sample ID. IDs sort by creation time                                                     |
| `scenario`       | The scenario's `name`, `startCommit` and `digest`                                        |
| `startedAt`      | Start of the measured run in milliseconds since 1970                                     |
| `role`           | `baseline` or `experiment`                                                               |
| `experiment`     | Name of the experiment, only for that role                                               |
| `tags`           | Labels given with `--tag`                                                                |
| `conditions`     | [Starting conditions](#starting-conditions) of the run and its agent nodes               |
| `fingerprint`    | Digest of `conditions`, which includes the [models that answered](#equal-conditions)     |
| `host`           | The [machine](#host) that the command ran on                                             |
| `outcome`        | `status` is `succeeded` or `failed`. A failure has a `reason`                            |
| `wallTimeMs`     | Time from submitting the run until its end was observed, plus `delivery.timeMs`          |
| `tokenUsage`     | Tokens as [reported by the run](observe-and-control.md), or `null` when it reported none |
| `retries`        | Loop rounds after the first                                                              |
| `loopIterations` | All loop rounds                                                                          |
| `executions`     | Started node executions                                                                  |
| `attemptRetries` | Executions that repeat a failed attempt of a node                                        |
| `time`           | [How the time of the run was spent](#time), in milliseconds                              |
| `cost`           | [What the harnesses say the run cost](#cost), left out when none of them says            |
| `nodes`          | [The same values for each node](#nodes) and loop of the graph                            |
| `runId`          | The run, for `zeroshot status`, `zeroshot logs` and `zeroshot watch`                     |
| `branch`         | Local branch with the result, or `null` when it could not be collected                   |
| `headCommit`     | Commit of that branch, or `null`                                                         |
| `delivery`       | What reached the remote: `remoteBranch`, `pullRequest` and `timeMs`                      |
| `gradings`       | All [gradings](#gradings) of the result, left out when there are none                    |

Samples from earlier versions of Zeroshot lack fields that were added later, such as `host`. For such a
sample, a missing field means unknown; without `delivery`, nothing was delivered. If `conditions` holds
only `delivery`, the other conditions are unknown and `fingerprint` does not cover them. Do not compare
the fingerprints of such samples. The commands that [compare samples](#compare-samples) show their
conditions as unknown.

If only `resolvedModels` is missing from the nodes in `conditions`, the
[resolved models](#resolved-models) are unknown and everything else is known. The stored `fingerprint`
stays as it is, so it differs from that of a new sample under the same conditions. At the first new
sample, `bench history` then lists the resolved models as a possible change, unless they are unknown
there too. An update from one release to another is a certain change of `zeroshotVersion` as well. Review
gradings from before and after the update also have
different fingerprints and are [not compared with each other](#compared-gradings); grade the earlier
samples again to compare them.

`retries` counts every round of a loop after its first, over all loops of the graph and each time a
loop is entered. A review loop that passes in its third round has 3 `loopIterations` and 2 `retries`.
When a verifier crashes and its `attempts` allow another try, that try counts in `attemptRetries` and
not in `retries`.

In these measurements `null` means unknown, not zero. Only `tokenUsage` is different: it is `null` when
no usage was recorded, for a node that was never reached or for the whole sample. Scripts report zero
tokens. When the usage of an execution was lost, for example because the run's controller died, or when
a harness [does not report a part of its model work](#what-each-harness-reports), `complete` is `false`
and the counts are only the known part.

`digest` identifies the task. It is the SHA-256 of the scenario's `schema`, `repository`,
`startCommit`, `referenceCommit` and `input`, written as compact JSON with sorted keys and `null` for
missing fields. `graph`, `profile` and `runtimePlan` are left out because they select how the task is
solved: samples with the same digest solved the same task, even with different workflows. `grader` is
left out because it judges the result and is not part of the task.

`delivery` holds only what the remote confirmed. `remoteBranch` is the name of the pushed branch and
`pullRequest` the link of the pull request, or `null`. `timeMs` is the time for both, 0 without
delivery. It is part of `wallTimeMs`, but collecting the result between the run and the delivery is
not. Subtract `timeMs` to get the time of the run alone.

The reason of a failed outcome is the one that the run reports, with three additions:

- `suspended`: the run stopped to wait, for example for an answer. Nobody answers a benchmark, so it
  is force-stopped.
- `controller_lost`: the run's controller process died, or it gave no answer for two minutes. The
  command then force-stops the run.
- `stop_unconfirmed`: the command had to stop the run but could not confirm that it ended.

### Starting conditions

A difference between two samples only means something when you know what else differed. `conditions`
records what the measured run started with, and which models then answered its agents:

| Field             | Content                                                                                     |
| ----------------- | ------------------------------------------------------------------------------------------- |
| `zeroshotVersion` | Version of Zeroshot                                                                         |
| `target`          | Always `local`, the only place where benchmarks run                                         |
| `delivery`        | Requested level of delivery: `local`, `pushed` or `pull_request`                            |
| `size`            | Run size, `host` for a local run                                                            |
| `graph`           | The complete graph with saved profiles expanded as `spec`, and its `digest`                 |
| `runtimePlan`     | The runtime plan as `plan` in a [common form](#equal-conditions), and its `digest`          |
| `activeMemory`    | Whether `repository` and `graph` lessons are enabled, and the `lessonsDigest` of those read |
| `nodes`           | `harness`, `harnessVersion`, `provider`, `model`, `resolvedModels`, `effort` per agent node |

`null` means unknown, except for `effort`. An unknown condition never fails the run:

- `harnessVersion` is the version that the run's own check of the harness found. It is `null` when
  Zeroshot has no version check for that harness, or when the run left no record of it.
- `resolvedModels` is `null` when it is [not known for certain](#resolved-models) which models answered.
- `effort` is `null` when the runtime plan sets none. That is known, so the commands that compare
  samples do not call it unknown. See [Effort that is not set](#effort-that-is-not-set).
- `lessonsDigest` is `null` when Active Memory was unavailable or the run left no record. A run that
  reads no lessons has the digest of an empty list instead.

Script, decision and request nodes have no entry in `conditions.nodes`; the runtime plan describes them.

#### Resolved models

`model` is the name that the runtime plan requests. It can be an alias such as `opus`, which means
another model after the provider's next release. `resolvedModels` lists the models that really answered,
as the harness reported them:

```json
{
  "harness": "claude",
  "harnessVersion": "2.1.318",
  "provider": "anthropic",
  "model": "opus",
  "resolvedModels": ["claude-opus-5-6"],
  "effort": "high"
}
```

The list covers all executions of the node. It has several entries when more than one model answered,
for example because the harness switched to a fallback. It leaves out the models of subagents and of
helper calls, such as those for a title or a summary.

`resolvedModels` is `null` when it is not certain that the list would be complete:

- The harness [does not report its model](#what-each-harness-reports), or one response came without one.
- A part of the harness's output that can have named a model was lost, malformed or unfinished, for
  example because the agent was stopped during a response.
- The measurement was lost, for example because the run's controller died.
- The node was never reached or got no response.

The requested model never takes its place. When a harness cannot tell whether the provider confirmed the
requested name or named no model, the resolved model is unknown.

With a harness that does not report its model, another model behind an alias stays unnoticed. Request
an exact model instead of an alias there, or record what you know with `--tag`.

#### Effort that is not set

When the runtime plan sets no `effort` for an agent node, the sample stores `null`. What the agent does
then depends on its harness and provider. [`bench history` and `bench compare`](#compare-samples) and the
comparison of [gradings](#compared-gradings) work it out when they read the sample, also for samples from
before they could tell:

| Shown as                | Meaning                                                                                                                         |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `harness default`       | Zeroshot passes no effort, so the harness uses its own default. Zeroshot does not know its value                                |
| `reasoning not enabled` | Zeroshot itself turns reasoning off because no effort is set. At present this happens only with `pi` and its provider `gateway` |

In JSON output the `state` is `harness_default` or `reasoning_not_enabled`.

Efforts are compared for each agent node:

| One side              | Other side                         | Result                                                                                                                   |
| --------------------- | ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `high`                | `low`                              | Different                                                                                                                |
| harness default       | `high`                             | Different                                                                                                                |
| harness default       | harness default                    | Equal if `harness`, `harnessVersion` and `resolvedModels` are known and equal. Otherwise it cannot be confirmed as equal |
| reasoning not enabled | reasoning not enabled              | Equal, whatever the harness version and the model are                                                                    |
| reasoning not enabled | any set effort, or harness default | Different                                                                                                                |

The default can change with the harness, its version or the model, which is why these must be the same.
For a node that the run did not reach the models are not known, so its harness default cannot be
confirmed either. With a harness that [does not report its model](#what-each-harness-reports), a harness
default is never confirmed as equal.

!!! warning "Personal settings can change the harness default"

    Your own settings of a harness can hold a default effort. Zeroshot does not read them, so a change
    there stays unnoticed, also where a comparison shows the harness default as equal. Set `effort` in the
    runtime plan, or record the setting with `--tag`, for example `--tag harness-effort=high`.

A uniform runtime configuration (`--uniform-runtime-config`) has one `effort` for all agent nodes. For
another effort in each node, write an exact runtime plan with an `effort` in each
[`agent` binding](../reference/runtime-plan.md#agent). Name it as `runtimePlan` in the
[scenario](#choose-a-graph-profile-or-runtime-plan), or pass it with
[`--runtime-config`](#try-another-profile-or-runtime).

#### Equal conditions

`fingerprint` is the SHA-256 of `conditions`, written as compact JSON with sorted keys. The digests of
the graph and the runtime plan are computed the same way from the stored `spec` and `plan`. The
fingerprint leaves out everything else: the scenario, which has its own digest, the host, role,
experiment, tags, times, outcome, what really reached the remote and other measurements. An unknown
value and an [effort that is not set](#effort-that-is-not-set) take part as `null`.

The [resolved models](#resolved-models) are the only part that depends on how the run went. Two runs that
started alike therefore have different fingerprints when other models answered, when a node's models are
known in only one of them, or when only one of them reached an agent node, such as a repair step.
[`bench history` and `bench compare`](#compare-samples) do not count a node that was not reached as a
difference.

Some differences between runtime plans have no effect on the run. In these cases the plans have the
same digest, because Zeroshot changes the recorded `plan`, not the one that runs:

- The run size and `maxConcurrency` are always filled in.
- The `harness` and `provider` of the run are chosen from the lanes that the agent nodes use, so they
  can differ from the ones in your plan file. A node's `lane` is left out when it equals them, and
  stated otherwise. The effective harness and provider of each node are in `conditions.nodes`.
- The token limit of each Active Memory scope that is off is set to its default: `hookInjectionTokens`
  belongs to `repository`, `nodeInjectionTokens` to `graph`.
- The other settings of the postmortem are set to their defaults when it is disabled.

Other settings can be missing from `plan` when they have their default value. The lists in the graph
keep the order in which you wrote them, so reordering one can change the digest and the fingerprint
even when the run stays the same.

Zeroshot cannot detect every condition. Record these with `--tag`, for example
`--tag build=3f9c2ab`:

- Development builds of Zeroshot all report the same placeholder version.
- Personal settings of a harness, such as its global configuration, [default
  effort](#effort-that-is-not-set) or instruction files, are not part of the runtime plan and are not
  detected.

!!! warning "Check a sample before you share it"

    A sample holds the full graph and runtime plan, including the instructions of every node.

### Host

`host` describes the machine: `operatingSystem` with `name` and `version`, `cpuModel`, `cores` and
`memoryBytes`. `cores` counts those available to Zeroshot, which can be fewer than the machine has. A
value that the system does not tell is `null`; many ARM machines running Linux do not name their CPU
model.

`id` tells samples of different machines apart without naming them. It is a random UUID, created with
the first sample and kept in `benchmarks/host.id` of the state folder. It is not derived from the
machine, and the host name is not recorded. Machines that share a state folder, or have a copy of the
same one, share the ID; delete the file in a copy to get a new ID. `id` is `null` when the file cannot
be read or written.

### Nodes

`nodes` lists every step, verifier and loop in graph order, also those that the run never reached.
This excerpt is from a run whose review passed in the second round:

```json
{
  "wallTimeMs": 905000,
  "tokenUsage": { "inputTokens": 330000, "outputTokens": 24000, "complete": true },
  "retries": 1,
  "loopIterations": 2,
  "executions": 4,
  "attemptRetries": 0,
  "time": {
    "totalMs": 890000,
    "agentMs": 657000,
    "toolMs": 224000,
    "waitingMs": 9000,
    "outsideNodesMs": 15000
  },
  "cost": { "usd": 2.46, "complete": true },
  "nodes": [
    { "kind": "loop", "node": "review", "loopIterations": 2, "retries": 1 },
    {
      "kind": "step",
      "node": "implement",
      "executions": 2,
      "attemptRetries": 0,
      "time": { "totalMs": 600000, "agentMs": 410000, "toolMs": 184000, "waitingMs": 6000 },
      "tokenUsage": { "inputTokens": 240000, "outputTokens": 18000, "complete": true },
      "cost": { "usd": 1.84, "complete": true }
    },
    {
      "kind": "verifier",
      "node": "check",
      "executions": 2,
      "attemptRetries": 0,
      "time": { "totalMs": 290000, "agentMs": 247000, "toolMs": 40000, "waitingMs": 3000 },
      "tokenUsage": { "inputTokens": 90000, "outputTokens": 6000, "complete": true },
      "cost": { "usd": 0.62, "complete": true }
    }
  ]
}
```

The values of the nodes add up to those of the sample. Only `outsideNodesMs` belongs to the run alone.
A node holds the sum of all its executions, over loop rounds, repeated attempts and the items of a
map. A failed or interrupted run has a breakdown of the work it did.

### Time

`totalMs` is the time in which a node was executing. It has three parts:

- `toolMs`: at least one tool call was running. Tool calls that overlap count once.
- `agentMs`: the harness was running without a tool call. This includes waiting for the model and the
  provider's retries.
- `waitingMs`: the node was executing without a harness, for example while Zeroshot prepared it, when
  the harness could not be started or when the agent ended before that, as with refused credentials.

The time of a script is tool time, that of a decision is agent time, and that of a node which waits
for an answer is waiting time.

`outsideNodesMs` is the part of the run in which no node was executing, such as its start and end. It
does not include the delivery. Without parallel nodes, `totalMs`, `outsideNodesMs` and
`delivery.timeMs` add up to `wallTimeMs`. Nodes that run in parallel each count their own time, so
their sum can exceed the wall time.

One unknown part makes the sum unknown. `agentMs` and `toolMs` are `null` when a
[harness does not report](#what-each-harness-reports) when its tool calls start and end. `waitingMs` is
`null` as well when the measurement of an agent was lost, for example because the run's controller died;
then only `totalMs` is known. All times of a node are `null` when the end of one of its executions was
not recorded.

### Cost

`cost.usd` is the amount in US dollars that the harness itself states. Zeroshot never estimates one
from tokens. The amount can be the list price even if you pay by subscription, so it may differ from
your bill.

`cost` is left out when no harness stated an amount. When only a part of the model work has one, `usd`
is the sum of that part and `complete` is `false`. A stated zero for used tokens counts as no amount,
because harnesses write it for models whose price they do not know. An agent whose harness could not be
started, or that ended before its harness was launched, for example because its credentials were
refused, did no model work and leaves `complete` as it is.

### What each harness reports

| Harness     | Agent and tool time | Cost | Resolved model |
| ----------- | ------------------- | ---- | -------------- |
| Antigravity | yes                 | no   | no             |
| Claude Code | yes                 | yes  | yes            |
| Codex       | yes                 | no   | no             |
| Copilot     | yes                 | no   | partly         |
| Hermes      | yes                 | yes  | partly         |
| OpenCode    | no                  | yes  | no             |
| Pi          | yes                 | yes  | partly         |

The total and waiting time do not depend on the harness. A value can still be missing, for example the
cost of an agent that was stopped before it stated one. Hermes states a cost for each model call. When
one of them has none, for example because it failed or its model has no known price, the cost of that
agent is unknown instead of too low. An OpenCode agent that used a subagent has an unknown cost and
incomplete token usage, because OpenCode reports neither the tokens nor the cost of the subagent. A Pi
compaction without stated usage has the same effect.

A harness that only repeats the requested name reports no [resolved model](#resolved-models). Three
harnesses therefore report it only in some cases, and a request for an exact model can stay unknown:

- **Copilot**: with GitHub's models, it is known when Copilot passes on the model that the provider
  returned, or chose another model than the requested one, as it does for `auto`. With your own provider
  and key, it is known only when Copilot passes on the model that the provider returned.
- **Hermes**: it is known with the Chat Completions and the Anthropic Messages API, and unknown with
  others, such as OpenAI Responses. It is also unknown when a response was cut off at the output limit or
  refused, or when Hermes reached its iteration limit and asked for a summary.
- **Pi**: it is known only when the provider names another model than the one that Pi asked for. An exact
  name that the provider confirms is unknown, because Pi does not tell it apart from a provider that named
  no model.

### Gradings

Each entry of `gradings` is one grading, in the order in which they were stored. A new one never
replaces an earlier one.

| Field         | Content                                                                                                                         |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `id`          | ID of the grading                                                                                                               |
| `startedAt`   | Start of the grader in milliseconds since 1970                                                                                  |
| `kind`        | `check` or `review`                                                                                                             |
| `conditions`  | For a review, the [starting conditions](#starting-conditions) of its run; for a check `zeroshotVersion`, `target` and `command` |
| `fingerprint` | Digest of `conditions`, computed like that of a sample                                                                          |
| `host`        | The [machine](#host) that graded                                                                                                |
| `wallTimeMs`  | Time of the command, or of the grader's run                                                                                     |
| `tokenUsage`  | Tokens of the grader. A check has zero                                                                                          |
| `cost`        | [Stated cost](#cost) of the grader, left out when there is none                                                                 |
| `runId`       | The grader's run, only for a review                                                                                             |
| `result`      | What the grader found                                                                                                           |

`result` has one of these forms:

| `status`     | Other fields            | Meaning                                                             |
| ------------ | ----------------------- | ------------------------------------------------------------------- |
| `passed`     | `exitCode`              | The check command ended with exit code 0                            |
| `failed`     | `exitCode`              | It ended with this exit code, or with `null` when a signal ended it |
| `reviewed`   | `high`, `medium`, `low` | Number of findings per severity                                     |
| `not_graded` | `reason`                | The grader started but gave no result, for example after Ctrl-C     |

`not_graded` says nothing about the quality of the result. Its time and tokens are recorded all the same.

### Inspect the result

All final files that Git does not ignore become one commit on the start commit, also when the agent
made commits itself or left a merge unfinished. If the agent created repositories or worktrees inside
the checkout, their files are recorded as ordinary files, without their Git history. A submodule that
the run moves without changing its content stays a submodule at its new path. Changes in submodules
and in Git LFS files cannot be recorded; see
[When the result cannot be collected](#when-the-result-cannot-be-collected). Compare the result with
the change your project made:

```console
git diff START_COMMIT zeroshot-bench/status-json/SAMPLE-ID
git diff REFERENCE_COMMIT zeroshot-bench/status-json/SAMPLE-ID
```

`result.patch` holds the same change for `git apply`. If the run changed nothing, the patch is empty
and the branch points to the start commit.

Local result branches are never removed for you, also not after a push. Delete those of a scenario
when you no longer need them; the samples and patches stay:

```console
git for-each-ref --format='%(refname:short)' refs/heads/zeroshot-bench/status-json/ | xargs git branch -D
```

A branch named `zeroshot-bench` or `zeroshot-bench/SCENARIO` would be in the way of the result
branches. The command asks you to rename it before it starts anything.

## Compare samples

Two commands read the stored samples. They start nothing, change nothing and contact no remote:

```console
zeroshot bench history status-json
zeroshot bench history status-json --tag build=3f9c2ab
zeroshot bench compare status-json --experiment "terse prompt"
```

By default, both print one JSON document with exact values. With `--as-text`, they print a human-readable
form with rounded values.

| Command         | Shows                                                                         |
| --------------- | ----------------------------------------------------------------------------- |
| `bench history` | The samples of a scenario over time, and where conditions or the task changed |
| `bench compare` | An experiment, or the newest baseline sample, beside the recent baseline      |

| Option              | Command         | Effect                                                             |
| ------------------- | --------------- | ------------------------------------------------------------------ |
| `--experiment NAME` | `bench compare` | Compares the samples of this experiment. Without it, shows drift   |
| `--window DAYS`     | `bench compare` | How many days back the baseline reaches, 7 by default              |
| `--experiment NAME` | `bench history` | Lists only the samples of this experiment                          |
| `--tag KEY=VALUE`   | `bench history` | Lists only the samples that carry this tag. Takes one tag          |
| `--as-text`         | Both            | Prints the human-readable form with rounded values instead of JSON |

### History

Without a filter, `bench history` lists every sample, baseline and experiment, oldest first. It shows
the start time in UTC, the ID, role, experiment, tags, outcome, measurements and gradings. With
`--as-text`, it prints them for reading:

```console
zeroshot bench history status-json --as-text
```

Two kinds of change are marked at the first sample that has them. In text output, the mark is a line with
`~` above the sample. In JSON output, it is the `conditionsChange` or the `taskChange` of the sample:

- **The starting conditions changed.** At least one part of the [starting conditions](#starting-conditions)
  differs from its last known value, or may differ. The parts that differ are listed with both values. A
  part whose value is unknown on one side is listed apart, because it may in fact be equal, and so is a
  [harness default](#effort-that-is-not-set) that may have become another one. If there are
  only such parts, the conditions _may have_ changed. The fingerprint alone does not decide: it is
  the same for a node that was not reached and for one whose models are unknown.
- **The task changed.** The scenario's `digest` differs from that of the sample before, so the two
  solved different tasks. Do not compare their measurements.

Each part is compared with its last known value, also when it was unknown in between. If that value comes
from an older sample than the one that the mark names, the part also has the ID of that sample: as `since`
in JSON output, and in text output as in `claude-opus-5 -> claude-opus-5-6 (since SAMPLE-ID)`. A value
that stays unknown is listed only once, and the [resolved models](#resolved-models) of a node that the
run did not reach are left out.

An effort that stays a [harness default](#effort-that-is-not-set) is listed only at a sample where the
`harness`, `harnessVersion` or `resolvedModels` of the same node is listed too. A changed `model` or
`provider` lists it as well while the resolved models of the node are not known in both this sample and
the earlier one that the mark names, even if a still older sample knew them, because the default can
depend on the model. A change between a set effort, `harness default` and `reasoning not enabled` is
certain.

A sample whose conditions are unknown is marked `conditions unknown` in text output; in JSON output, its
`fingerprint` is `null`. It is no change, and later samples are not measured against it. Once there are
samples, the scenario file is no longer needed.

Two filters shorten the list. They only select stored samples and change none of them:

- `--experiment NAME` lists the samples of the experiment with exactly this name. Baseline samples are
  never among them.
- `--tag KEY=VALUE` lists the samples, baseline and experiment, that carry the tag with exactly this
  value. `KEY=` finds only an empty value, not every sample with the key.

With both options, a sample must match both. Any filter also limits the marks to the listed samples: each
mark names a listed sample, and a change that came and went between two of them is not shown.

When no sample matches, the list is empty, the exit code is 0 and a hint names the command that lists all
samples. In the JSON document it is in `hint`.

### Baseline and experiments

The baseline is what your main workflow did recently: all baseline samples of the last 7 days that
solved the task which the scenario file has now. Samples of a changed scenario have another `digest` and
are left out. Experiments never become part of the baseline, whatever their result.

With `--experiment NAME`, all samples of that experiment with the same task are compared, however old
they are. Without it, the newest baseline sample is compared with the baseline samples before it. This
shows drift: whether something changed that you did not mean to change. That side always has one sample,
so the [warning about few samples](#read-the-comparison) always appears.

When the window holds no baseline sample, the baseline is stale. Comparing with it would mix the effect
of the experiment with everything else that changed since then, so the command stops and names two ways
out:

- `zeroshot bench run SCENARIO` measures a new baseline sample.
- `--window DAYS` includes older samples. It is named only when a longer window would hold enough of
  them: one for an experiment, two for drift.

Drift needs two baseline samples in the window. With only one, the command stops in the same way.

### Read the comparison

With `--as-text`, `bench compare` prints the comparison as a card for reading:

```console
zeroshot bench compare status-json --experiment "terse prompt" --as-text
```

This is the output for four baseline samples and three of an experiment:

```{ .text .docs-wide }
── status-json ─────────────────────────────────────────────────────────────────────────────────────────────────────────────
○ BASELINE  latest baseline, last 7 days · 4 samples, 4 succeeded
  2026-12-26 01:53 UTC  01a2b16c-1dae-7c02-8e10-d83cbcd72eb1  succeeded
  2026-12-27 01:53 UTC  01a2b26c-1dae-7c02-8e10-d83cbcd72eb2  succeeded
  2026-12-28 01:53 UTC  01a2b36c-1dae-7c02-8e10-d83cbcd72eb3  succeeded
  2026-12-29 01:53 UTC  01a2b46c-1dae-7c02-8e10-d83cbcd72eb4  succeeded

● COMPARED  experiment "terse prompt" · 3 samples, 3 succeeded
  2026-12-29 21:05 UTC  01a2b56c-1dae-7c02-8e10-d83cbcd72eb5  succeeded
  2026-12-29 21:40 UTC  01a2b66c-1dae-7c02-8e10-d83cbcd72eb6  succeeded
  2026-12-29 22:15 UTC  01a2b76c-1dae-7c02-8e10-d83cbcd72eb7  succeeded
── Time ────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
                         -4h   -30m   -5m  -1m    0    +1m  +5m  +30m    +4h   Majority range (full range)
wallTimeMs
  baseline       15m 18s                    ──────○───             ◦         14m 30s - 15m 30s (14m 30s - 48m 00s)
  compared       10m 40s               ●          │                          10m 12s - 11m 20s
  delta          -4m 38s               ███████████│                          -30.2%
┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
delivery.timeMs
  baseline           0ms                          ○                          0ms - 0ms
  compared           0ms                          ●                          0ms - 0ms
  delta              0ms                          │                          n/a
── Tokens and cost ─────────────────────────────────────────────────────────────────────────────────────────────────────────
                         ÷10          ÷3  ÷2    same    ×2  ×3           ×10   Majority range (full range)
tokenUsage.inputTokens
  baseline       332,000*                         ○ ◦                        318,000 - 334,000* (318,000 - 402,000*)
  compared       251,000                       ●━ │                          238,000 - 262,000
  delta          -81,000*                      ███│                          -24.4%
┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
tokenUsage.outputTokens
  baseline        13,725*                        ─○ ◦                        12,900 - 13,800* (12,900 - 17,400*)
  compared        52,000                          │            ━●            47,500 - 55,100
  delta          +38,275*                         │██████████████            +278.9%
── Counts ──────────────────────────────────────────────────────────────────────────────────────────────────────────────────
                                                                             Majority range (full range)
loopIterations
  baseline             1                                                     1 - 1 (1 - 3)
  compared             1                                                     1 - 1
  delta                0                                                     0.0%
── Starting conditions ─────────────────────────────────────────────────────────────────────────────────────────────────────
                                      baseline                        compared
graph                                 3b9d3b9d3b9d                    77e077e077e0
nodes.implement.harnessVersion        2.0.1 (1 of 4), 2.0.2 (3 of 4)  2.0.2
tags.build                            not present                     3f9c2ab
── Notes ───────────────────────────────────────────────────────────────────────────────────────────────────────────────────
Differences are the median of the compared side minus the median of the baseline.
Unknown on both sides: time.totalMs, time.agentMs, time.toolMs, time.waitingMs, time.outsideNodesMs, tokenUsage.cacheReadInputTokens, tokenUsage.cacheCreationInputTokens, cost.usd, retries, executions, attemptRetries
* incomplete: a part of the work reported no value, so this is only the known part
Cannot be confirmed as equal, because a value is unknown: nodes.implement.resolvedModels
```

The experiment was faster and read fewer input tokens, but it wrote far more output tokens. The harness
was updated during the baseline, so a part of the difference may come from that and not from the experiment.

The card lists the samples of both sides, then the measurements, the
[starting conditions](#differing-conditions) that differ, any [gradings](#compared-gradings) and the notes.
Each measurement has the median of both sides on the left, a graph in the middle and the ranges on the right:

- **Medians are compared.** `delta` is the median of the compared side minus the median of the
  baseline, absolute and in percent of the baseline. It is `n/a` in percent when the baseline is 0. A
  median is not distorted by one unusual run.
- **The ranges show how firm that is.** If the values of both sides overlap, the difference can be
  chance. Fewer than three samples on a side give a warning, but the comparison is complete.
- **`unknown` is not zero.** Unknown values are left out of ranges, median and difference. When a side
  does not know all its values, it states how many it knows, for example `2 of 3 known`. Measurements
  that are unknown on both sides are only named in the notes.
- **`*` marks incomplete values.** Token usage or cost with `complete: false` is only the known part. The
  mark is also on every range, median and difference that uses such a value.
- **Failed runs count.** They are results and stay in all measurements. Their time and tokens cover only
  the work done until the failure, so a side with failed runs can look cheaper than it is.

Measurements have the names of their [fields in the sample](#read-a-sample). The time, tokens and cost
of graders are not part of them. Values of single nodes are not compared; read
[`nodes`](#nodes) in `sample.json` for them.

#### Majority range and full range

The majority range is the shortest range between two known values that holds at least 75% of the known
values, rounded up: 3 of 4, 4 of 5 or 6 of 8. If several ranges are equally short, the one whose centre is
closest to the median counts, and then the lower one. With up to three values it is the full range.

The full range goes from the smallest to the largest known value. It follows in parentheses when it
differs. No value is removed as an outlier: the median, the full range and the JSON document use all known
values.

One median can hide that a side has two kinds of runs. A note such as
`wallTimeMs: baseline has two groups, 2 samples near 3m 56s and 2 near 13m 42s` names such a side. It
appears when the largest gap between neighbouring values is more than half of the full range and at least two
values are on each side of the gap.

#### Graph

The centre line is the median of the baseline, and every other value is drawn by its distance to it:

| Symbol      | Meaning                                                             |
| ----------- | ------------------------------------------------------------------- |
| `─` and `━` | Majority range of the baseline and of the compared side             |
| `○` and `●` | Median of the baseline and of the compared side                     |
| `◦` and `•` | Smallest or largest value, when it is outside the majority range    |
| `│`         | Centre line, where nothing else is drawn                            |
| `█`         | Delta, a bar from the median of the baseline to the compared median |
| `◀` and `▶` | At least one value is beyond this end of the scale                  |

When several symbols fall into one place, only the most important one is visible: an arrow, then the median,
then a smallest or largest value, then the line. Without a bar, both medians are in the same place.

Both scales are fixed, so you can compare the graphs of different comparisons. They are logarithmic: a small
change near the centre is visible, and a large one still fits.

- **Time** shows the absolute difference to the baseline median, up to 4 hours in both directions. A bar of
  the same length therefore means the same number of minutes for a short and for a long measurement.
- **Tokens and cost** show the ratio to the baseline median, from a tenth (`÷10`) to ten times (`×10`).
  `same` is the centre.

Some measurements have numbers only: counts and review findings, a measurement that one side does not know,
and tokens or cost when the baseline median is 0.

#### Colour and width

In a terminal, the two sides also have a colour each. It never rates a change as good or bad, and the symbols
tell the sides apart without it. Set [`NO_COLOR`](https://no-color.org) to any value to turn colour off.
Output to a file or a pipe has no colour and always the full width.

In a narrow terminal the graph keeps its size, and the ranges move instead: first the full range gets a line
of its own, then, for example at 80 columns, all ranges and percentages go below their row.

### Differing conditions

The comparison lists every starting condition that is known to differ between samples, also when the
baseline itself is mixed. A value that not all samples of a side have is followed by their number, such as
`(1 of 4)`. `not present` means that the part does not exist there, for example a node that only the other
graph has.

In text output, several [resolved models](#resolved-models) of one node are joined with `+`, as in
`claude-opus-5 + claude-opus-5-6`. They are one value; other values are separated by commas.

Tags and the [host](#host) are listed too, although they are not part of the fingerprint. Tags stand for
conditions that Zeroshot cannot detect, and another machine explains other times.

`not reached` stands for the resolved models of an agent node that the run did not reach. No model
answered there, so this alone is no difference and is shown only beside models that do differ.

Parts without a known difference whose value is unknown for some samples are not in the list, because nobody
can tell whether they are equal. The same holds for efforts that are left to the harness on both sides,
unless the rest of the node [confirms them](#effort-that-is-not-set). One note names all these parts and
marks efforts left to the harness with `(harness default)`; the JSON document has the parts with their
values. Another note names the samples whose conditions are unknown as a whole.

When the efforts of all agent nodes have the same values and the same result, they share one row or one name
in text output, in `bench history` as well. Here a harness that does not report its model ran a graph with
three agent nodes, and no effort was set:

```{ .text .docs-wide }
── Starting conditions ─────────────────────────────────────────────────────────────────────────────────────────────────────
no known difference, but not everything is known
── Notes ───────────────────────────────────────────────────────────────────────────────────────────────────────────────────
Differences are the median of the compared side minus the median of the baseline.
Unknown on both sides: time.totalMs, time.agentMs, time.toolMs, time.waitingMs, time.outsideNodesMs, tokenUsage.inputTokens, tokenUsage.outputTokens, tokenUsage.cacheReadInputTokens, tokenUsage.cacheCreationInputTokens, cost.usd, retries, loopIterations, executions, attemptRetries
Cannot be confirmed as equal, because a value is unknown or left to the harness: effort (all 3 agent nodes) (harness default), nodes.acceptance.resolvedModels, nodes.code.resolvedModels, nodes.worker.resolvedModels
```

Otherwise, or with only one agent node, each node is listed on its own, such as `nodes.worker.effort`. JSON
output always lists each node.

### Compared gradings

Gradings are compared only when their `fingerprint` is equal, that is, when the same grader
configuration judged both sides and, for a review, the same models answered. Several graders are compared
one by one.

One review configuration can therefore have several fingerprints: when an alias means another model, when
an agent node was reached in only one of the gradings, or when its models are known in only one of them.
Such gradings are not compared, because other models, or a different number of agents, may have judged the
result. A new grading with `--like` does not always help, so prefer a reviewer without conditional agents.

- For a **review**, the numbers of `high`, `medium` and `low` findings are compared by their medians.
- For a **check**, the share of passed samples is compared by its mean, in percentage points.
- Every sample counts once. If it was graded several times with one configuration, it counts with the
  median of its findings or the share of its passed gradings. All single results are listed.
- `not_graded` is no result. It is neither a failed check nor a review without findings.
- Parts such as a `harnessVersion` or `resolvedModels` that are unknown are named, because an equal
  fingerprint cannot confirm them as equal. Efforts that are a
  [harness default](#effort-that-is-not-set) are named in a note of their own, unless the version of the
  harness and the resolved models are known.

The notes at the end of the card hold everything that limits a grader's result: these parts, warnings about
few samples, and [two groups](#majority-range-and-full-range) of findings. Each one names its grader by
kind and short fingerprint, such as `review 3b9d3b9d3b9d`.

Configurations with results on one side only are listed, but not compared. Samples without a result are named
in the notes. To include such a sample, repeat the recorded configuration with
[`zeroshot bench grade SAMPLE --like OTHER-SAMPLE`](#grade-a-stored-sample).

### Skipped samples

A record that this version cannot read, for example one that a newer version stored, does not hide the
others. It is skipped and listed in `unreadable` of the JSON document, or named on stderr when the command
prints text. `bench history` names it despite a filter, because nobody can tell whether it matches.

All your repositories share the state folder. If two of them have a scenario with the same name, their
samples are in the same folder. `bench compare` uses only those with the task of your scenario file.
Without a filter, `bench history` lists all of them and marks each change of the task, and its filters
do not tell the repositories apart. Give scenarios different names to keep their histories apart.

### Use the result in scripts

Both commands print one JSON document by default. The document has exact values in the units of the sample
and complete digests. For `bench compare` it also has what the text leaves out: the single value of each
sample, the values of [conditions that cannot be confirmed as equal](#differing-conditions) and the
difference between the success rates. Unknown measurements are `null`. A value marked with
[`*`](#read-the-comparison) in the text has `incomplete: true`; for single values of `bench compare`, see
`incompleteValues`.

In `bench compare`, the `values` of each measurement have the same order as the `samples` of that side.
`range` is the full range and `majorityRange` the [majority range](#majority-range-and-full-range), each with
`minimum` and `maximum`, or `null` when no value is known.
`warnings` holds the warnings about the two sides, and `gradings.groups[].warnings` those about a grader.
A note on [two groups](#majority-range-and-full-range) of a measurement is in `notes`, and one on two groups of
review findings in `gradings.groups[].warnings`.

In both commands, a part of the starting conditions has a `state`:

| `state`                 | Meaning                                                                                        |
| ----------------------- | ---------------------------------------------------------------------------------------------- |
| `known`                 | The part has the `value` beside it                                                             |
| `unknown`               | Zeroshot does not know the value                                                               |
| `not_reached`           | The run did not reach the node, so there are no resolved models                                |
| `harness_default`       | The plan sets no effort, so the harness uses [its own default](#effort-that-is-not-set)        |
| `reasoning_not_enabled` | The plan sets no effort, and Zeroshot therefore [turns reasoning off](#effort-that-is-not-set) |
| `absent`                | The part does not exist there                                                                  |

For a group of gradings, `unknownParts` names the parts whose value is unknown. `unconfirmedEfforts` holds
the `part` and `state` of each effort that is left to the harness and not confirmed as equal:

```json
[{ "part": "nodes.reviewer.effort", "state": "harness_default" }]
```

In `bench history`, the `fingerprint` of a sample with unknown conditions is `null`. The parts of a
`conditionsChange` are in `conditionsChange.differences`, or in `conditionsChange.unconfirmed` when the
value is unknown on one side or left to the harness, so that they have only possibly changed. A part has
a `since` of its own when its `earlier` value comes from an older sample than `conditionsChange.since`.

The exit code is 0 for every history and every comparison, whatever it shows. It is not 0 when there is
nothing to compare: a stale baseline, no earlier baseline sample, an unknown experiment, or a scenario
file that is missing or invalid. Then stdout is empty and stderr has the reason, whether the command
prints JSON or text.

## Exit code and interruption

This section is about the commands that measure and grade; those that
[compare samples](#use-the-result-in-scripts) have their own rules.

The exit code is 0 when the complete sample is stored, everything you asked for was delivered and the
scenario's grader, if it has one, gave a result. That includes a sample whose run or check failed, or
whose review has findings, because these are results: read `outcome.status` and `gradings`. Any other
exit code means that there is no complete sample or that its delivery or grading is incomplete.
`bench grade` follows the same rule for its grading.

In two cases the exit code is 0 without the delivery you asked for: you pressed Ctrl-C during the
measured run, or the run changed nothing, which gives no pull request. Scripts should read
`delivery.remoteBranch` and `delivery.pullRequest`.

- **Ctrl-C during the measured run** force-stops the run and stores its sample as `failed`, with the
  exit code 0. Press it once and wait for the last line. The result is neither pushed nor graded; stderr
  names the commands to do that yourself. The last status event can still show a running run, so read the
  outcome in the `sample`.
- **Ctrl-C before that**, for example during the warm-up, stops and cleans up without a sample. The
  stream then ends without a line that has `path` and `sample`.
- **stdout is closed**, for example by `| head -n 1`: the benchmark goes on and the sample is stored,
  delivered and graded as usual. stderr has a warning, and the exit code is not 0.
- **The delivery fails or you press Ctrl-C during it**: the sample is stored and printed with what was
  confirmed until then, and the exit code is not 0. The result is on the local branch. The message
  names the cause and the `git push` command to deliver it yourself. A failed delivery does not prevent
  the grading; Ctrl-C does.
- **The grader fails or you press Ctrl-C during it**: the sample is stored and printed, and the exit
  code is not 0. If the grader had started, its grading is `not_graded` with the reason. The message
  names the `zeroshot bench grade` command to grade the sample again.
- **The result cannot be collected**: nothing is delivered or graded. The sample is stored with `branch`
  and `headCommit` set to `null`, the exit code is not 0, and the temporary checkout stays. See
  [the reasons and what to do](#when-the-result-cannot-be-collected).
- **The command itself is killed during a run**: the run continues without anyone to store its sample.
  Its run ID is in the lines that were already written. Stop it with
  [`zeroshot force-stop RUN_ID`](observe-and-control.md#stop-only-with-explicit-intent) and delete its
  checkout in the `zeroshot-worktrees/benchmarks` folder beside the state folder.
- **The command itself is killed during the delivery**: the run has ended, so there is nothing to stop.
  The sample is stored, but without a confirmed delivery; the start of the stage names its `sampleId`.
  `remoteBranch` and `pullRequest` are `null` and `timeMs` is 0. The remote may have received the branch
  or the pull request all the same, so look there before you push the local branch yourself.
- **The command itself is killed during the grading**: the sample is stored without this grading; the
  start of the stage names its `sampleId`. A review continues like any other run, so stop it as described
  above. Delete the checkout, then grade the sample again.

### When the result cannot be collected

The message names the reason, the run and the path of the checkout:

- A submodule folder has new or changed files, or a submodule is at a commit that the start commit
  does not use for a submodule. This holds regardless of the submodule's `ignore` setting.
- The run created or changed the content of Git LFS files. A commit holds only pointers to it.
- Git cannot read the checkout, for example because the agent damaged its `.git` folder.
- The command could not confirm that the run has stopped. The run may still write to the checkout,
  so first stop it with
  [`zeroshot force-stop RUN_ID`](observe-and-control.md#stop-only-with-explicit-intent).

Copy the files you need out of the checkout, then delete its folder.

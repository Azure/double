# Dispatch agent steps to an agent program

`agent-dispatch` is a dispatch program for the [factory runner](../../factory/runner/README.md#run-a-workflow): `runner run` starts it once for each agent step, and it runs that step as one call to an agent program, a command-line program that runs an agent, with the step's agent loaded from the factory's plugin. People who run the factory on a machine without [Microsoft Conductor](https://github.com/microsoft/conductor) use it. The design dispatches through Conductor ([Workflow execution](README.md#workflow-execution)); `agent-dispatch` is a smaller adapter with one call to the agent program per attempt. This page says what holds for every agent program, and [Agent programs](#agent-programs) links the page for each one. Its code is in [`factory/runner/src/agent_dispatch.rs`](../../factory/runner/src/agent_dispatch.rs), with each agent program's part in a file of its own beside it, and its [tests](../../factory/runner/tests/agent_dispatch/main.rs) run it with a stand-in for each agent program. A test of what this page describes runs once for each of them.

## Run it

Give `agent-dispatch`, the agent program's name, and its options after `--` on the `runner run` command line. The run's `--workdir` is a directory that [`runner isolate`](../../factory/runner/README.md#give-a-run-its-own-repository) made. That repository holds only the run's target base and its own branch, with no remote and no recorded path to the source, so the agent cannot find another run's commits through it; an agent that knows the source's path on disk can still read it. `runner` refuses a linked worktree, a repository with alternate object stores or any remote or more than one local branch, a repository whose top-level directory is inside another repository, and any directory Git cannot inspect. A run directory under a home directory that is itself a Git repository is refused, so put run directories elsewhere:

```text
runner run ... -- agent-dispatch AGENT-PROGRAM [--program EXECUTABLE] [--plugin-dir DIR] [--cents-per-unit CENTS] [--model-for AGENT=MODEL]... [--repair-model MODEL] [ARG]...
```

| Option | Meaning | Default |
|---|---|---|
| `AGENT-PROGRAM` | The agent program that runs each step's agent, by its name in [Agent programs](#agent-programs) | required |
| `--program EXECUTABLE` | The executable to start | The one the agent program's page gives |
| `--plugin-dir DIR` | The factory's plugin directory, which holds `plugin.json` | `factory` under `--workdir` |
| `--cents-per-unit CENTS` | The cents that one unit of the runner's budget stands for | 10 |
| `--model-for AGENT=MODEL` | The model for one agent, by its name in any letter case; repeat it for more agents | none |
| `--repair-model MODEL` | The model for every repair attempt | none |
| `ARG` | Any other argument, passed to the agent program unchanged, such as `--model MODEL` | none |

The first argument that isn't one of these options starts the arguments passed on, so give the options before them.

Each step runs with the permission settings of the person who starts the run. `agent-dispatch` adds no permission of its own, except to reach the [directories a work order needs](#what-it-does-for-each-work-order). The agent program reads that person's settings, as it does in any other call, and the arguments passed on change them for one run. An agent session that starts the run doesn't hand on a permission mode or an approval that holds only for that session, so give it as an argument. Each agent program's page says which settings and options count. A step whose agent only reads is different: [`agent-dispatch` sets what that agent may use](#steps-that-only-read).

To update a saved `copilot-dispatch` command, replace `copilot-dispatch` with `agent-dispatch copilot`, `--copilot` with `--program`, and `--credits-per-unit` with `--cents-per-unit`. The numbers stay the same, because one AI credit is one cent.

## Agent programs

| `AGENT-PROGRAM` | Agent program | Page |
|---|---|---|
| `copilot` | [GitHub Copilot command-line program](https://docs.github.com/copilot/how-tos/copilot-cli) | [Dispatch agent steps to Copilot](agent-dispatch/copilot.md) |
| `claude` | [Claude Code](https://code.claude.com/docs/en/overview) | [Dispatch agent steps to Claude Code](agent-dispatch/claude.md) |

Each page gives the executable its agent program starts by default, the arguments a run needs, how the call is limited, and where the agent program says what the call spent.

## What it does for each work order

The runner gives `agent-dispatch` a work order: the step, its agent, its prompt, its input files, its output file, and its spending reservation. For each order, `agent-dispatch`:

- calls `EXECUTABLE` with the step's agent from the plugin in `DIR`;
- gives the agent the order's prompt, followed by sentences that ask it to write the JSON result to `result/result.json` beside the work order and to end its reply with a sentence that says so. A large result can be lost from the end of a reply, because the reply doesn't fit, a long line is cut, or the session compacts after the last message, so the file carries it. An agent with no tool that writes a file is asked to end its reply with the JSON result instead. The instruction is added to every prompt here, not in the step templates, so a run pinned to an older step contract gets it too;
- gives the agent program, with `--add-dir`, the directories of the order's input files and of each artifact its repair tasks name, and the `result` directory beside the work order, in addition to `--workdir`. The agent needs to read the first two and to write in the third, but `--add-dir` gives each whole directory the same way: the agent program and its permission options decide whether the agent can also write in a directory it was given to read. A repair task's artifact is the output a failed check rejected, so a builder sent back by a failed evaluation can read the repairs the evaluator wrote. That directory holds every output the run kept for the failed step, and for a call step the outputs of each step of the workflow it calls;
- limits the call to the step's reservation times `CENTS` cents, with the option the agent program's page gives;
- keeps the agent's whole reply in `reply.md` beside the work order;
- writes the JSON object in `result/result.json` to the order's output file when that file exists. It deletes any file left there by an earlier call before it starts the agent program, and the file decides the output whatever else the reply holds: a reply that is cut off, or that lost parts as the agent program printed it, changes nothing. A reply that ends with a question is the exception: the question decides as it does without a file, as the question paragraph below says, because the result the agent still asks about isn't settled. When the agent program kept the whole reply elsewhere, the question is the one that ends that reply, as the agent program's page says. A leading byte order mark in the file, which Windows PowerShell 5.1 writes, is skipped. Only a call whose agent program exits with 0 reads the file;
- otherwise, when the agent wrote no file, writes the JSON object that ends the reply, as the agent wrote it, to the order's output file. That object is the last object in the reply that parses on its own. An example object earlier in the agent's notes, a fenced block around the result, or a `{` that nothing closes, such as a path cut short as `/items/{id`, leaves the result as it is.

## Steps that only read

A workflow step with `read_only: true` has an agent that reads and searches files and does nothing else, such as the reviewer in [Review a pull request](workflows/pr-review.md). `agent-dispatch` sets what limits that agent, so the limits don't depend on the settings or the arguments of whoever starts the run. For such a step, `agent-dispatch`:

- gives the agent only the tools that read and search files, in `--workdir` and the directories of the order's input files. The agent has no tool that runs a command, writes a file, opens a URL, or starts another agent;
- asks the agent to end its reply with the JSON result, and makes no `result` directory;
- starts the agent program without `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN`, and `GITHUB_ENTERPRISE_TOKEN`;
- accepts only `--model` and `--effort`, each with a value, as arguments for the agent program, and refuses a work order with any other. Its own options, such as `--model-for`, work as they do for every step.

An `agent-dispatch` built before it supported such steps ignores `read_only`, and its agent gets the usual tools. A program that relies on the limits asks first, with `agent-dispatch --supports read-only`. It starts no agent, prints `read-only`, and exits with 0. An older `agent-dispatch` exits with 2 instead, because it takes `--supports` for an agent program it doesn't know.

The pages for [Copilot](agent-dispatch/copilot.md#steps-that-only-read) and [Claude Code](agent-dispatch/claude.md#steps-that-only-read) give the options each call gets.

## Choose a model for each agent

With `--model-for`, one group of agents can run on a different model from the rest. For example, agents that produce work, such as Rowan, which builds and fixes the fake, Sage, which writes scenarios, and Linden and Marin, which read contracts and released clients, can run on a cheaper model. Agents that judge work, which check results, diagnose failed repairs, and review designs, keep the stronger one; in the factory plugin those are Ellis, Noor, Dana, Quinn, Avery, and Iris. `agent-dispatch` has no data on what models cost, so which model is cheaper is the operator's choice.

Give the stronger model as the shared `--model`, and list only the producers in `--model-for`:

```text
runner run ... -- agent-dispatch copilot --cents-per-unit 6 --model-for rowan=CHEAPER-MODEL --repair-model STRONGER-MODEL --model STRONGER-MODEL --allow-all
```

An agent without its own entry, including a reviewer added later, then gets the stronger model. `--repair-model STRONGER-MODEL` runs work that a failed check sent back on the stronger model. A repair attempt is an order whose `attempt` is above 1, or one that carries repair tasks because a check failed. When `--repair-model` changes an attempt's model, `agent-dispatch` writes a `repair escalation` line to standard error with the step, the attempt, the agent, both models, and the failing check output. The runner keeps that line in the dispatch's `stderr.log`.

## What it reports

Once the agent program is running, before it can spend, `agent-dispatch` prints `{"started": true}` on standard output, so the runner counts the attempt even if `agent-dispatch` ends before its final report. While the agent program works, it prints `{"spending": UNITS}` each time the call has spent more units, so an attempt the runner stops at its time limit, before the agent program reports what the call spent, is charged what it showed so far rather than its whole reservation. After the call, it prints one more JSON line, `{"spent": UNITS}`, which the runner reads as the attempt's report, and exits with the agent program's exit status, or with 1 when the agent program's output says that the call failed or lacks its final event, or when the agent program exits with 0 and leaves no valid result:

- `spending` is the cents the agent program shows the call has spent so far, divided by `CENTS` and rounded up. `agent-dispatch` asks every half second. It prints no `spending` when the agent program doesn't show what a running call has spent, and prints `{"spending": null}` to withdraw what it reported when that no longer holds; a stopped call is then charged its whole reservation. The agent program's page says where the number comes from and when each case happens.
- `spent` is the cents the call used, divided by `CENTS` and rounded up. Without a report of them from the agent program, `spent` is the step's whole reservation, except that a call that exits with a failure and is shown to have started no session is charged nothing. [Copilot's page](agent-dispatch/copilot.md#spending-it-reports) says when that holds. A reported cost of 0 that can hide spending counts as no report, so `spent` is then the whole reservation.
- `prompt`, when the agent program is told to read its prompt from a file, is that file. The runner records it as the attempt's `prompt_file`.

Nothing the agent writes reaches standard output, so an agent's reply can't change what the step spent or whether it started. Each message `agent-dispatch` writes to standard error starts with `agent-dispatch:`.

When the reply says the agent is blocked, in a paragraph that starts with `Blocked:`, and the agent program succeeds, `agent-dispatch` prints `{"blocked": REASON}` before `spent` and keeps the result for the runner to check. The reason is the only part of the reply it passes on, and the runner blocks the run when the check fails and the reason names [a run input the step reads](../../factory/runner/README.md#run-a-workflow).

`agent-dispatch` exits with 1 and writes `output-file-not-json` to standard error when the agent program succeeds and `result/result.json` exists but doesn't hold one JSON object. The message names the file and gives the parse error with its line, column, and byte offset in the file, and the reply is not used in its place. The step then fails at once, with the reason in its `stderr.log`.

When the agent writes no file, `agent-dispatch` exits with 1 and writes `reply-not-json` to standard error when the agent program succeeds but the reply has no JSON object, or the JSON that ends the reply doesn't parse. The message gives the parse error, its line and column in `reply.md`, and the start of that line. The step then fails at once, with the reason in its `stderr.log`.

A run is unattended, so no one answers an agent's question. When the reply ends with a question, whether or not the agent wrote its result file, such as an agent that declines the work and asks the operator how to go on, the question routes back when the work order lists the step's route backs in `route_back`, each with the step that answers (`to`) and the output pointer that asks it (`when`). `agent-dispatch` then exits with 0 and writes a question result: `{"reply_question": Q}` with the same question at the chosen pointer, such as `{"needs_evidence": {"select-scope": [{"question": Q}]}}`. A question that contains one of the whole-word phrases requirement, requirements, use case, use cases, in scope, out of scope, authoritative, or which operations goes to the first route back in workflow order, select-scope in the service-build workflow, and any other question goes to the last, discover-behavior; a step with one route back sends every question there. The run routes back, that step answers, and the asking step runs again, as [Questions route back](README.md#questions-route-back) says. When the order lists no route back, `agent-dispatch` exits with 1 and writes `reply-asks-question` with the question. Either way it does so even when a JSON object comes before the question, because a result the agent still asks about isn't settled, so the step keeps no result from that reply.

A printed reply can be missing parts and still end in JSON that parses. The agent program's page says how `agent-dispatch` finds that out, where it recovers the whole reply, and how the call fails when it can't; for Copilot, see [Dropped events](agent-dispatch/copilot.md#dropped-events).

`agent-dispatch` refuses a work order before the agent program starts in these cases:

- the step has no prompt;
- `AGENT-PROGRAM` isn't a name in [Agent programs](#agent-programs). The reason lists the names;
- an option is malformed;
- the step [only reads](#steps-that-only-read) and an argument for the agent program isn't a model or an effort. The reason names the argument to remove;
- the executable can't start;
- a result file left by an earlier call can't be deleted, which gives `cannot remove the earlier result` with the file and the error, because the old file could pass for this call's result;
- the agent program can't make the call, for the reasons its page gives.

A refusal exits with 2 and prints `{"started": false, "reason": "..."}`, so the runner counts no attempt and stops with the reason.

## Set what a unit costs

Each step's `spending` limit and the run's budget are in the runner's units. One unit is `CENTS` cents, 10 by default, so at the default one unit is $0.10 USD.

`agent-dispatch` asks the agent program to stop each call at the step's reservation times `CENTS` cents and charges the call's cents divided by `CENTS`, rounded up, or the whole reservation when the agent program leaves no report of them, except that a call the runner stops at its time limit is charged its last `spending` and a failed call shown to have started no session is charged nothing ([`spent`](../../factory/runner/src/agent_dispatch.rs)).

The agent program's page says what a cent is in the amounts that program bills, the smallest limit it accepts, and what a run has cost; for Copilot, see [Set spending in AI credits](agent-dispatch/copilot.md#set-spending-in-ai-credits).

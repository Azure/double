# Sort the reviews that wait for a person

**Start:** a maintainer, or a program they run, wants to clear the pull requests that wait for a person. [`review-triage.yaml`](../../../factory/workflows/review-triage.yaml) sorts every question on them and returns one report that a maintainer can accept in one pass. It never approves, merges, dismisses, posts, or files anything.

## What it gives each item

The [test for asking a person](../../../.github/skills/contribution-review/references/ask-a-person.md) gives each item one outcome with a citation: settled, a fix for the author or an agent, a follow-up issue that doesn't block, or a decision for a person with its options and a recommendation. The report says how many decisions wait. The sorting agent is asked to put first the decisions that a description or comment says a customer asked for, then those that block the most pull requests. The contribution review applies the same test before it asks a maintainer anything, and both cite the [maintainer rulings](../../../.github/skills/contribution-review/references/maintainer-rulings.md).

An open question that several pull requests wait on, such as in a stack, is one item. It names the other pull requests in `also_waiting`, and the report counts the decision as open on each of them.

## Steps

```mermaid
flowchart LR
    List["pr-dispatch --waiting"] --> Sort["River sorts each item"]
    Sort --> Confirm["Ellis checks what would leave the queue"]
    Confirm --> Report["pr-dispatch renders the report"]
```

`pr-dispatch --waiting` lists the open pull requests with the `needs human review` label, and those that aren't drafts, that GitHub doesn't record as approved, and that either have a latest contribution review asking for a maintainer or a comment or review saying `Human review required`. A pull request also waits, even as a draft or after approval, while a comment or review asks a maintainer a question by their `@` name and none of the maintainers it names has written there since. `@Azure/double` names every maintainer. A contribution review report or a watcher's marker comment posted from a maintainer's account isn't their answer. A maintainer's own pull requests are listed like any other. Quoted text, code, and other team names don't count. The report ends by saying for each labelled pull request whether it holds an open decision, so that a maintainer can remove the label from the others. A maintainer is an author with write access to the repository, so membership in the organization isn't enough. It reads comments and review summaries, not a review's inline comments on lines of the diff, so a question or decision written only there isn't sorted or cited. It only reads GitHub, and stops with an error when 100 or more pull requests are open or a permission read fails.

The second agent doesn't see its own work: it checks every item that the first one didn't leave to a person. The report is rendered by a program, which reports an item as settled, a fix, or a follow-up only when the second check agreed. A check of each step's output refuses a waiting pull request that has no item and is in no item's `also_waiting`, a citation that names neither a rules file nor an entry of the input, a settled item that rests on the author's own words, and an item with no verdict.

## Run it

Build `factory-runner`, `agent-dispatch`, `prompts`, and `pr-dispatch`, and put them on `PATH`. From a checkout of `main`, save the list outside the worktree, make the run's repository as [give a run its own repository](../../../factory/runner/README.md#give-a-run-its-own-repository) describes, and [run the workflow](../../../factory/runner/README.md#run-a-workflow) with an [agent program](../agent-dispatch.md). The folder that holds the checkout must not be in a Git repository:

```bash
pr-dispatch --waiting > ../waiting.json
runner isolate --source . --base "$(git rev-parse HEAD)" --branch triage --dir ../triage-work
runner run --state ../triage-state --run triage --workflow ../triage-work/factory/workflows/review-triage.yaml --workdir ../triage-work --input waiting=../waiting.json -- agent-dispatch copilot --allow-tool=write
```

The run's input is `waiting`, the saved file. The last step's output holds the report in `report` and the number of items with each outcome. When the run is complete, save the report with [jq](https://jqlang.org/):

```bash
jq -r .report ../triage-state/runs/triage/steps/write-report/1 > ../triage-report.md
```

The agents run on your machine under your account. The command allows them to write files and no other tool that needs approval. Limit their tools as [agent dispatch](../agent-dispatch.md) describes, because pull request text is untrusted.

## Accept the report

Read the decisions first. To accept the rest, approve the report as a whole or name the items you reject. Then do the actions yourself or tell an agent to: answer on each pull request, file the follow-up issues, and send fixes to the authors. Accepting the report doesn't approve any pull request, and the [merge conditions](../../../CONTRIBUTING.md#how-a-pull-request-merges) still hold. Each item names the head it was sorted at, so sort again when that head changed.

# Dispatch agent steps to Claude Code

`agent-dispatch claude` runs each agent step as one call to [Claude Code](https://code.claude.com/docs/en/overview), Anthropic's command-line agent program. [Dispatch agent steps to an agent program](../agent-dispatch.md) says what `agent-dispatch` does with every agent program: its options, the result file, the reply, each agent's model, what it reports, and what it refuses. This page says what differs for Claude Code. Its code is in [`factory/runner/src/agent_dispatch/claude.rs`](../../../factory/runner/src/agent_dispatch/claude.rs), and its [tests](../../../factory/runner/tests/agent_dispatch/claude.rs) run it with a stand-in for Claude Code. The options and events this page names are those of Claude Code 2.1.358, which the [command-line reference](https://code.claude.com/docs/en/cli-reference) describes.

## Run it

Give `claude` as the agent program, then the [options](../agent-dispatch.md#run-it), then the arguments for Claude Code:

```text
runner run ... -- agent-dispatch claude --model MODEL
```

`--program` is `claude` by default. `MODEL` is a Claude Code model name.

A step has the [permissions](https://code.claude.com/docs/en/permissions) your own Claude Code settings give it: the mode in `permissions.defaultMode` and the rules in `permissions.allow` and `permissions.deny`. `--safe-mode` leaves them on. It turns off your hooks, so a hook that approves or blocks calls has no effect; use a `deny` rule to block a call. Without `defaultMode`, a step starts in Manual mode, even if your terminal sessions start in auto mode. Claude Code ignores the `allow` rules in a project's `.claude/settings.json` until you trust that folder, and each run has a new working folder, so keep the rules a run needs in your user settings, `~/.claude/settings.json`, or `settings.json` in `CLAUDE_CONFIG_DIR` when you set that variable.

Nobody answers a permission prompt during a run, so Claude Code denies a call your settings don't approve. To change the permissions for one run, or to give its steps the mode of the session that starts it, add Claude Code's own options, such as `--permission-mode acceptEdits` or `--allowedTools "Bash(cargo *),Bash(git *)"`. Two things matter when you choose them:

- `acceptEdits` [approves](https://code.claude.com/docs/en/permission-modes#auto-approve-file-edits-with-acceptedits-mode) ordinary edits, and still denies a write to a [protected path](https://code.claude.com/docs/en/permission-modes#protected-paths) during a run, such as a file in `.cargo` or `.devcontainer`. An `allow` rule in your settings doesn't approve such a write either.
- `bypassPermissions` approves nearly every call. Use it only in an isolated container or virtual machine that holds nothing the run may not change or read.

## What it adds to each call

A dispatched call runs in safe mode, which turns plugins off, so `agent-dispatch` builds each agent from its definition, `DIR/com.github.copilot/agents/AGENT.agent.md`, where `AGENT` is the step's agent in lowercase. The plugin's session hook, which gives an interactive session the [routing table](../../../factory/com.github.copilot/hooks/routing.md), doesn't run. A dispatched agent carries out one step and hands no work to another agent, so it doesn't need the table.

For each work order, in addition to [what `agent-dispatch` does for every agent program](../agent-dispatch.md#what-it-does-for-each-work-order), `agent-dispatch`:

- gives the agent the tools its definition grants, with `--tools`. A definition from before definitions named Claude Code's tools grants tool groups instead, and the agent gets each group's tools:

  | Tool group | Claude Code tools |
  |---|---|
  | `read` | `Read` |
  | `search` | `Glob`, `Grep` |
  | `edit` | `Edit`, `Write` |
  | `shell` | `Bash` |
  | `web` | `WebFetch`, `WebSearch` |

- puts the definition's instructions after Claude Code's own system prompt, with `--append-system-prompt-file`. A sentence that tells the agent to read `AGENTS.md` and follow it comes after them when `--workdir` holds that file, and then two sentences that say nobody watches the session and that the agent changes files only in the working folder and the result file's folder. The text is kept in `claude-system-prompt.md` beside the work order;
- gives the prompt on standard input, from `claude-prompt.md` beside the work order, so the prompt's length doesn't matter, and the report has no `prompt`;
- limits the call with `--max-budget-usd` to the step's reservation times `CENTS`, in dollars. Claude Code compares its spending with the limit only after each response arrives, so a call can pass it by the cost of one response, plus what subagents still running spend before they stop, as [Budget headroom](https://code.claude.com/docs/en/agent-sdk/agent-loop#budget-headroom) says;
- starts Claude Code with `--safe-mode`, `--strict-mcp-config`, `--no-chrome`, and `--no-session-persistence`, so the call runs without the operator's own instructions, skills, hooks, MCP servers, and browser, and keeps no session;
- starts Claude Code without each environment variable whose name starts with `CLAUDE`. A Claude Code session sets such variables for the commands it runs, so a session that starts the run doesn't change the step. A setting that such a variable would carry goes in a file given with `--settings`. Three kinds of such variables reach the call all the same, because they say how Claude Code signs in and which provider it calls: `CLAUDE_CODE_OAUTH_TOKEN`, `CLAUDE_CONFIG_DIR`, and each variable whose name starts with `CLAUDE_CODE_USE_`. Every other variable reaches the call, including `ANTHROPIC_API_KEY`;
- sets `BASH_DEFAULT_TIMEOUT_MS` to 30 minutes and `BASH_MAX_TIMEOUT_MS` to two hours, because an agent runs long builds, and sets `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS`, so no command outlives the step. Claude Code's [environment variables](https://code.claude.com/docs/en/env-vars) page describes each;
- turns off Claude Code's client telemetry with `DISABLE_TELEMETRY` and its error reporting with `DISABLE_ERROR_REPORTING`, which the same page documents;
- asks for the call as a stream of JSON events, with `--print --output-format stream-json --verbose`, and, when Claude Code exits, keeps every line it printed in `claude-events.jsonl` beside the work order. An earlier call's file is removed before the call, so a call the runner stops leaves none. The agent's reply is the `result` of the last event whose `type` is `result`.

## Steps that only read

For a step whose agent [only reads](../agent-dispatch.md#steps-that-only-read), `agent-dispatch` also:

- gives the agent only `Read`, `Glob`, and `Grep`, of the tools its definition grants;
- starts Claude Code with `--restricted`, which keeps its file tools to the directories the call gives it, and with `--permission-mode dontAsk`, which denies a call that would need an approval;
- tells the agent that it can read and search files and changes none, in place of the sentence about where it changes files.

`--restricted` needs [Claude Code 2.1.248 or later](https://code.claude.com/docs/en/cli-reference#cli-flags). An older version doesn't know the option, so the step fails.

## Spending it reports

[What it reports](../agent-dispatch.md#what-it-reports) says when `agent-dispatch` prints `spending` and `spent`.

`agent-dispatch claude` prints no `spending` while Claude Code works. The events give each message's tokens and no cost until the last one, and `agent-dispatch` has no data on what models cost. A call the runner stops at its time limit is charged its whole reservation.

`spent` is the `total_cost_usd` of the last `result` event, in cents, divided by `CENTS` and rounded up. Claude Code estimates the cost itself, at list prices, from the tokens the call used. On a subscription, the plan pays for work within its usage limits, and [usage credits](https://code.claude.com/docs/en/costs#add-usage-credits-to-your-subscription), when they are on, bill work past them. Without a `result` event, or without a cost in it, `spent` is the step's whole reservation. `spent` is also the whole reservation for a failed call whose `error_during_execution` result reports a cost of 0. Claude Code can report a cost of 0 after a session crashes, even if the call spent money, as [Recover totals after a session crash](https://code.claude.com/docs/en/agent-sdk/cost-tracking#recover-totals-after-a-session-crash) says. Every other result is charged the cost it reports, even a cost of 0.

## Calls that fail

The last `result` event says the call failed when its `is_error` is true or its `subtype` isn't `success`. The Agent SDK's [`SDKResultMessage`](https://code.claude.com/docs/en/agent-sdk/typescript#sdkresultmessage) type describes the event: one of a failed call has a list of `errors` in place of `result`. `agent-dispatch` then exits with 1 and writes the event's `subtype` and the start of its reply or its errors to standard error, whatever status Claude Code exits with. A call that reaches its `--max-budget-usd` limit fails this way, with the subtype `error_max_budget_usd`. The step gets no output, even when the agent wrote its result file, and `spent` is as [Spending it reports](#spending-it-reports) says, which can be more than its reservation.

When Claude Code prints no `result` event, the call has no reply, so `agent-dispatch` exits with 1 and the step gets no output.

In addition to [what it refuses for every agent program](../agent-dispatch.md#what-it-reports), `agent-dispatch claude` refuses a work order before Claude Code starts in these cases:

- the agent has no definition, or its definition has a problem that the [`agent-routing` check](../../../factory/checks/agent-routing/src/main.rs) reports, such as a tool the factory doesn't use;
- the step's reservation is 0, because Claude Code takes no limit of nothing;
- the step [only reads](#steps-that-only-read) and the agent's definition grants none of `Read`, `Glob`, and `Grep`.

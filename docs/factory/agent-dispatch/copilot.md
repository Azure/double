# Dispatch agent steps to Copilot

`agent-dispatch copilot` runs each agent step as one call to the [GitHub Copilot command-line program](https://docs.github.com/copilot/how-tos/copilot-cli). [Dispatch agent steps to an agent program](../agent-dispatch.md) says what `agent-dispatch` does with every agent program: its options, the result file, the reply, each agent's model, what it reports, and what it refuses. This page says what differs for Copilot. Its code is in [`factory/runner/src/agent_dispatch/copilot.rs`](../../../factory/runner/src/agent_dispatch/copilot.rs), and the [tests](../../../factory/runner/tests/agent_dispatch/main.rs) run it with a stand-in for Copilot.

## Run it

Give `copilot` as the agent program, then the [options](../agent-dispatch.md#run-it), then the arguments for Copilot:

```text
runner run ... -- agent-dispatch copilot --model MODEL --allow-all
```

`--program` is `copilot` by default. `MODEL` is a Copilot model name. `--allow-all` approves tools, paths, and URLs broadly, so use it only where you accept that. Deny rules and your organization's policy still apply. Nobody answers a permission prompt during a run, so Copilot denies a request that still needs one. To approve less, give `--allow-tool` rules instead, which `copilot help permissions` describes.

Your own Copilot settings and the environment that starts the run reach each step, and some of them change what Copilot approves. For example, `allowedUrls` in your settings approves the URLs it lists. `COPILOT_ALLOW_ALL` approves every tool, as `--allow-all-tools` does, and not every path and URL; its value `true` also trusts the working folder and loads its hooks. `COPILOT_ASSISTED_APPROVAL` has a model review each request instead of approving it outright, which isn't a security boundary. `copilot help environment` and `copilot help config` describe these and others. Copilot saves an approval you give with "don't ask again" for one repository or directory, and each run has a new one, so don't count on such an approval in a run.

## What it adds to each call

For each work order, in addition to [what `agent-dispatch` does for every agent program](../agent-dispatch.md#what-it-does-for-each-work-order), `agent-dispatch`:

- calls `EXECUTABLE` with the agent `PLUGIN:AGENT`, where `PLUGIN` is the `name` in `DIR/plugin.json` and `AGENT` is the step's agent in lowercase;
- gives a prompt over 12,000 characters in a file, `prompt/prompt.md` beside the work order, because Windows limits a command line to 32,767 characters. The agent may read that directory, and gets a short prompt that points to the file;
- limits the call with `--max-ai-credits` to the step's reservation times `CENTS` AI credits;
- turns off Copilot's client telemetry with `--disable-client-telemetry`, which `copilot --help` documents;
- keeps Copilot's usage report in `usage.json` and its logs in `copilot-logs/`, both beside the work order.

## Spending it reports

[What it reports](../agent-dispatch.md#what-it-reports) says when `agent-dispatch` prints `spending` and `spent`. For Copilot the amounts are AI credits, and [one unit is `CENTS` AI credits](#set-spending-in-ai-credits).

`spending` is the AI credits Copilot's record of the session shows so far, divided by `CENTS` and rounded up. `agent-dispatch` starts each call as a new session with an ID of its own, given with `--session-id`, so it knows that the record is `session-state/ID/events.jsonl` under `COPILOT_HOME`, or under `.copilot` in the user's home directory when `COPILOT_HOME` isn't set. It reads the record every half second and adds up `data.usage.copilotUsage.totalNanoAiu` of each `session.usage_record` event and `data.compactionTokensUsed.copilotUsage.totalNanoAiu` of each `session.compaction_complete` event, counting a line once Copilot ends it. With Copilot 1.0.129 that sum is the `totalNanoAiu` of the usage report Copilot writes when the session ends. When the Copilot arguments pick a session themselves, with `--session-id`, `--resume`, `-r`, or `--continue`, `agent-dispatch` doesn't know which record is the call's, and prints no `spending`. It also adds no `--session-id` and prints no `spending` when the eight IDs it tries all have a record already. When the record gets shorter than what `agent-dispatch` has read, or disappears after it was read, something rewrote it, so `agent-dispatch` prints `{"spending": null}` to withdraw what it reported and reads the record no more; a stopped call is then charged its whole reservation.

The runner stops `agent-dispatch` and Copilot together, so the charge for a stopped call is what the record showed at the last read, up to half a second before the stop. Events Copilot recorded after that read, a line it was still writing, and a model call still running at the stop aren't charged. `--max-ai-credits` still caps the call at its reservation.

`spent` is the AI credits the call used, divided by `CENTS` and rounded up. Copilot reports AI credits in billionths, as `totalNanoAiu` in the usage report; this field name was observed with Copilot 1.0.125. Without a usage report, `spent` is the step's whole reservation, as [What it reports](../agent-dispatch.md#what-it-reports) says.

## Dropped events

When the lines Copilot logged in `copilot-logs/` during the call say it dropped events from the stream it prints the reply from, the printed reply can be missing parts and still end in JSON that parses, so Copilot's own record of the session decides what the step keeps. Copilot 1.0.125 logs such a drop as a `copilot_sdk::router` warning that says `dropped events`, names the session as `"session_id":"ID"`, and counts the events as `"dropped":N`. Copilot 1.0.129 logs it for its own prompt-mode session when that session's stream outgrows the events its router holds, and the printed reply then loses whole stretches from its middle; `agent-dispatch` starts Copilot as a separate program and has no part in that router, so it can't keep the events from being dropped. Events Copilot drops elsewhere, such as from its analytics, carry none of the reply and change nothing. The record is `session-state/ID/events.jsonl` under `COPILOT_HOME`, or under `.copilot` in the user's home directory when `COPILOT_HOME` isn't set. A record holds the session's reply when every line parses as JSON, so a blank line inside it doesn't, it has a `session.shutdown` event, and its last assistant message has text. When the printed reply ends with that message, the drop changes nothing. When it doesn't, and the warnings name one session, that message is the reply: `agent-dispatch` keeps it in `reply.md` in place of the printed reply, takes the step's result from it as from any reply, and writes a line to standard error that gives the number of events, the log that reports them, and the record the reply came from. Otherwise, when the agent wrote no valid result file, `agent-dispatch` exits with 1 and writes `reply-incomplete`, with no output: when the warning names no session, no home directory locates the record, the record doesn't hold the reply, or the warnings name more than one session and the printed reply doesn't end with each one's last message. The message gives the number of events, the log that reports them, and what the record lacks. The AI credits were spent, so the report still carries them, and the runner charges the failed attempt.

A valid result file doesn't need the record. The recovered reply still decides a closing question, so when the record holds the reply, a question that ends it routes back or fails as `reply-asks-question`, as [What it reports](../agent-dispatch.md#what-it-reports) says, although the printed reply lost it. When the record can't supply the reply, for any of the reasons above, the valid file stands: the step succeeds with the file's object, and `agent-dispatch` writes the reason to standard error. A question the agent asked in a reply it couldn't recover isn't seen in that case.

## Set spending in AI credits

Each step's `spending` limit and the run's budget are in the runner's units, and [one unit is `CENTS` cents](../agent-dispatch.md#set-what-a-unit-costs), 10 by default. GitHub bills Copilot in AI credits, and one AI credit is $0.01 USD ([GitHub Copilot billing](https://docs.github.com/en/billing/concepts/product-billing/github-copilot-billing), [Models and pricing](https://docs.github.com/copilot/reference/copilot-billing/models-and-pricing)), so one unit is `CENTS` AI credits: 10 AI credits, or $0.10, at the default.

A measurement of 21 factory runs at 10 AI credits per unit, recorded from 2026-12-12 to 2026-12-20 UTC, shows how close the charge comes to the bill. The runs are the four completed service builds `graph-service-principals-1`, `graph-user-roles-2`, `arm-resource-groups-1`, and `key-vault-secrets-1`, and 17 more. Across them, 434 Copilot calls left a usage report: they used 27,400 AI credits, and each call's charge, rounded up to whole units, comes to 2,961 units in all: 9.25 AI credits per unit, 7.5% under 10. The same runs were charged 5,238 units in all; the other 2,277 units are whole reservations for calls that left no usage report, which the runner charges because it can't recover what they spent. The four completed builds used at least 1,866, 2,218, 4,055, and 6,037 AI credits, in their calls with a usage report, and were charged 538, 595, 555, and 883 units.

Copilot needs a limit of at least 30 AI credits for each call, so the smallest agent step's limit times `CENTS` must reach 30. `agent-dispatch` refuses a step whose limit is under 30 AI credits before Copilot starts, because Copilot 1.0.125 refuses a lower `--max-ai-credits` with `Use at least 30 AI credits.` and does no work. The refusal gives the `--cents-per-unit` value needed.

### The service build's budget

A [service build](../workflows/service-build.md) started without `--budget` gets the [`budget`](../../../factory/workflows/service-build.yaml) its workflow sets: 200 units, which is 2,000 AI credits at the default `CENTS`. The runner reads the workflow's budget in [`Run::start`](../../../factory/runner/src/run/machine.rs). Each of the completed builds above was charged more than 200 units, so a build like these stops over budget at the default; `runner authorize --amount UNITS` raises its budget, and the run continues where it stopped. To start with a different budget, give `--budget UNITS`. A different `--cents-per-unit` changes what each unit costs, so give a budget of 2,000 divided by `CENTS` units to keep the same limit in AI credits.

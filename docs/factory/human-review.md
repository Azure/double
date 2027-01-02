# Decide pull requests that need a person

`human-review` waits for open pull requests in `Azure/double` that have the [`needs human review` label](../../.github/skills/contribution-review/SKILL.md#set-the-label), or that ask you or the maintainer team a question in a comment, and posts what you decide on each. An agent runs it with the [human-review skill](../../factory/skills/human-review/SKILL.md): it asks you one short question at a time, with a recommendation, and posts the answer from your account. The program's code is in [factory/human-review](../../factory/human-review).

The [pull request watcher](pr-watch.md) reviews pull requests and sets the label without a person. `human-review` picks up where it stops: it needs a maintainer in the conversation, never writes a review of its own, and never merges.

## Start a session

You need [GitHub CLI](https://cli.github.com/) signed in to `github.com` as yourself, with write access to the repository, because the decision is posted as your review. Dismissing another maintainer's review also needs permission to dismiss reviews.

1. Use a checkout of `main` that you trust, and keep it on `main`. The agent takes its instructions and the program from there, so a pull request that you inspect can't change either. The agent reads pull requests through GitHub, and never checks them out.
2. From the checkout root, run `cargo build --locked -p factory-human-review`, and put `target/debug` on `PATH`.
3. Start an interactive session of your agent in the checkout. GitHub Copilot CLI finds the skill in the [factory plugin](../../factory/README.md). Another agent finds it in the task table of [AGENTS.md](../../AGENTS.md).
4. Ask it to walk you through the pull requests that need a human review.

The agent says how many decisions wait. To take only some of them, say so, for example "walk me through five". It presents them one at a time, while sub-agents research the next ones. Each one is a sentence about the change, one question under **Decide now**, and lettered options with the recommended one first, so you can answer with a letter. What a maintainer decided before is in a separate part above it, under **Already decided**, and the agent doesn't ask about that again. Ask for more about anything that isn't clear, or tell it to change what it would post. It posts only after you decide. When none is left, it keeps looking in the background until you tell it to stop, or you reach the cap.

Waiting uses no model, so it costs nothing however long it takes. The conversation itself costs more with each turn, because the agent sends all of it again. To keep it small, sub-agents read the pull requests and return only a draft. After every five decisions, and when none is left, the agent reminds you that you can say `fresh session`, and then gives you a message to start a new one with. What you skipped is in [the state folder](#the-state-folder), what you decided is on GitHub, and the message lists what you discussed but didn't decide. The new session researches the rest again.

When nothing is left to decide on a pull request, for example because a maintainer decided and nothing changed since, the agent skips it for a day and only names its number.

When the project's values, principles, or recorded decisions already answer a question, the agent doesn't ask it. It shows all of those in one table, with each answer and what settles it, and you approve the table or name the rows you don't agree with. Security, spending, breaking changes, and changes to the project's rules never go in the table, unless only the label is left to remove.

Issues that need a decision aren't part of this; [#1252](https://github.com/Azure/double/issues/1252) tracks them.

Every `human-review` command exits with 2, and prints the usage, when its arguments are wrong.

## Wait for pull requests

```text
human-review wait [--state DIR] [--once] [--interval SECONDS]
```

`wait` looks at the open pull requests, and exits with 0 as soon as at least one waits for you. Until then it looks again after each interval. A pull request waits for you when either is true:

- It has the label and needs your review. Drafts, and your own pull requests, which another maintainer decides, don't.
- Someone else's comment on it asks you something, on your own pull requests and on drafts too. The comment tags you and has a question mark, or tags the `@Azure/double` team, which asks any maintainer for a decision. Comments in resolved threads, quoted text, code blocks, and notes such as "on behalf of @you" don't count. The agent reads the comment to see whether it really asks something.

It leaves out:

- A pull request or a comment that you skipped less than a day ago, or for good. A skipped pull request comes back sooner when its diff changes.
- A pull request that a maintainer already asked for changes on through `human-review`. It waits for its author, and comes back when its diff changes. When the author replies without changing it, ask the agent for that pull request by number.
- A question that you answered through `human-review`, or for a question to the team, that any maintainer did. The program can't tell an answer that you typed on GitHub from an agent's comment, so the agent reads those and skips them for good.

A diff changes when the head, the base branch, or the merge base does: after a push, when someone retargets the pull request, or when the branch it's stacked on is rewritten. Other commits on the base branch don't change it.

It prints one line of JSON, a list with these fields for each pull request:

| Field | Meaning |
|---|---|
| `number`, `title`, `author`, `url` | The pull request. |
| `head`, `base`, `mergeBase` | Its last commit, the branch it merges into, and the commit where the two part. |
| `review` | Whether it needs your review. |
| `questions` | The `comment` and `author` of each question. The comment is the end of its address, such as `issuecomment-1`. |
| `customers` | How many people opened the issues that it closes, without bots and without members and collaborators of the project. |
| `blocks` | How many open pull requests are stacked on it, directly or through others. |

The list has the most `customers` first, then the most `blocks`, then the oldest.

| Option | Meaning |
|---|---|
| `--state DIR` | The folder where the program keeps its records, for every command. The default is in [your cache folder](#the-state-folder). |
| `--once` | Look once, and print `[]` when nothing waits. |
| `--interval SECONDS` | How long to wait between looks, plus up to a quarter more at random. The default is 300, and the shortest is 30. |

One look reads every open pull request, with the latest 100 comments, reviews, and review threads of each, and the latest 20 comments of a thread. A pull request that GitHub can't compare with its base is logged and left out, and the look fails only when nothing else waits. Without `--once`, a look that fails is logged and tried again after the interval.

## Post a decision

```text
human-review post NUMBER --head SHA --base BRANCH --merge-base SHA --decision approve|request-changes --body FILE [--state DIR] [--answers COMMENT]... [--dismiss REVIEW]...
```

`post` submits the text in `FILE` as a review of the commit `SHA`, and prints the review's address. It adds a hidden first line, `<!-- human-review -->`, which marks the review as a person's decision, `Head:`, `Base:`, and `Merge base:` lines that say what you read, an `Answers:` line for each comment given with `--answers`, and a note that an AI agent posted it on your behalf.

It posts nothing, and exits with 1, when the pull request isn't open, its head, base branch, or merge base isn't the one you give, it's your own, the text is empty, or a review given with `--dismiss` doesn't ask for changes.

The three together fix the diff that you read, which can [change without a push](#wait-for-pull-requests).

After it posts, it reads the three again. If they're the same, it makes these changes:

| Decision | Label | Reviews given with `--dismiss` |
|---|---|---|
| `approve` | Removed | Dismissed, with a link to the decision |
| `request-changes` | Kept | Dismissed, with a link to the decision |

If GitHub CLI fails while it sends the review, the program says that the decision may be posted and exits with 1. Read the pull request's reviews before you post again.

If the pull request changed, or one of these changes fails, the decision stays posted, and the program says what is missing and exits with 1. GitHub can't tie a label change to a diff, so a push in the moment between the read and the change can still lose the label until the next review.

An approval can meet the last condition for a merge. When auto-merge is on, GitHub then merges the pull request.

## Answer a question

```text
human-review answer NUMBER --head SHA --base BRANCH --merge-base SHA --answers COMMENT... --body FILE [--state DIR]
```

`answer` posts the text in `FILE` as a comment, and prints its address. The comment has the same added lines and note as a decision. It works on your own pull requests, and it doesn't change the label or any review. Give `--answers` once for each question that it answers.

It posts nothing, and exits with 1, when the pull request isn't open, its head, base branch, or merge base isn't the one you give, or the text is empty. If GitHub CLI fails while it sends the comment, the program says that the answer may be posted and exits with 1. Read the pull request's comments before you post again.

## Skip a pull request

```text
human-review skip NUMBER --head SHA --base BRANCH --merge-base SHA [--state DIR] [--for-good]
human-review skip NUMBER --comment COMMENT [--state DIR] [--for-good]
```

`skip` leaves a pull request's review or a comment out of the list on this machine for a day, or always with `--for-good`. A pull request comes back whenever its diff changes, even with `--for-good`. Skipping it doesn't skip the questions on it. To bring one back yourself, delete its file.

## The state folder

Every command keeps its records in your cache folder, unless you give another folder with `--state DIR`. Give the same one to every command, because a command doesn't see what another folder holds. The default is `$XDG_CACHE_HOME/azure-double/human-review` when `XDG_CACHE_HOME` is an absolute path, and otherwise:

| System | Default folder |
|---|---|
| macOS | `~/Library/Caches/azure-double/human-review` |
| Linux | `~/.cache/azure-double/human-review` |
| Windows | `%LOCALAPPDATA%\azure-double-cache\human-review` |

If you used another folder before, such as `~/human-review`, move its contents to the default one to keep what you skipped, or keep passing `--state` with it.

If you delete this folder, everything you skipped comes back, even with `--for-good`, and the records of what the program sent or tried to send are gone. What it posted stays on GitHub.

| Path | What it holds |
|---|---|
| `skipped/NUMBER`, `skipped/COMMENT` | When you skipped it, in seconds since the Unix epoch. The highest number means for good. For a pull request, the second line is the diff that you skipped. |
| `decisions/HEAD-N.json` | Each review of the head that the program sent, or tried to send, numbered from 1. |
| `decisions/answer-NUMBER-N.json` | Each answer on the pull request, in the same way. |

## Tests

Run the tests with `cargo test --locked -p factory-human-review`. They run the built program with a stand-in for `gh`, so no test calls GitHub. The comment at the top of [tests/decide.rs](../../factory/human-review/tests/decide.rs) explains how the program finds the stand-in.

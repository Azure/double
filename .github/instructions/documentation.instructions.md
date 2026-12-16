---
description: Rules for writing or changing documentation in Azure Double.
applyTo: "docs/**/*.md,README.md,**/README.md,CONTRIBUTING.md,AGENTS.md"
---

# Documentation instructions

Write for a reader who needs to do the work. After reading about a part of Azure Double, they should know its facts, understand how and why it works, be able to follow its procedures, and know what to do when a procedure doesn't fit.

## Rules for all documentation

- Describe the product as it is, in present tense, without first person.
- Don't describe temporary conditions, such as a missing feature or the repository's contents, unless a human explicitly requests it. Track each gap in an issue. Real output that shows an empty state, such as `No command groups are available.`, isn't such a description, so paste it as printed.
- Keep Markdown prose paragraphs on one line. Check spelling, Markdown rendering, and changed links. Preview issue forms on GitHub when changing them.
- Link each principle by its friendly name without its number, as in [Don't repeat yourself (DRY)](../../docs/design/principles.md#p14-dont-repeat-yourself-dry).
- Keep unreleased changes separate from released entries in release notes. Released entries describe shipped behavior only.
- Say what happens in plain words. Avoid *truth*, *trust*, and *honest* as claims about the product, the verbs *earn* and *shape*, and the word *fold*. Start a sentence with an article or determiner when one fits.
- Rewrite "owns" or "names" between two non-person things: name the real action instead, such as *contains*, *created*, *runs*, *defines*, or *holds*. For example, "Start a run in the workspace that owns the check" becomes "Start a run from the worktree that contains the check's code," and "Each value names the invariants it implies" becomes "Each value's row states the invariants it implies." Leave a person owning their own work, Rust's own term *ownership*, and a precise use such as a function naming a property or an error naming a field, as they are.
- The same vagueness can hide behind a verb that isn't *owns* or *names*: a non-person subject, an active-present verb, and an article before the object, as in "The scheduler drives the retries." Rewrite a sentence in that shape only when the verb stands in for a relationship it never states, as "The scheduler starts each retry." The shape by itself isn't a defect; most sentences built that way already say what the subject does.
- Name each Microsoft product or service by its official name and capitalization. Link to its public documentation at first mention. If a page has a Linux version, link to that version.
- Don't make claims about software Azure Double doesn't control. For claims about Microsoft services, cite what Microsoft publishes.
- When adding licensed material, include any required attribution in third-party notices at the repository root.

## Organize pages around entities

An **entity** is something a reader knows by name, such as a service, a CLI command group, or the portal. An **aspect** is one area readers ask about, such as configuration, everyday tasks, troubleshooting, or architecture.

- Give each entity one **root page**. Open with a few sentences on what the entity is and who uses it.
- On the root page, describe each aspect in a short paragraph and link to the page that covers it.
- Each deeper page covers one aspect of one entity. A large aspect links to its own deeper pages in the same way.
- Keep each fact on one page. Other pages link to it.

## Put pages under docs

These rules cover every Markdown page under `docs/`, the root `README.md`, `CONTRIBUTING.md`, `AGENTS.md`, and every `README.md` in a subfolder.

- Put documentation under `docs/`. Write first for people who use Azure Double: the root `README.md` shows how to install it and get a first result, and links each user page in its Documentation section. [The overview](../../docs/overview.md) is the entry point for those pages. It says what the emulators and the factory are and links every user page and every service.
- Link each page for people who change Azure Double, such as the architecture, a design page, or a factory page, from [the contributor documentation](../../CONTRIBUTING.md#documentation-for-contributors), not from the README or the overview.
- Describe architecture on two pages. `docs/architecture.md` covers the emulators: the components that exist, how they relate, and links to their code. [The factory design](../../docs/factory/README.md) is the factory architecture.
- Keep everything about one emulated service in its folder, `docs/services/<short>/`, where `<short>` is the service's short name in [the service registry](../../docs/services/services.yaml). `README.md` is the root page, each larger aspect has a page beside it, and the service's images are in `images/`. No page about the service lives elsewhere under `docs/`.
- Keep a subfolder `README.md` outside `docs/`, such as `portal/README.md`, short. It links to its page under `docs/`.
- When a change adds or changes an entity, update its pages, the overview or the contributor documentation that links them, and the architecture page in the same change.
- Keep the factory's pages together under `docs/factory/`: `README.md` is the factory design, `workflows/` has a page for each workflow, and `checks/` has a page for each check that needs one.
- Pages under `docs/design/`, and the factory design, describe intended designs. Each one says so in its opening and links to the code for each part that's built, and its text becomes concrete as parts land. The rules on present tense and on diagrams that match the code apply to the built parts.

## Cover five kinds of knowledge

Use the following questions to find gaps. The pages read as ordinary prose and don't use the kinds of knowledge as headings.

| Kind | Reader's question | Usual form |
|---|---|---|
| Fact | What are the exact names, values, defaults, limits, and outputs? | Table or reference entry |
| Concept | What is this and why does it exist? | Short explanation, often with a structural diagram |
| Process | What happens inside the product, including on failure? | Behavioral diagram with a short explanation |
| Procedure | What do I do, and how do I know each step worked? | Numbered steps with expected results |
| Principle | What's the best practice, what do I choose when a procedure doesn't fit, and why? | Best practice with its reason, or a decision table |

Cover all five kinds for each aspect of each entity when that aspect teaches a reader how to do something. Elsewhere, leave out a kind the reader wouldn't miss rather than pad a niche aspect.

For each aspect, list the reader's questions, find the page that answers each one, and write the missing answers.

## Draw diagrams in Mermaid

Draw a diagram when prose hides the parts of a system or the order of events. Use a fenced `mermaid` block. Choose the diagram from what the reader needs to see.

| Reader's question | Mermaid diagram |
|---|---|
| Which components exist, how do they relate, and where are the boundaries? | `graph` with a `subgraph` for each boundary, or `erDiagram` for stored data |
| What happens in one interaction, including on failure? | `sequenceDiagram` with an `alt` block for the failure |
| Which states does something move through and what causes each change? | `stateDiagram-v2` |

Draw what the code does. Each node and edge matches an implemented component or relationship. Use the same names in the diagram and prose. Introduce the diagram with a sentence explaining what it shows for readers who can't see it. Check that the diagram renders in the pull request's file view.

## Capture screenshots and terminal output

- Capture the real product surface from a reproducible [scenario](../../docs/design/principles.md#terms) on your machine, with fictional data. Never use a mockup, a generated image, or a redrawn interface.
- Use numbered callouts for controls you discuss. Draw them with a script, never by hand, and commit each image under `docs/images/`, or under `docs/services/<short>/images/` when it belongs to one service. Explain each callout beside the image and write alt text that states what the image shows. Say in the alt text or caption that the values are fictional.
- Before capturing, remove secrets and private identifiers, including tokens, real tenant IDs, real names, email addresses, and machine names. Open each image afterward and check again. In the pull request, name the scenario so anyone can retake it.
- Show actual terminal output in a `console` code block. Run each command and paste what it printed, including the exit code where it matters. Never type output by hand. A terminal surface whose color carries meaning, such as the CLI banner, may also have a screenshot.
- To shorten long output, replace the lines you cut with one `...` line. Never edit the lines you keep.
- A block whose info string has `runnable` after the language, as in the [getting-started guide](../../docs/getting-started.md), is a test: [cargo xtask guide-check](../../docs/xtask.md#cargo-xtask-guide-check) runs its commands and compares their output with the block. Run it after you change such a block or the behavior it shows. In such a block, `[..]` may stand for a value that differs on every run, such as a time. Say so in the text before the block.
- Run captures as `dev` with fictional data. Run IDs, ports, and temporary paths created inside the development container may appear. Replace any other personal identifier, host path, or secret with a placeholder and change nothing else in the output.

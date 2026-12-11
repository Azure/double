---
description: Rules for writing or changing documentation in Azure Double.
applyTo: "docs/**/*.md"
---

# Documentation instructions

Write for a reader who needs to do the work. After reading about a part of Azure Double, they should know its facts, understand how and why it works, be able to follow its procedures, and know what to do when a procedure doesn't fit.

## Rules for all documentation

- Describe the product as it is, in present tense, without first person.
- Don't describe temporary conditions, such as a missing feature or the repository's contents, unless a human explicitly requests it. Track each gap in an issue.
- Keep Markdown prose paragraphs on one line. Check spelling, Markdown rendering, and changed links. Preview issue forms on GitHub when changing them.
- Link each principle by its friendly name without its number, as in [Don't repeat yourself (DRY)](../../docs/design/principles.md#p14-dont-repeat-yourself-dry).
- Keep unreleased changes separate from released entries in release notes. Released entries describe shipped behavior only.
- Say what happens in plain words. Avoid *truth*, *trust*, and *honest* as claims about the product, the verbs *earn* and *shape*, and the word *fold*. Start a sentence with an article or determiner when one fits.
- Name each Microsoft product or service by its official name and capitalization. Link to its public documentation at first mention. If a page has a Linux version, link to that version.
- Don't make claims about software Azure Double doesn't control. For claims about Microsoft services, cite what Microsoft publishes.
- When adding licensed material, include any required attribution in third-party notices at the repository root.

## Organize pages around entities

An **entity** is something a reader knows by name, such as a service, a CLI command group, or the portal. An **aspect** is one area readers ask about, such as configuration, everyday tasks, troubleshooting, or architecture.

- Give each entity one **root page**. Open with a few sentences on what the entity is and who uses it.
- On the root page, describe each aspect in a short paragraph and link to the page that covers it.
- Each deeper page covers one aspect of one entity. A large aspect links to its own deeper pages in the same way.
- Keep each fact on one page. Other pages link to it.

## Cover five kinds of knowledge

Use the following questions to find gaps. The pages read as ordinary prose and don't use the kinds of knowledge as headings.

| Kind | Reader's question | Usual form |
|---|---|---|
| Fact | What are the exact names, values, defaults, limits, and outputs? | Table or reference entry |
| Concept | What is this and why does it exist? | Short explanation, often with a structural diagram |
| Process | What happens inside the product, including on failure? | Behavioral diagram with a short explanation |
| Procedure | What do I do, and how do I know each step worked? | Numbered steps with expected results |
| Principle | What do I choose when a procedure doesn't fit, and why? | Rule with its reason, or a decision table |

For each aspect, list the reader's questions, find the page that answers each one, and write the missing answers.

## Draw diagrams in Mermaid

Draw a diagram when prose hides the parts of a system or the order of events. Use a fenced `mermaid` block. Choose the diagram from what the reader needs to see.

| Reader's question | Mermaid diagram |
|---|---|
| Which components exist, how do they relate, and where are the boundaries? | `graph` with a `subgraph` for each boundary, or `erDiagram` for stored data |
| What happens in one interaction, including on failure? | `sequenceDiagram` with an `alt` block for the failure |
| Which states does something move through and what causes each change? | `stateDiagram-v2` |

Draw what the code does. Each node and edge matches an implemented component or relationship. Use the same names in the diagram and prose. Introduce the diagram with a sentence explaining what it shows for readers who can't see it. Check that the diagram renders before you commit it.

## Capture screenshots and terminal output

- Capture the real product surface from a reproducible [scenario](../../docs/design/principles.md#terms) on your machine, with fictional data. Never use a mockup, a generated image, or a redrawn interface.
- Use numbered callouts for controls you discuss. Explain each callout beside the image and write alt text that states what the image shows. Say in the alt text or caption that the values are fictional.
- Before capturing, remove secrets and private identifiers, including tokens, real tenant IDs, real names, email addresses, and machine names. Open each image afterward and check again. In the pull request, name the scenario so anyone can retake it.
- Show actual terminal output in a `console` code block, never an image. Run each command and paste what it printed, including the exit code where it matters. Never type output by hand.
- Run captures as `dev` with fictional data. Replace any other personal identifier or secret with a placeholder and change nothing else in the output.

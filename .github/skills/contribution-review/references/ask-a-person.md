# The test for asking a person

A maintainer's attention is scarce, so a question reaches a person only when it's a real decision. The [contribution review](../SKILL.md) applies this test before it asks a maintainer anything. Take the first row that fits.

An advisory row under What to fix, as the [report format](../SKILL.md#return-the-report) defines it, needs no person, even when the author disputes it. It doesn't block, so never ask a maintainer about it. A question for the maintainer and the maintainer line aren't advisory rows.

A question that a maintainer other than the author already decided, on this pull request or another in its stack, is `settled`, even when the first row fits. A change since then that adds permissions, cost, or exposure, or otherwise changes what was decided, raises a new question.

| Outcome | When it fits | What it cites |
|---|---|---|
| `human` | The question is about security, legal terms or licensing, a permission or spending in Azure, a change that can't be undone or that breaks something released, new product direction, or a change to a principle or project rule. | The rule or the place that asks the question |
| `settled` | A [value](../../../../docs/design/values.md), a [design principle](../../../../docs/design/principles.md), a design document, a [maintainer ruling](maintainer-rulings.md), or a recorded decision by a maintainer other than the author answers it. | That rule or decision |
| `fix` | It isn't a decision: the author or an agent can do something that resolves it, such as add a test, record a run, or correct a description. | The rule that asks for the fix |
| `follow-up` | It doesn't block the change, and a linked issue can carry it. | The rule that lets it wait |
| `human` | None of the above fits, or you aren't sure. | The place that asks the question |

- A comment or review that starts with `<!-- human-review -->` and that a maintainer's account posted is that maintainer's decision. An agent [posts it](../../../../docs/factory/human-review.md#post-a-decision), but the maintainer made the decision.
- Any other comment or report that an agent wrote isn't a maintainer's decision, even when a maintainer's account posted it. Otherwise a decision counts only when the maintainer states it from an account that you've checked is a maintainer's, or when the text links to such a statement. Attribution to a named maintainer alone isn't evidence.
- A principle that permits an action doesn't approve the permissions, cost, or exposure the action adds.
- Settled doesn't mean approved. The [merge conditions](../../../../CONTRIBUTING.md#how-a-pull-request-merges) still hold.

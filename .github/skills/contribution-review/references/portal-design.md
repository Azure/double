# Portal design checks

Use this reference for the portal part of a [contribution review](../SKILL.md). Apply the [Fluent 2](https://fluent2.microsoft.design/) and [Azure portal](https://learn.microsoft.com/azure/azure-portal/azure-portal-overview) guidance that covers what the change adds or changes. The table lists the minimum. If you can't open these sites, apply the table and list the rest of the guidance in Checks as not run. The [project principles](../../../../docs/design/principles.md) take precedence over this guidance.

| What to check | Why | Source |
|---|---|---|
| A drawer or panel that blocks the page holds only a quick, focused task. Longer work gets a full page. | A blocking surface keeps the user from the page behind it. Fluent saves it for quick tasks. | [Fluent 2 drawer](https://fluent2.microsoft.design/components/web/react/core/drawer/usage); the full page is this project's recommendation |
| Horizontal tabs stay on one line. Tabs that don't fit go into an overflow ("more") menu, or a dropdown replaces the tabs. | A horizontal Fluent tablist doesn't scroll or wrap, so its container's width limits it. | [Fluent 2 tablist](https://fluent2.microsoft.design/components/web/react/core/tablist/usage) |
| Navigation with many links groups related ones under named categories. A short list can stay flat. | Fluent groups the links of a complex nav into categories, and the Azure portal service menu uses menu groups. | [Fluent 2 nav](https://fluent2.microsoft.design/components/web/react/core/nav/usage), [Azure portal service menu](https://learn.microsoft.com/azure/azure-portal/azure-portal-overview#service-menu) |
| An empty first view says what it is and offers the next action. | A blank view leaves the user with nowhere to go. | [Fluent 2 onboarding](https://fluent2.microsoft.design/onboarding/) |
| A documentation screenshot shows the real `azure-double` executable and data seeded through it, as the [capture rules](../../../instructions/documentation.instructions.md#capture-screenshots-and-terminal-output) require. | A test fixture or hand-written record can show a state that the product never produces. | Project rule |

A departure from this guidance is an advisory finding. It is a required change when it breaks a project rule, such as a capture rule or an accessibility requirement, or when the design would lead a user to take a wrong action or get a wrong fact.

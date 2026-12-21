# Offline client recipes

The select-scope and discover-behavior steps follow these rules when they answer a question the build routed back.

A question about how to run a pinned released client offline against the fake, such as how it reaches a local authority, trusts a test root, or resolves a host name, asks for a tooling recipe, not for service behavior. Before you record a gap for one, read the recipes this repository already runs: the acceptance suites under `tests/acceptance/`, each with its README and test code, and [Client endpoints](../../../docs/client-endpoints.md). A recipe that a suite runs with the same released client answers the question; cite each file by its repository path, with a line anchor such as `tests/acceptance/key-vault/README.md#L7`.

Microsoft sources still settle what the service and its clients do, so a repository file never settles a behavior claim.

Each source is an `https://` URL or the path of a file in this repository, and the check refuses any other source as `answer-unsourced`.

# Storage Account Listing Acceptance

Run `cargo xtask acceptance-suite storage/listing` on Linux with rootless Podman. The task builds the packaged product and pinned official Azure CLI client, verifies client versions, and runs all nine locked cases from [suite.toml](suite.toml). Network egress is denied, TLS verification remains enabled, and all nine cases must fail against the closed-connection control.

The client checks exact group and subscription membership without assuming order, current account documents without keys, empty collections, repeat PUT preserving keys and Blob and Queue data, deletion and recreation, authenticated raw requests, and missing-header rejection on both routes. Each subprocess uses its own fictional tenant, subscription, and CLI profile. The existing [lifecycle suite](../lifecycle/README.md) and its incomplete ten-case gate remain separate and unchanged.

Listing cases run through `listing/run.py`, which installs the listing fixture before invoking the shared case functions. The standalone `lifecycle/run.py` dispatches only lifecycle cases; it rejects `--listing` and listing case names with a message directing callers to the listing driver.

The client image is `mcr.microsoft.com/azure-cli:2.94.1@sha256:fc2ba105c07d67414ed306c4c13acddddcd3af2b73d1fd7af42fe48681e6278e`; it provides Azure CLI and `azure-cli-core` 2.94.1, `azure-mgmt-storage` 25.3.0, and `azure-core` 1.39.0. The repeat-PUT case uses the Shared Key policy shipped in that image, not an added or patched client. [Storage Accounts](../../../../docs/services/storage/manage-accounts.md#list-accounts) documents the pinned ARM contract and boundaries. Azure validation remains open; pagination fixtures, PATCH, and per-principal authorization are outside this slice.

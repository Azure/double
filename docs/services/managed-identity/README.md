# Managed Identities for Azure Resources

Check how code that uses a [managed identity](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview) reaches its token endpoint locally. Azure Double runs a listener for the Azure Instance Metadata Service (IMDS) and App Service token endpoints that checks each token request's headers and answers a failed check as Azure does. It issues no tokens.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Start the listener and point a .NET or Python managed identity credential at it. |
| [Fail a token request and read the log](faults.md) | Make the next token request fail, then read what answered each request. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| IMDS metadata header | A token request without `Metadata: true` gets `400` `bad_request_102`. | [`an_imds_request_without_the_metadata_header_gets_bad_request_102.rs`](../../../crates/azure-double/tests/managed_identity.rs#L384) | |
| App Service secret | A missing or wrong `X-IDENTITY-HEADER` gets `403` with an empty body. | [`the_listener_checks_the_app_service_secret.rs`](../../../crates/azure-double/tests/managed_identity.rs#L218)<br>[`the_request_log_names_the_secret_check.rs`](../../../crates/azure-double/tests/managed_identity.rs#L254) | |
| Token request | A request that passes the checks gets `501` and no token. | [`the_listener_runs_at_its_origin_and_readiness_lists_it.rs`](../../../crates/azure-double/tests/managed_identity.rs#L44) | [⚠️](differences.md#tokens) |
| App Service settings | Startup output gives the `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` values. | [`readiness_gives_the_app_service_settings.rs`](../../../crates/azure-double/tests/managed_identity.rs#L181)<br>[`the_banner_lists_the_listener_and_the_app_service_settings.rs`](../../../crates/azure-double/tests/managed_identity.rs#L337) | |
| Listener address | The listener answers only at its origin's address.<br>Without `169.254.169.254` on an interface, `start` stops with an error. | [`the_listener_listens_on_the_address_its_origin_names.rs`](../../../crates/azure-double/tests/managed_identity.rs#L108)<br>[`the_imds_address_is_refused_clearly_when_this_machine_lacks_it.rs`](../../../crates/azure-double/tests/managed_identity.rs#L505) | [⚠️](differences.md#imds-address) |
| Faults | A [fault rule](../../management.md#fault-rules) answers before the secret check. | [`a_fault_rule_answers_before_the_secret_check.rs`](../../../crates/azure-double/tests/managed_identity.rs#L295) | |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | Which requests does the listener check, and what does each get? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients reach the listener, and how do I check again? |

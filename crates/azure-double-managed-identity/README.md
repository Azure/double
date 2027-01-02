# azure-double-managed-identity

Contributor notes for the managed identity listener. User documentation is in [Managed Identities for Azure Resources](../../docs/services/managed-identity/README.md).

## Routes and providers

The crate registers the `managed-identity` service with no routes of its own. The listener's host is `managedIdentity`, the name that fault rules and the request log use. It checks the `Metadata` header on Azure Instance Metadata Service (IMDS) requests to `/metadata/identity/oauth2/token` and `X-IDENTITY-HEADER` on `/MSI/token`, then answers `501` for a request no provider handles.

A [provider](../../docs/providers.md) issues tokens through routes on `Host::ManagedIdentity`. The listener's checks run before a provider sees a request, and a fault rule runs before the App Service secret check.

## Answer bodies

| Answer | Body |
|---|---|
| `501` for a checked request no provider handles | `{"error":{"code":"NotImplemented","message":"Azure Double doesn't emulate GET <path>."}}` |
| `400` for a missing IMDS `Metadata` header | `{"error":"bad_request_102","error_description":"Required metadata header not specified"}` |
| `403` for a wrong App Service secret | Empty |

The request log records the `400` as answered by `metadata-header`, the `403` by `identity-header`, and the `501` by `unrouted`.

## Example provider tests

The [example provider's start tests](../azure-double-provider-example/tests/start.rs) verify synthetic token responses for IMDS (`api-version=2018-02-01`) and App Service (`api-version=2019-08-01`) by sending HTTP requests to `azure-double-example` on loopback. Run them from the repository root with `cargo test --locked -p azure-double-provider-example --test start`.

| Test | Checks |
|---|---|
| [`a_provider_on_the_managed_identity_host_issues_tokens_for_checked_requests`](../azure-double-provider-example/tests/start.rs#L296) | A provider route answers a request that passed the checks. |
| [`the_test_issuer_answers_imds_in_the_documented_shape`](../azure-double-provider-example/tests/start.rs#L348) | The IMDS answer has the documented shape. |
| [`an_app_service_request_refused_for_its_secret_names_the_service`](../azure-double-provider-example/tests/start.rs#L360) | The request log entry of a refused App Service request names the provider's service. |
| [`an_imds_request_refused_for_its_metadata_header_names_the_service`](../azure-double-provider-example/tests/start.rs#L378) | The request log entry of a refused IMDS request names the provider's service. |

The managed identity tests in that suite launch the example executable with these arguments:

```sh
azure-double-example start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --managed-identity-origin http://127.0.0.1:0 --managed-identity-header synthetic-secret --output json
```

These are example-only HTTP tests. The [client endpoint probes](../../docs/client-endpoints.md#run-the-probes) use a stand-in, not either executable.

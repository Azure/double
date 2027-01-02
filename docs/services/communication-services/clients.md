# Tested clients

[Azure Communication Services](README.md) / Tested clients

The released client tests of Azure Communication Services email, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.Communication.Email` 1.1.0<br>`Azure.Identity` 1.21.0 | [suite.toml](../../../tests/acceptance/communication-services/suite.toml)<br>[pack.json](../../../tests/acceptance/communication-services/pack.json)<br>[CommunicationAcceptance.csproj](../../../tests/acceptance/communication-services/CommunicationAcceptance.csproj) | `cargo xtask acceptance-suite communication-services` |

`suite.toml` lists the required cases, and the project file pins both clients. `pack.json` gives each case's starting state, action, expected result, and comparison rules. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs the client on Linux with rootless Podman, offline, against the opt-in listener. Rust request tests in [communication_services.rs](../../../crates/azure-double/tests/communication_services.rs) also cover the limits, malformed requests, and the management operations.

- Each case creates its own resource, and empties every inbox before it starts. Run the suite against an Azure Double whose mail you don't need.
- The test creates resources, tenants, and grants, and reads inboxes, with plain HTTP requests to the management API. Every email request comes from the released client.
- The client waits up to 5 seconds between reads of an operation, so a case that waits for a send takes about that long.
- The Microsoft Entra case turns off the credential's authority validation in the test's own code, because the suite runs offline and `Azure.Identity` can't validate the local authority. It shows how the service treats a token, not that an unchanged application can sign in.

`EMAIL_PORTAL` and `EMAIL_AUTHORITY` name another loopback address for the portal and the authority.

## Runs against Azure

No run has compared these cases with an Azure Communication Services resource, so the suite has no recording such as `azure-exchanges.json`, and [Run suites against Azure](../../run-suites-against-azure.md) doesn't list it. [#1404](https://github.com/Azure/double/issues/1404) tracks checking its answers, and [Differences from Azure](differences.md) cites Microsoft's documentation instead.

## Cases by client

The matrix lists each scenario the acceptance suite runs with the released client, what the emulator leaves out, and the operations the Microsoft Entra emulation serves.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `email-send-and-poll-access-key` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-get-send-result-by-id` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-inbox-delivery` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-multiple-recipients-bcc-hidden` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-reply-to-headers-attachment` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-send-entra-token-credential` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-wrong-access-key-refused` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-no-recipient-refused-by-client` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-same-operation-id-single-delivery` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-offline-send` | Supported | Required. Acceptance: passed with Azure.Communication.Email 1.1.0 on runner dotnet-email. [Details](#coverage-details) |
| `email-wrong-access-key-error-code` | Unsupported | No source gives the status and code for a signature that doesn't match, so no scenario asserts them. Azure Double answers 501 and delivers nothing. Sources: https://learn.microsoft.com/en-us/rest/api/communication/authentication; https://github.com/Azure/azure-rest-api-specs/blob/83327afe471d7a2eb923de58b163658d45e0e5a7/specification/communication/data-plane/Email/stable/2025-09-01/CommunicationServicesEmail.json#L116-L128; https://github.com/Azure/double/issues/1404 |
| `email-unknown-sender-address` | Unsupported | No source gives the status and code for a sender address the resource doesn't have, or says whether the send or its operation fails, so no scenario asserts it. Azure Double answers 501 and delivers nothing. Sources: https://github.com/Azure/azure-rest-api-specs/blob/83327afe471d7a2eb923de58b163658d45e0e5a7/specification/communication/data-plane/Email/stable/2025-09-01/CommunicationServicesEmail.json#L116-L128; https://github.com/Azure/double/issues/1404 |
| `email-malformed-recipient-address` | Unsupported | No source gives the status and code for a recipient that isn't an email address, and the released client sends it without a check, so no scenario asserts it. Azure Double answers 501 and delivers nothing. Sources: https://github.com/Azure/azure-rest-api-specs/blob/83327afe471d7a2eb923de58b163658d45e0e5a7/specification/communication/data-plane/Email/stable/2025-09-01/CommunicationServicesEmail.json#L116-L128; https://github.com/Azure/azure-sdk-for-net/blob/3620d1a5ac0c80d1bd7061c65e7a54583ca53f22/sdk/communication/Azure.Communication.Email/src/Models/EmailRecipients.cs#L40-L46; https://github.com/Azure/double/issues/1404 |
| `email-repeat-operation-id-answer` | Unsupported | No source gives the answer to a repeated operation ID, so no scenario asserts it. Azure Double answers 501 and delivers no second copy. Sources: https://github.com/Azure/azure-rest-api-specs/blob/83327afe471d7a2eb923de58b163658d45e0e5a7/specification/communication/data-plane/Email/stable/2025-09-01/CommunicationServicesEmail.json#L77; https://github.com/Azure/double/issues/1404 |
| Signing in again after a claims challenge. | Unsupported | No source shows the email service answering a token with a claims challenge, so Azure Double never sends one. Sources: https://github.com/Azure/azure-sdk-for-net/blob/3620d1a5ac0c80d1bd7061c65e7a54583ca53f22/sdk/core/Azure.Core/src/Pipeline/BearerTokenAuthenticationPolicy.cs#L129-L153; https://github.com/Azure/azure-rest-api-specs/blob/83327afe471d7a2eb923de58b163658d45e0e5a7/specification/communication/data-plane/Email/stable/2025-09-01/CommunicationServicesEmail.json#L116-L146; docs/design/principles.md |
| Delivery reports, engagement tracking, suppression lists, and rate limits. | Unsupported | The service delivers every accepted message and doesn't limit sends by rate. Sources: https://learn.microsoft.com/en-us/azure/communication-services/concepts/email/email-overview; https://learn.microsoft.com/en-us/azure/communication-services/concepts/service-limits; docs/design/principles.md |
| Creating resources, domains, and sender usernames through Azure Resource Manager. | Unsupported | The management API creates the resource, and Resource Manager serves no Communication Services resources. Sources: https://learn.microsoft.com/en-us/azure/communication-services/concepts/email/email-domain-and-sender-authentication; docs/design/principles.md |
| SMS, chat, calling, rooms, and identity tokens. | Unsupported | The listener serves only the email API. Sources: https://learn.microsoft.com/en-us/azure/communication-services/overview; docs/design/principles.md |
| `token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `instance discovery` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

| Behavior | Operations | Sign-in |
|---|---|---|
| `email-send-and-poll-access-key` | Email_Send<br>Email_GetSendResult | Access key |
| `email-get-send-result-by-id` | Email_Send<br>Email_GetSendResult | Access key |
| `email-inbox-delivery` | Email_Send<br>Email_GetSendResult | Access key |
| `email-multiple-recipients-bcc-hidden` | Email_Send<br>Email_GetSendResult | Access key |
| `email-reply-to-headers-attachment` | Email_Send<br>Email_GetSendResult | Access key |
| `email-send-entra-token-credential` | Email_Send<br>Email_GetSendResult | Microsoft Entra token |
| `email-wrong-access-key-refused` | Email_Send | Wrong access key |
| `email-no-recipient-refused-by-client` | None: the client sends no request | None |
| `email-same-operation-id-single-delivery` | Email_Send<br>Email_GetSendResult | Access key |
| `email-offline-send` | Email_Send<br>Email_GetSendResult | Access key |

# Coverage

[Azure Communication Services](README.md) / Coverage

Every operation of the Azure Communication Services email API. `cargo xtask coverage` generates the table from the specification that the `communication-services` entry of the [service registry](../services.yaml) pins.

<!-- operations:start -->
Azure Double implements 2 of 2 operations of Azure Communication Services email 2025-09-01, from [azure-rest-api-specs at 83327af](https://github.com/Azure/azure-rest-api-specs/tree/83327afe471d7a2eb923de58b163658d45e0e5a7). More APIs have no pinned specification and aren't counted: Communication Services resource provider, Calling, Chat, Identity, Phone Numbers, Rooms, SMS.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

2 of 2 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/communication_services.rs "a_send_is_accepted_delivered_and_its_status_reads_succeeded") | [Email_GetSendResult](https://github.com/Azure/azure-rest-api-specs/blob/83327afe471d7a2eb923de58b163658d45e0e5a7/specification/communication/data-plane/Email/stable/2025-09-01/CommunicationServicesEmail.json#L15)<br>`GET /emails/operations/{operationId}` |
| [✅](../../../crates/azure-double/tests/communication_services.rs "a_send_is_accepted_delivered_and_its_status_reads_succeeded") | [Email_Send](https://github.com/Azure/azure-rest-api-specs/blob/83327afe471d7a2eb923de58b163658d45e0e5a7/specification/communication/data-plane/Email/stable/2025-09-01/CommunicationServicesEmail.json#L77)<br>`POST /emails:send` |
<!-- operations:end -->

## Microsoft Entra sign-in

The instance's authority serves the sign-in operations that [Operations](operations.md#microsoft-entra-sign-in) lists, and [Microsoft Entra ID](../entra/coverage.md) lists the rest.

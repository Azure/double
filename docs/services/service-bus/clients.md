# Tested clients

[Azure Service Bus](README.md) / Tested clients

The released client tests of Azure Service Bus, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.Messaging.ServiceBus` 7.21.0<br>`Azure.ResourceManager.ServiceBus` 1.2.0<br>`Azure.ResourceManager` 1.14.0<br>`Azure.Identity` 1.21.0<br>`Microsoft.Azure.Amqp` 2.7.0 | [suite.toml](../../../tests/acceptance/service-bus/suite.toml)<br>[pack.json](../../../tests/acceptance/service-bus/pack.json)<br>[packages.lock.json](../../../tests/acceptance/service-bus/packages.lock.json) | `cargo xtask acceptance-suite service-bus` |
| Python | [`azure-servicebus` 7.15.0](https://pypi.org/project/azure-servicebus/7.15.0/) | [suite.toml](../../../tests/acceptance/service-bus/python/suite.toml)<br>[pack.json](../../../tests/acceptance/service-bus/python/pack.json) | `cargo xtask acceptance-suite service-bus/python` |

Each `suite.toml` pins the client versions and lists the required cases: 93 for .NET and 6 for Python. The .NET suite excludes `out-of-slice-refused` and `out-of-slice-operation-refused`, because their validation found no source for Azure's answer. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs a suite on Linux with Podman, and the [acceptance suite README](../../../tests/acceptance/service-bus/README.md) describes its images.

## Runs against Azure

Add `--azure <subscription> --test-tenant <tenant-id>` to run the .NET cases against temporary Azure namespaces, as [Run suites against Azure](../../run-suites-against-azure.md) describes. The run skips seven cases, which the [acceptance suite README](../../../tests/acceptance/service-bus/README.md) lists. The Python suite doesn't run against Azure.

A recording of HTTP exchanges can't hold AMQP, so no recording or report is committed, as [Compared suites](../../run-suites-against-azure.md#compared-suites) says. [Differences from Azure](differences.md) gives the dates of the measurements it cites.

## Cases by client

The matrix lists each scenario with its acceptance result, each scenario Azure Double doesn't implement with the reason, each experience it doesn't emulate, and each operation another service provides.

<!-- coverage-matrix:start -->
Over `amqp`:

| Behavior | Status | Evidence or reason |
|---|---|---|
| `send-receive-peek-lock` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `complete-message` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `lock-exclusive` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `lock-expiry` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `queue-recreate` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `send-missing-queue` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `wrong-key-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `namespace-recreate` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `abandon-redelivers` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `abandon-with-a-lost-lock` | Supported | Required. Acceptance: passed with Microsoft.Azure.Amqp 2.7.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0. [Details](#coverage-details) |
| `max-delivery-count-dead-letters` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `max-delivery-count-by-lock-expiry` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `max-delivery-count-lowered` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `queue-update-ends-locks` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `queue-update-ends-links` | Supported | Required. Acceptance: passed with Microsoft.Azure.Amqp 2.7.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0. [Details](#coverage-details) |
| `dead-letter-explicit` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `dead-letter-complete-removes` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `dead-letter-a-dead-letter` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `dead-letter-abandon` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `renew-lock` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `settle-after-complete` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `settle-from-another-receiver` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `detached-link-late-settlement` | Supported | Required. Acceptance: passed with Microsoft.Azure.Amqp 2.7.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0. [Details](#coverage-details) |
| `management-replies-settled` | Supported | Required. Acceptance: passed with Microsoft.Azure.Amqp 2.7.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0. [Details](#coverage-details) |
| `management-link-queue-delete` | Supported | Required. Acceptance: passed with Microsoft.Azure.Amqp 2.7.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0. [Details](#coverage-details) |
| `expiry-without-dead-lettering` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `expiry-with-dead-lettering` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `expiry-while-locked` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `defer` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `receive-deferred-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `receive-deferred-several` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `duplicate-detection` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `duplicate-detection-ignores-case` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `peek` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `receive-and-delete` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `send-batch` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `message-too-large` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `redelivery-order` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `session-receiver-on-plain-queue` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `missing-queue-operations` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `schedule-due` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `schedule-by-property` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `schedule-order` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `schedule-numbers` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `schedule-time-to-live` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `cancel-later` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `cancel-scheduled` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `cancel-after-due` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `cancel-again-after-due` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `cancel-several` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `queue-messaging-regression` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `fan-out` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `subscription-messages` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `expiry` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `subscription-receive-and-delete` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `subscription-deferred-complete` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `batch-and-size` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `schedule` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `topic-schedule-cancel` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `topic-duplicate-detection` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `correlation-filter` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `sql-system-properties` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `sql-missing-and-null` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `sql-text` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `sql-arithmetic` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `sql-numbers-and-types` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `sql-logic` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `rule-actions` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `rule-manager` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `rule-manager-operations` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `rules-arm-to-client` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `missing-entities` | Supported | Required. Acceptance: passed with Azure.Messaging.ServiceBus 7.21.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.ServiceBus 1.2.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |

Over `http`:

| Behavior | Status | Evidence or reason |
|---|---|---|
| `namespace-create-long-running` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `authorization-rule-list-keys` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `queue-create` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `queue-settings-round-trip` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `queue-read-list-delete` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `namespace-lifecycle` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `namespace-connection-string` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `queue-resource-regression` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `topic-resource` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `topic-refused-settings` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `subscription-resource` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `subscription-refused-settings` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `rule-resource` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `default-rule` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `names-and-recreate` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `basic-tier` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `sql-refused-filters` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `sql-refused-actions` | Supported | Required. Acceptance: passed with Azure.ResourceManager.ServiceBus 1.2.0 on runner dotnet-service-bus; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.ServiceBus 7.21.0, Azure.ResourceManager 1.14.0, Microsoft.Azure.Amqp 2.7.0. [Details](#coverage-details) |
| `token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `openid-configuration` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `Subscriptions_List` | Provided by [Azure Resource Manager](../arm/README.md) | Azure Resource Manager serves this operation; this service's build doesn't implement it. |
| `ResourceGroups_CreateOrUpdate` | Provided by [Azure Resource Manager](../arm/README.md) | Azure Resource Manager serves this operation; this service's build doesn't implement it. |

Not tied to one protocol:

| Behavior | Status | Evidence or reason |
|---|---|---|
| Whether the old links of a queue, topic, or subscription serve one that is created again at once with the same name. | Unsupported | Azure's rule is unresolved. In one run on 2026-12-27, Azure let the old links of a queue serve the new queue, and no source says when Azure ends them. No run recorded Azure's answer for a topic or a subscription. Azure Double always ends them, which is a known [difference](differences.md#recreated-entities). The `entity-recreate-old-links` case checks only Azure Double's choice, so it isn't evidence of Azure's behavior. Sources: https://github.com/Azure/double/pull/1002 |
| Whether a new link can rely on a signature that its connection gave for a namespace that was deleted and created again with the same name. | Unsupported | Azure's rule is unresolved. In one run on 2026-12-27, Azure accepted such a link, and no source says how long it does. Azure Double refuses it, which is a known [difference](differences.md#recreated-namespace). The `namespace-recreate-old-signature` case checks only Azure Double's choice, so it isn't evidence of Azure's behavior. Sources: https://github.com/Azure/double/pull/1002 |
| `out-of-slice-operation-refused` | Not implemented | The scenario is open: its validation records that no source shows the AMQP error condition or the operation for a client operation outside this slice, so under Support only proven behavior it stays unlocked and isn't built. |
| `subscription-update-in-use` | Not implemented | No run against Azure recorded what an update that changes a setting of a subscription does to its open receivers and locked messages. Azure Double answers `501` to that update. An update of a subscription that no receiver or lock uses works, and so does an update to the same settings. The `subscription-update-in-use-refused` case checks only Azure Double's choice, so it isn't evidence of Azure's behavior. |
| Sessions, transactions, a queue's default time to live, auto-forwarding, send-via, other policies, updates of the other queue settings, runtime counts, batch deletion, Entra data authorization, WebSockets, the HTTP data API and ServiceBusAdministrationClient, partitioned and premium features, and other languages. | Unsupported | The use case names these later work outside this slice; they are refused, not faked. Support only proven behavior (docs/design/principles.md#p3-support-only-proven-behavior). Sources: https://learn.microsoft.com/azure/service-bus-messaging/service-bus-messaging-overview |
<!-- coverage-matrix:end -->

### Coverage details

The acceptance driver in [Program.cs](../../../tests/acceptance/service-bus/Program.cs) runs one test for each scenario with the released .NET clients.

Rust tests cover the same behavior without a client: the request tests in [`service_bus.rs`](../../../crates/azure-double/tests/service_bus.rs) and [`service_bus/topics.rs`](../../../crates/azure-double/tests/service_bus/topics.rs) for the Resource Manager rows, and the unit tests in [`messaging/tests.rs`](../../../crates/azure-double-service-bus/src/messaging/tests.rs), [`messaging/tests/topics.rs`](../../../crates/azure-double-service-bus/src/messaging/tests/topics.rs) and [`sql/tests.rs`](../../../crates/azure-double-service-bus/src/sql/tests.rs) for the others.

Two rows name connection tests of the AMQP crate, in [`connection.rs`](../../../crates/azure-double-amqp/tests/connection.rs). `None` marks a row that only the driver covers.

| Scenario | Driver test | Rust test |
|---|---|---|
| `send-receive-peek-lock` | `test_send_receive_peek_lock` | None |
| `complete-message` | `test_complete_message` | `a_message_is_completed_only_while_its_lock_is_held` |
| `lock-exclusive` | `test_lock_exclusive` | None |
| `lock-expiry` | `test_lock_expiry` | `a_message_is_completed_only_while_its_lock_is_held` |
| `queue-recreate` | `test_queue_recreate` | `a_link_does_not_reach_a_queue_that_was_created_again_with_the_same_name` |
| `send-missing-queue` | `test_send_missing_queue` | `a_signature_for_a_missing_queue_is_not_found` |
| `wrong-key-refused` | `test_wrong_key_refused` | `either_key_signs_until_the_signature_expires` |
| `abandon-redelivers` | `test_abandon_redelivers` | `a_settlement_changes_properties_of_every_simple_type_and_keeps_the_body` |
| `abandon-with-a-lost-lock` | `test_abandon_with_a_lost_lock` | `an_abandon_of_a_held_and_a_lost_lock_unlocks_the_held_message` |
| `max-delivery-count-dead-letters` | `test_max_delivery_count_dead_letters` | `an_abandoned_message_reaches_the_dead_letter_queue_at_the_limit` |
| `max-delivery-count-by-lock-expiry` | `test_max_delivery_count_by_lock_expiry` | `a_message_stops_being_delivered_at_the_queues_limit` |
| `max-delivery-count-lowered` | `test_max_delivery_count_lowered` | `a_lowered_delivery_limit_allows_one_more_delivery` |
| `queue-update-ends-locks` | `test_queue_update_ends_locks` | `an_update_that_changes_a_queue_ends_its_locks_and_receivers` |
| `queue-update-ends-links` | `test_queue_update_ends_links` | `an_update_that_changes_a_queue_ends_its_locks_and_receivers` |
| `dead-letter-explicit` | `test_dead_letter_explicit` | `a_management_disposition_defers_and_dead_letters_with_its_properties` |
| `dead-letter-complete-removes` | `test_dead_letter_complete_removes` | None |
| `dead-letter-a-dead-letter` | `test_dead_letter_a_dead_letter` | None |
| `dead-letter-abandon` | `test_dead_letter_abandon` | None |
| `renew-lock` | `test_renew_lock` | `a_renewal_or_settlement_with_one_lost_lock_changes_no_message` |
| `settle-after-complete` | `test_settle_after_complete` | `a_message_is_completed_only_while_its_lock_is_held` |
| `settle-from-another-receiver` | `test_settle_from_another_receiver` | None |
| `detached-link-late-settlement` | `test_detached_link_late_settlement` | `a_detached_links_deliveries_are_forgotten` |
| `management-replies-settled` | `test_management_replies_settled` | `a_management_request_gets_the_service_response_on_its_reply_link` |
| `management-link-queue-delete` | `test_management_link_queue_delete` | `a_link_does_not_reach_a_queue_that_was_created_again_with_the_same_name` |
| `expiry-without-dead-lettering` | `test_expiry_without_dead_lettering` | `a_peek_shows_an_expired_message_until_a_receive_drops_it` |
| `expiry-with-dead-lettering` | `test_expiry_with_dead_lettering` | `an_expired_message_moves_to_the_dead_letter_queue_with_its_reason` |
| `expiry-while-locked` | `test_expiry_while_locked` | `a_locked_message_expires_when_its_lock_ends` |
| `defer` | `test_defer` | `a_management_disposition_defers_and_dead_letters_with_its_properties` |
| `receive-deferred-refused` | `test_receive_deferred_refused` | `a_number_that_names_no_deferred_or_scheduled_message_is_not_found` |
| `receive-deferred-several` | `test_receive_deferred_several` | `a_deferred_receive_with_one_bad_number_takes_no_message` |
| `duplicate-detection` | `test_duplicate_detection` | `a_dropped_duplicate_uses_a_sequence_number` |
| `duplicate-detection-ignores-case` | `test_duplicate_detection_ignores_case` | `a_duplicate_inside_the_window_is_dropped_whatever_its_case` |
| `peek` | `test_peek` | None |
| `receive-and-delete` | `test_receive_and_delete` | `a_delivery_settled_on_send_carries_no_lock_token` |
| `send-batch` | `test_send_batch` | `a_batch_stores_each_of_its_messages_in_order` |
| `message-too-large` | `test_message_too_large` | None |
| `redelivery-order` | `test_redelivery_order` | None |
| `session-receiver-on-plain-queue` | `test_session_receiver_on_plain_queue` | `a_session_receiver_is_refused_rather_than_served_as_an_ordinary_one` |
| `missing-queue-operations` | `test_missing_queue_operations` | `a_signature_for_a_missing_queue_is_not_found` |
| `schedule-due` | `test_schedule_due` | None |
| `schedule-by-property` | `test_schedule_by_property` | `a_message_scheduled_for_the_past_is_active_at_once` |
| `schedule-order` | `test_schedule_order` | `due_messages_are_numbered_by_their_scheduled_times_before_later_sends` |
| `schedule-numbers` | `test_schedule_numbers` | `a_message_scheduled_for_the_past_is_active_at_once` |
| `schedule-time-to-live` | `test_schedule_time_to_live` | `a_scheduled_messages_time_to_live_counts_from_its_scheduled_time` |
| `cancel-later` | `test_cancel_later` | `a_cancel_removes_every_message_it_names_or_none` |
| `cancel-scheduled` | `test_cancel_scheduled` | `a_number_that_names_no_deferred_or_scheduled_message_is_not_found` |
| `cancel-after-due` | `test_cancel_after_due` | `a_cancel_after_the_scheduled_time_succeeds_and_leaves_the_message` |
| `cancel-again-after-due` | `test_cancel_again_after_due` | `a_second_cancel_of_a_message_succeeds_until_its_scheduled_time` |
| `cancel-several` | `test_cancel_several` | `a_queue_cancels_no_number_that_a_refused_cancel_named` |
| `namespace-create-long-running` | `test_namespace_create_long_running` | `a_namespace_is_created_by_a_long_running_operation` |
| `authorization-rule-list-keys` | `test_authorization_rule_list_keys` | `the_root_rule_lists_generated_keys_and_connection_strings` |
| `queue-create` | `test_queue_create` | `queues_are_created_read_listed_and_deleted` |
| `queue-settings-round-trip` | `test_queue_settings_round_trip` | `a_queue_keeps_its_dead_lettering_and_duplicate_detection_settings` |
| `queue-read-list-delete` | `test_queue_read_list_delete` | `queues_are_created_read_listed_and_deleted` |
| `namespace-lifecycle` | `test_namespace_lifecycle` | `a_namespace_is_listed_and_deleted_by_a_long_running_operation` |
| `namespace-connection-string` | `test_namespace_connection_string` | `the_root_rule_lists_generated_keys_and_connection_strings` |
| `queue-resource-regression` | `test_queue_resource_regression` | `queues_are_created_read_listed_and_deleted` |
| `queue-messaging-regression` | `test_queue_messaging_regression` | `a_message_is_completed_only_while_its_lock_is_held` |
| `topic-resource` | `test_topic_resource` | `topics_are_created_read_listed_and_deleted_with_azure_defaults` |
| `topic-refused-settings` | `test_topic_refused_settings` | `a_topic_setting_azure_refuses_is_refused_with_its_message` |
| `subscription-resource` | `test_subscription_resource` | `subscriptions_are_created_read_listed_and_deleted_with_azure_defaults` |
| `subscription-refused-settings` | `test_subscription_refused_settings` | `a_subscription_setting_azure_refuses_is_refused_with_its_message` |
| `subscription-update-in-use-refused`, which checks only Azure Double | `test_subscription_update_in_use_refused` | `an_update_that_changes_a_subscription_in_use_is_refused` |
| `rule-resource` | `test_rule_resource` | `rules_replace_the_default_rule_and_are_read_listed_and_deleted` |
| `default-rule` | `test_default_rule` | `rules_replace_the_default_rule_and_are_read_listed_and_deleted` |
| `names-and-recreate` | `test_names_and_recreate` | `a_name_is_a_queues_or_a_topics_and_a_recreated_topic_is_empty` |
| `namespace-recreate` | `test_namespace_recreate` | None |
| `namespace-recreate-old-signature`, which checks only Azure Double | `test_namespace_recreate_old_signature` | `a_new_link_on_an_open_connection_needs_a_signature_of_the_recreated_namespace` |
| `entity-recreate-old-links`, which checks only Azure Double | `test_entity_recreate_old_links` | `a_link_does_not_reach_an_entity_that_was_created_again_with_the_same_name` |
| `basic-tier` | `test_basic_tier` | `a_basic_namespace_refuses_a_topic` |
| `fan-out` | `test_fan_out` | `each_subscription_numbers_and_locks_its_own_copy` |
| `subscription-messages` | `test_subscription_messages` | `each_subscription_numbers_and_locks_its_own_copy` |
| `expiry` | `test_expiry` | `an_expired_copy_is_dropped_from_a_subscription_that_keeps_none` |
| `subscription-receive-and-delete` | `test_subscription_receive_and_delete` | None |
| `subscription-deferred-complete` | `test_subscription_deferred_complete` | None |
| `batch-and-size` | `test_batch_and_size` | None |
| `schedule` | `test_schedule` | `a_scheduled_message_reaches_the_subscriptions_that_exist_when_it_is_due` |
| `topic-schedule-cancel` | `test_topic_schedule_cancel` | `a_scheduled_message_reaches_the_subscriptions_that_exist_when_it_is_due` |
| `topic-duplicate-detection` | `test_topic_duplicate_detection` | `a_topic_drops_a_repeated_message_id_for_every_subscription` |
| `correlation-filter` | `test_correlation_filter` | `a_correlation_filter_selects_by_every_property_it_names` |
| `sql-system-properties` | `test_sql_system_properties` | `comparisons_select_by_application_and_system_properties` |
| `sql-missing-and-null` | `test_sql_missing_and_null` | `a_missing_property_is_unknown_and_never_selects` |
| `sql-text` | `test_sql_text` | `text_concatenates_and_like_escapes` |
| `sql-arithmetic` | `test_sql_arithmetic` | `division_by_zero_fails_the_filter` |
| `sql-numbers-and-types` | `test_sql_numbers_and_types` | None |
| `sql-logic` | `test_sql_logic` | None |
| `sql-refused-filters` | `test_sql_refused_filters` | `a_parse_error_names_the_token_as_azure_does` |
| `sql-refused-actions` | `test_sql_refused_actions` | None |
| `rule-actions` | `test_rule_actions` | `each_rule_with_an_action_gives_a_copy_of_its_own` |
| `rule-manager` | `test_rule_manager` | `the_rule_manager_adds_lists_and_removes_rules` |
| `rule-manager-operations` | `test_rule_manager_operations` | `the_rule_manager_adds_lists_and_removes_rules` |
| `rules-arm-to-client` | `test_rules_arm_to_client` | None |
| `missing-entities` | `test_missing_entities` | `a_link_that_no_entity_serves_is_refused` |

`queue-settings-round-trip` also updates a queue. The Rust test `an_update_of_a_queue_to_the_same_settings_keeps_its_locks_and_links` checks that an update without a new value ends nothing.

The `lock-expiry`, `abandon-with-a-lost-lock`, `max-delivery-count-by-lock-expiry`, and `expiry-*` tests create queues with short lock durations or message time-to-live values and wait past them. The scheduling tests wait until a message comes due.

### Python client

The [Python suite](../../../tests/acceptance/service-bus/python/suite.toml) runs the released package [`azure-servicebus` 7.15.0](https://pypi.org/project/azure-servicebus/7.15.0/) over TLS with certificate validation. Its tests are in [run.py](../../../tests/acceptance/service-bus/python/run.py).

The package ignores a port in a connection string when it connects over TLS ([`Connection`](https://github.com/Azure/azure-sdk-for-python/blob/azure-servicebus_7.15.0/sdk/servicebus/azure-servicebus/azure/servicebus/_pyamqp/_connection.py#L122-L125)), so the listener must use port 5671, as in `--service-bus-origin 'amqps://*.service-bus.azure-double.localhost:5671'`.

To trust Azure Double's [installation root](../../manage-installation-root.md), save it with `azure-double certificate export --out azure-double-root.pem`, and pass `azure-double-root.pem` as the client's `connection_verify` option. The suite passes its own copy of the root the same way.

| Scenario | Behavior | Test |
|---|---|---|
| `python-send-and-settle` | Sends, abandons, completes, and dead-letters messages with a reason. | `test_send_and_settle` |
| `python-topic-subscription` | Sends a message to a topic and receives it from a subscription. | `test_topic` |
| `python-wrong-key-refused` | A send with a wrong key raises `ServiceBusAuthenticationError`. | `test_wrong_key` |
| `python-missing-queue-refused` | A send to a queue that doesn't exist raises `ServiceBusAuthenticationError`. | `test_missing_queue` |
| `python-missing-deferred-refused` | A receive of an unknown deferred message gets the status `500`. | `test_missing_deferred` |
| `python-missing-scheduled-refused` | A cancel of an unknown number gets the status `500`, and a second one `400`. | `test_missing_scheduled` |

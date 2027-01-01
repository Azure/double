# Azure App Configuration

Test applications that read and write [Azure App Configuration](https://learn.microsoft.com/en-us/azure/azure-app-configuration/overview) settings locally. Create a store through the management API, then use a released client to set, read, list, lock, and delete key-values and read their revisions, signed in with the store's connection string or a [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) token.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Start the listener, create a store, and connect each released client. |
| [Seed test data](seed.md) | Import a tenant, create a store that trusts it, and write and read a key-value. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Connection string sign-in | A client signs in with the store's connection string.<br>A wrong secret gets `401`. | [`test_hmac_wrong_secret.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L355) | [⚠️](differences.md#request-date) |
| Microsoft Entra sign-in | A token from the local authority for the store's tenant signs in.<br>A token that fails validation, or from another tenant, gets `401`. | [`test_entra_token_flow.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L452)<br>[`test_entra_token_rejected.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L474)<br>[`test_entra_write_from_another_tenant.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L573) | [⚠️](differences.md#authority-validation) |
| Data roles | App Configuration Data Owner reads and writes.<br>App Configuration Data Reader only reads, also through nested groups.<br>A caller without the role gets `403` and changes nothing. | [`test_entra_write_without_role.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L524)<br>[`test_entra_write_as_reader.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L543)<br>[`test_entra_role_through_group.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L557) | [⚠️](differences.md#role-assignments) |
| Key-values and labels | A setting keeps its value, content type, description, and tags.<br>Each write gives it a new ETag.<br>The same key with different labels holds separate settings.<br>A deleted setting reads as not found. | [`test_set_and_get_setting_metadata.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L134)<br>[`test_same_key_different_labels.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L163)<br>[`test_delete_then_not_found.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L272) | [⚠️](differences.md#key-value-size) |
| Feature flags and Key Vault references | A feature flag and a Key Vault reference read back as typed settings.<br>The store never fetches the referenced secret. | [`test_typed_settings.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L338) | |
| Conditional requests | An add fails with `412` when the setting exists.<br>An update fails with `412` when its ETag is stale.<br>A read of an unchanged setting returns no value.<br>A weak ETag never matches a write, and `"*"` means the same as `*`.<br>A malformed ETag, such as one with a space, gets `400`. | [`test_add_if_absent.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L176)<br>[`test_update_if_match.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L195)<br>[`test_read_if_changed.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L220)<br>[`test_weak_etag.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L618)<br>[`test_quoted_wildcard.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L638)<br>[`test_whole_etag.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L654) | |
| Read-only locks | A locked setting refuses writes and deletes with `409` until it's unlocked.<br>The `409` comes even when the request's condition also fails. | [`test_read_only_lock.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L295)<br>[`test_lock_before_condition.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L679) | |
| Lists, filters, and pages | A list selects settings by key and label filters.<br>`$select` returns only the fields it names.<br>The client follows pages of 100 items.<br>A paging token from another store gets `400`. | [`test_list_filters_pages_select.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L233)<br>[`test_page_of_another_store.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L589) | [⚠️](differences.md#lists) |
| Revisions | Each write and each lock change leaves a revision, listed newest first. | [`test_list_revisions.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L322) | [⚠️](differences.md#revision-retention) |
| Key names | A key that contains `%`, or is `.` or `..`, gets `400` and stores nothing. | [`test_invalid_key.cs`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L690)<br>[`testDotKeys.java`](../../../tests/acceptance/app-configuration/java/AppConfigurationAcceptance.java#L59) | |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |

# Microsoft Graph

Test applications that read a directory through [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) API version `v1.0` locally. A test loads users, groups, service principals, and memberships through the [management API](../../management.md#tenants), then a released client lists them, reads them, and checks direct and nested memberships.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Run a .NET or Python sample, point your own client at the listener,<br>or let the Azure CLI call Graph. |
| [Seed test data](seed.md) | Load a tenant with a user and a group, read it back, and call Graph for it. |

## Emulated scenarios

Each scenario links to the released-client tests that run it, each named with its file extension, `.cs` or `.py`, so you can read working code for the calls your test makes. A `.rs` test sends the same requests from Rust, or runs the released Azure CLI. A ⚠️ links to a difference from Azure.

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Directory reads | Lists and reads of users and groups return the loaded resources.<br>A directory object read returns a user or a group of the right type.<br>`$select=aboutMe` on List users gets `501`. | [`test_read_directory_resources.cs`](../../../tests/acceptance/graph/Program.cs#L61)<br>[`test_read_default_user_properties.cs`](../../../tests/acceptance/graph/Program.cs#L405)<br>[`test_reject_single_user_properties_on_user_list.cs`](../../../tests/acceptance/graph/Program.cs#L424)<br>[`test_list_groups.py`](../../../tests/acceptance/graph/python/run.py#L173) | [⚠️](differences.md#about-me) |
| Lookups | A filter on a name, alias, mail, or principal name finds the matches.<br>A lookup that matches nothing returns an empty list. | [`test_lookup_groups.cs`](../../../tests/acceptance/graph/Program.cs#L83)<br>[`test_lookup_absent_group.cs`](../../../tests/acceptance/graph/Program.cs#L106)<br>[`test_lookup_member_and_guest_users.cs`](../../../tests/acceptance/graph/Program.cs#L118) | [⚠️](differences.md#filter-case) |
| Memberships | A user or group lists its direct groups, or its direct and nested groups. | [`test_read_direct_and_transitive_memberships.cs`](../../../tests/acceptance/graph/Program.cs#L150) |  |
| Membership checks | `checkMemberGroups` returns the requested groups the object belongs to.<br>`getMemberGroups` returns all its groups, or only security groups. | [`test_check_transitive_group_subset.cs`](../../../tests/acceptance/graph/Program.cs#L164)<br>[`test_check_no_matching_memberships.cs`](../../../tests/acceptance/graph/Program.cs#L182)<br>[`test_get_transitive_group_ids.cs`](../../../tests/acceptance/graph/Program.cs#L192) | [⚠️](differences.md#check-member-groups-limits) |
| Signed-in user | A delegated token reads its own profile and memberships through `/me`.<br>An application token gets `400` there. | [`test_read_own_group_memberships.cs`](../../../tests/acceptance/graph/Program.cs#L208)<br>[`test_read_own_profile_over_trusted_https.cs`](../../../tests/acceptance/graph/Program.cs#L289)<br>[`test_reject_app_only_own_profile.cs`](../../../tests/acceptance/graph/Program.cs#L437)<br>[`test_app_only_own_profile_exact_error.cs`](../../../tests/acceptance/graph/Program.cs#L445) |  |
| Paging | A client follows continuation links through users, groups, and memberships.<br>The last page has no link. | [`test_follow_collection_continuations.cs`](../../../tests/acceptance/graph/Program.cs#L236)<br>[`test_follow_group_continuation.py`](../../../tests/acceptance/graph/python/run.py#L180) |  |
| Tokens | v1.0 and v2.0 tokens for Graph are accepted.<br>A missing, altered, expired, or misdirected token gets `401`. | [`test_v1_delegated_profile.cs`](../../../tests/acceptance/graph/Program.cs#L306)<br>[`test_v1_application_user_read.cs`](../../../tests/acceptance/graph/Program.cs#L320)<br>[`test_v1_wrong_issuer_rejected.cs`](../../../tests/acceptance/graph/Program.cs#L332)<br>[`test_reject_invalid_authentication.cs`](../../../tests/acceptance/graph/Program.cs#L348) | [⚠️](differences.md#token-validation) |
| Missing objects | Reading a missing user, its memberships, or a service principal by `appId`<br>raises an `ODataError` with status `404` and code `Request_ResourceNotFound`. | [`test_read_missing_user_error.cs`](../../../tests/acceptance/graph/Program.cs#L362)<br>[`test_read_missing_membership_target.cs`](../../../tests/acceptance/graph/Program.cs#L398)<br>[`test_read_missing_service_principal_app_id.cs`](../../../tests/acceptance/graph/Program.cs#L633)<br>[`test_read_missing_user.py`](../../../tests/acceptance/graph/python/run.py#L192) | [⚠️](differences.md#missing-objects) |
| Throttling | A test injects `429` answers.<br>The client's retry handler waits, retries, and recovers, or gives up. | [`test_injected_throttling_envelope.cs`](../../../tests/acceptance/graph/Program.cs#L458)<br>[`test_retry_throttling_and_recover.cs`](../../../tests/acceptance/graph/Program.cs#L478)<br>[`test_exhaust_throttling_retries.cs`](../../../tests/acceptance/graph/Program.cs#L489) | [⚠️](differences.md#throttling) |
| Tenant edits | A change through the management API, such as a removed membership,<br>appears in the next Graph request. | [`test_reflect_shared_tenant_edits.cs`](../../../tests/acceptance/graph/Program.cs#L502) |  |
| Service principals | A client finds a service principal by name or `appId`,<br>reads it by object ID or `appId`, and pages through the list. | [`test_lookup_service_principal_by_name.cs`](../../../tests/acceptance/graph/Program.cs#L550)<br>[`test_read_service_principal_by_id.cs`](../../../tests/acceptance/graph/Program.cs#L563)<br>[`test_follow_service_principal_continuations.cs`](../../../tests/acceptance/graph/Program.cs#L571)<br>[`test_read_service_principal_by_app_id.cs`](../../../tests/acceptance/graph/Program.cs#L611)<br>[`certificate_keys_come_only_from_a_read_that_selects_them.rs`](../../../crates/azure-double/tests/graph_service_principals.rs#L326) | [⚠️](differences.md#certificate-keys) |
| Applications without roles | An application token without Graph roles reads its own service principal<br>and gets `403` for anything else. | [`test_reject_roleless_other_service_principal.cs`](../../../tests/acceptance/graph/Program.cs#L618)<br>[`roleless_client_reads_only_its_own_service_principal.rs`](../../../crates/azure-double/tests/graph_service_principals.rs#L459) | [⚠️](differences.md#permissions) |
| Azure CLI | `az ad user list`, `az ad group list`, `az ad user show`,<br>and `az ad group member check` work against a tenant that `azure-double init` seeds. | [`released_client_lists_the_seeds_directory_and_checks_its_group.rs`](../../../crates/azure-double/tests/client.rs#L480) | [⚠️](differences.md#token-audience) |
| Reproducible request IDs | With the same seed, error `request-id` values repeat from run to run. | [`test_reproduce_request_ids_from_seed.cs`](../../../tests/acceptance/graph/Program.cs#L647) |  |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |

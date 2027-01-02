# Microsoft Entra ID authority

Sign test users and applications in locally through a [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) authority. A test imports a fictional tenant, then uses a released client for authorization-code sign-in, application tokens, refresh, discovery, and sign-out, and passes the tokens to the other Azure Double services. This emulator is for development and testing only. Never enter real credentials.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Start the authority, run a working sample, and point your own client at it. |
| [Seed test data](seed.md) | Import a tenant with users, applications, consent, roles, and guests. |
| [Sign in a test user](sign-in.md) | Pick a test account or type a test password on the local sign-in page. |
| [Sign in with a certificate](certificate-credentials.md) | Register a test certificate and get application tokens with it. |

## Emulated scenarios

Each scenario links to the tests that run it. A test named with `.rs` sends the requests without a released client. A ⚠️ links to a difference from Azure.

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Authority validation | MSAL for Python validates the authority at its discovery address.<br>An authority on another host is refused. | [`instance_discovery.py`](../../../tests/acceptance/entra/instance_discovery.py#L146)<br>[`msal_for_python_validates_the_authority_and_looks_up_its_aliases.rs`](../../../crates/azure-double/tests/entra_instance.rs#L24) | [⚠️](differences.md#client-validation) |
| Account sign-in | A test user signs in by picking an account or typing a test password.<br>The application redeems the code. | [`Picking_an_account_signs_in_Adele.cs`](../../../samples/contoso-dotnet/tests/ContosoExpenses.Tests/ContosoExpensesTests.cs#L84)<br>[`A_password_signs_in_Alex_who_is_in_one_group.cs`](../../../samples/contoso-dotnet/tests/ContosoExpenses.Tests/ContosoExpensesTests.cs#L95)<br>[`own_cloud_sign_in.py`](../../../tests/acceptance/entra/own_cloud_sign_in.py#L144) | |
| Refused sign-in | A wrong password doesn't sign in.<br>A sign-in without imported consent returns an error to the registered callback.<br>The client makes no token request. | [`A_wrong_password_does_not_sign_in.cs`](../../../samples/contoso-dotnet/tests/ContosoExpenses.Tests/ContosoExpensesTests.cs#L113)<br>[`authorize_error.py`](../../../tests/acceptance/entra/authorize_error.py#L133) | [⚠️](differences.md#consent) |
| Redirect URIs | Only an exact registered callback receives a code or an error.<br>Any other address stays on the authority's error page. | [`unregistered_redirect_receives_no_code.rs`](../../../crates/azure-double/tests/entra.rs#L269)<br>[`a_registered_redirect_uri_that_is_unsafe_is_never_a_redirect_target.rs`](../../../crates/azure-double/tests/entra.rs#L602) | [⚠️](differences.md#redirect-uris) |
| Refresh | A refresh token gets new access and refresh tokens for the same scopes. | [`own_cloud_sign_in.py`](../../../tests/acceptance/entra/own_cloud_sign_in.py#L144)<br>[`grants_are_tenant_bound_and_refresh_requires_registered_credentials.rs`](../../../crates/azure-double/tests/entra.rs#L801) | [⚠️](differences.md#refresh) |
| Directory changes | Disabling a user, removing consent, or deleting the tenant refuses grants.<br>Restoring the user or consent accepts them again. | [`a_grant_whose_user_is_disabled_is_refused.rs`](../../../crates/azure-double/tests/entra_grants.rs#L181)<br>[`shared_directory_updates_and_deletion_change_authority_responses.rs`](../../../crates/azure-double/tests/entra.rs#L1016) | [⚠️](differences.md#consent) |
| Application tokens | A client secret or certificate gets a token for one resource's `/.default` scope.<br>The token holds the roles assigned to the application. | [`test_dotnet_certificate_client_credentials.cs`](../../../tests/acceptance/key-vault/dotnet/Certificates.cs#L17)<br>[`instance_discovery.py`](../../../tests/acceptance/entra/instance_discovery.py#L146)<br>[`client_credentials_need_one_imported_resources_default_scope.rs`](../../../crates/azure-double/tests/entra.rs#L1210) | [⚠️](differences.md#application-tokens) |
| Certificate credentials | A certificate registered for the application authenticates it.<br>An unregistered certificate is refused. | [`test_dotnet_certificate_client_credentials.cs`](../../../tests/acceptance/key-vault/dotnet/Certificates.cs#L17)<br>[`test_dotnet_unregistered_certificate.cs`](../../../tests/acceptance/key-vault/dotnet/Certificates.cs#L53)<br>[`the_rs256_assertion_azure_cli_sends_through_msal_for_python_authenticates.rs`](../../../crates/azure-double/tests/entra.rs#L1777) | [⚠️](differences.md#certificate-credentials) |
| Token versions and claims | The resource's registration picks a v1.0 or v2.0 access token.<br>ID tokens are v2.0 and carry the user's names for `profile`. | [`own_cloud_sign_in.py`](../../../tests/acceptance/entra/own_cloud_sign_in.py#L144)<br>[`client_credentials_follow_the_resource_token_version.rs`](../../../crates/azure-double/tests/entra.rs#L1167)<br>[`profile_scope_adds_the_user_names_to_the_identity_token.rs`](../../../crates/azure-double/tests/entra.rs#L1545) | |
| Client capabilities and voluntary claims | Declared client capabilities and voluntary ID token claims get tokens.<br>An essential claim or a claims challenge is refused. | [`voluntary_claims.py`](../../../tests/acceptance/entra/voluntary_claims.py#L75)<br>[`client_capability_declarations_are_accepted_and_claims_challenges_refused.rs`](../../../crates/azure-double/tests/entra.rs#L1277) | [⚠️](differences.md#claims) |
| Azure Double's own cloud | Under `--addressing named`, a scope such as `User.Read` gets a v1.0 token.<br>The token is for that cloud's Microsoft Graph, which accepts it. | [`own_cloud_sign_in.py`](../../../tests/acceptance/entra/own_cloud_sign_in.py#L144)<br>[`a_scope_without_a_resource_asks_the_clouds_graph_on_sign_in_and_refresh.rs`](../../../crates/azure-double/tests/addressing.rs#L512) | [⚠️](differences.md#own-cloud) |
| Guests | A guest signs in with its home account at the inviting tenant.<br>The token names the inviting tenant and the guest object.<br>`client_info` names the home account. | [`a_guest_signs_in_at_the_inviting_tenant_with_its_home_account.rs`](../../../crates/azure-double/tests/entra_tenancy.rs#L231)<br>[`picking_a_guest_preserves_its_home_account.rs`](../../../crates/azure-double/tests/entra_tenancy.rs#L238) | [⚠️](differences.md#guests) |
| Multitenant applications | A tenant holding a service principal serves another tenant's application.<br>A single-tenant application is unknown elsewhere. | [`a_single_tenant_client_is_unknown_outside_its_tenant.rs`](../../../crates/azure-double/tests/entra_tenancy.rs#L33)<br>[`a_tenant_that_holds_no_service_principal_doesnt_find_a_multitenant_client.rs`](../../../crates/azure-double/tests/entra_tenancy.rs#L47) | |
| `common` and `organizations` | A user signs in at an alias and gets tokens from the home tenant.<br>The home tenant is the one that verifies the sign-in name's domain. | [`organizations_signs_a_member_in_as_their_home_tenant.rs`](../../../crates/azure-double/tests/entra_alias.rs#L19)<br>[`common_signs_a_member_in_and_redeems_the_code_once.rs`](../../../crates/azure-double/tests/entra_alias.rs#L71) | [⚠️](differences.md#aliases) |
| Sign-out | Sign-out ends the local browser session.<br>It returns to a registered callback with the application's state. | [`Signing_out_needs_the_forms_antiforgery_token_and_ends_the_session.cs`](../../../samples/contoso-dotnet/tests/ContosoExpenses.Tests/ContosoExpensesTests.cs#L130)<br>[`logout_returns_encoded_state_without_client_id_and_clears_session.rs`](../../../crates/azure-double/tests/entra.rs#L978) | [⚠️](differences.md#sign-out) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which routes and grant types does Azure Double serve? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |

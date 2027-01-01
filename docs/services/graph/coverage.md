# Coverage

[Microsoft Graph](README.md) / Coverage

Every operation in the pinned specification, and whether Azure Double implements it. [Operations](operations.md) describes what each implemented request does.

<!-- operations:start -->
Azure Double implements 22 of the 63 listed operations of Microsoft Graph v1.0, from [msgraph-metadata at 30f6fb5](https://github.com/microsoftgraph/msgraph-metadata/tree/30f6fb54ea37691aef76a9d09cab413f14c82004). The list has selected operations from these areas: Directory Objects, Groups, Service Principals, Signed-in User, Users. The other operations of Microsoft Graph, including the rest of these areas, aren't listed or counted.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Directory Objects

3 of 10 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_membership.rs "directory_reads_return_the_tenants_users_and_groups") | directoryObjects.directoryObject.GetDirectoryObject<br>`GET /directoryObjects/{directoryObject-id}` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | directoryObjects.directoryObject.checkMemberGroups<br>`POST /directoryObjects/{directoryObject-id}/checkMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | directoryObjects.directoryObject.getMemberGroups<br>`POST /directoryObjects/{directoryObject-id}/getMemberGroups` |
| ❌ | directoryObjects.directoryObject.ListDirectoryObject<br>`GET /directoryObjects` |
| ❌ | directoryObjects.directoryObject.CreateDirectoryObject<br>`POST /directoryObjects` |
| ❌ | directoryObjects.directoryObject.UpdateDirectoryObject<br>`PATCH /directoryObjects/{directoryObject-id}` |
| ❌ | directoryObjects.directoryObject.DeleteDirectoryObject<br>`DELETE /directoryObjects/{directoryObject-id}` |
| ❌ | directoryObjects.directoryObject.checkMemberObjects<br>`POST /directoryObjects/{directoryObject-id}/checkMemberObjects` |
| ❌ | directoryObjects.directoryObject.getMemberObjects<br>`POST /directoryObjects/{directoryObject-id}/getMemberObjects` |
| ❌ | directoryObjects.GetCount-3210<br>`GET /directoryObjects/$count` |

### Groups

6 of 15 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_membership.rs "directory_reads_return_the_tenants_users_and_groups") | groups.group.ListGroup<br>`GET /groups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "directory_reads_return_the_tenants_users_and_groups") | groups.group.GetGroup<br>`GET /groups/{group-id}` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | groups.ListMemberOf<br>`GET /groups/{group-id}/memberOf` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | groups.group.checkMemberGroups<br>`POST /groups/{group-id}/checkMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | groups.group.getMemberGroups<br>`POST /groups/{group-id}/getMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | groups.ListTransitiveMemberOf<br>`GET /groups/{group-id}/transitiveMemberOf` |
| ❌ | groups.group.CreateGroup<br>`POST /groups` |
| ❌ | groups.group.UpdateGroup<br>`PATCH /groups/{group-id}` |
| ❌ | groups.group.DeleteGroup<br>`DELETE /groups/{group-id}` |
| ❌ | groups.group.checkMemberObjects<br>`POST /groups/{group-id}/checkMemberObjects` |
| ❌ | groups.group.getMemberObjects<br>`POST /groups/{group-id}/getMemberObjects` |
| ❌ | groups.group.GetGroupByUniqueName<br>`GET /groups(uniqueName='{uniqueName}')` |
| ❌ | groups.group.UpdateGroupByUniqueName<br>`PATCH /groups(uniqueName='{uniqueName}')` |
| ❌ | groups.group.DeleteGroupByUniqueName<br>`DELETE /groups(uniqueName='{uniqueName}')` |
| ❌ | groups.GetCount-044a<br>`GET /groups/$count` |

### Service Principals

3 of 15 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_service_principals.rs "app_id_filter_finds_the_principal") | servicePrincipals.servicePrincipal.ListServicePrincipal<br>`GET /servicePrincipals` |
| [✅](../../../crates/azure-double/tests/graph_service_principals.rs "service_principal_reads_by_id_and_app_id") | servicePrincipals.servicePrincipal.GetServicePrincipal<br>`GET /servicePrincipals/{servicePrincipal-id}` |
| [✅](../../../crates/azure-double/tests/graph_service_principals.rs "service_principal_reads_by_id_and_app_id") | servicePrincipals.servicePrincipal.GetServicePrincipalByAppId<br>`GET /servicePrincipals(appId='{appId}')` |
| ❌ | servicePrincipals.servicePrincipal.CreateServicePrincipal<br>`POST /servicePrincipals` |
| ❌ | servicePrincipals.servicePrincipal.UpdateServicePrincipal<br>`PATCH /servicePrincipals/{servicePrincipal-id}` |
| ❌ | servicePrincipals.servicePrincipal.DeleteServicePrincipal<br>`DELETE /servicePrincipals/{servicePrincipal-id}` |
| ❌ | servicePrincipals.ListMemberOf<br>`GET /servicePrincipals/{servicePrincipal-id}/memberOf` |
| ❌ | servicePrincipals.servicePrincipal.checkMemberGroups<br>`POST /servicePrincipals/{servicePrincipal-id}/checkMemberGroups` |
| ❌ | servicePrincipals.servicePrincipal.checkMemberObjects<br>`POST /servicePrincipals/{servicePrincipal-id}/checkMemberObjects` |
| ❌ | servicePrincipals.servicePrincipal.getMemberGroups<br>`POST /servicePrincipals/{servicePrincipal-id}/getMemberGroups` |
| ❌ | servicePrincipals.servicePrincipal.getMemberObjects<br>`POST /servicePrincipals/{servicePrincipal-id}/getMemberObjects` |
| ❌ | servicePrincipals.ListTransitiveMemberOf<br>`GET /servicePrincipals/{servicePrincipal-id}/transitiveMemberOf` |
| ❌ | servicePrincipals.servicePrincipal.UpdateServicePrincipalByAppId<br>`PATCH /servicePrincipals(appId='{appId}')` |
| ❌ | servicePrincipals.servicePrincipal.DeleteServicePrincipalByAppId<br>`DELETE /servicePrincipals(appId='{appId}')` |
| ❌ | servicePrincipals.GetCount-da6d<br>`GET /servicePrincipals/$count` |

### Signed-in User

4 of 8 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_bearer.rs "graph_accepts_a_delegated_member_token") | me.user.GetUser<br>`GET /me` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | me.ListMemberOf<br>`GET /me/memberOf` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | me.checkMemberGroups<br>`POST /me/checkMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | me.getMemberGroups<br>`POST /me/getMemberGroups` |
| ❌ | me.user.UpdateUser<br>`PATCH /me` |
| ❌ | me.checkMemberObjects<br>`POST /me/checkMemberObjects` |
| ❌ | me.getMemberObjects<br>`POST /me/getMemberObjects` |
| ❌ | me.ListTransitiveMemberOf<br>`GET /me/transitiveMemberOf` |

### Users

6 of 15 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_membership.rs "directory_reads_return_the_tenants_users_and_groups") | users.user.ListUser<br>`GET /users` |
| [✅](../../../crates/azure-double/tests/graph_bearer.rs "graph_accepts_each_of_its_audiences") | users.user.GetUser<br>`GET /users/{user-id}` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | users.ListMemberOf<br>`GET /users/{user-id}/memberOf` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | users.user.checkMemberGroups<br>`POST /users/{user-id}/checkMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | users.user.getMemberGroups<br>`POST /users/{user-id}/getMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | users.ListTransitiveMemberOf<br>`GET /users/{user-id}/transitiveMemberOf` |
| ❌ | users.user.CreateUser<br>`POST /users` |
| ❌ | users.user.UpdateUser<br>`PATCH /users/{user-id}` |
| ❌ | users.user.DeleteUser<br>`DELETE /users/{user-id}` |
| ❌ | users.user.checkMemberObjects<br>`POST /users/{user-id}/checkMemberObjects` |
| ❌ | users.user.getMemberObjects<br>`POST /users/{user-id}/getMemberObjects` |
| ❌ | users.user.GetUserByUserPrincipalName<br>`GET /users(userPrincipalName='{userPrincipalName}')` |
| ❌ | users.user.UpdateUserByUserPrincipalName<br>`PATCH /users(userPrincipalName='{userPrincipalName}')` |
| ❌ | users.user.DeleteUserByUserPrincipalName<br>`DELETE /users(userPrincipalName='{userPrincipalName}')` |
| ❌ | users.GetCount-ee47<br>`GET /users/$count` |
<!-- operations:end -->

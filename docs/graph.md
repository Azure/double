# Microsoft Graph

The Microsoft Graph provider serves the directory reads required by local tests. It reads users
and groups from the shared tenant store, so management changes appear in later Graph requests.

## Supported reads

The provider serves user and group collections, individual users and groups, directory-object
reads, direct and transitive membership reads, and the `checkMemberGroups` action. `$select`,
`$filter`, `$top`, `$count`, and opaque continuation links are supported for collection reads.
Group filters compare `displayName`, `mailNickname`, and `mail` values exactly.

Graph responses use the v1.0 JSON resource shape. Missing resources return a JSON Graph error
with status 404. Membership actions return a string collection containing only the requested
groups that the target belongs to.

## Not implemented

- More than 20 `groupIds`: the [Microsoft Graph checkMemberGroups
  contract](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0)
  documents the limit but does not define the response above it.
- Membership action continuation: the pinned metadata does not establish the continuation
  request's method, body, token format, or triggering condition.
- Result-limit error spelling for more than 11,000 groups: Microsoft Learn and the pinned
  metadata provide conflicting error-code spellings.
- Exact application-only `/me` error: the `/me` operation rejects application permissions, but
  the sources do not establish its complete error envelope.
- Directory roles, `wids`, `federatedIdentityCredentials`, and
  `signInSessionsValidFromDateTime`: the shared tenant store does not model these values.

# Tenant store contract, version 1

This fictional contract describes the store that the security check's tests run against. It doesn't describe an Azure service or record a test run.

The store keeps named text items for each tenant. `PUT /items/<name>` stores the request body and returns 204. `GET /items/<name>` returns 200 and the stored text, or 404 when the caller's tenant has no item with that name. `HEAD /items/<name>` returns the status and headers of the matching `GET` with no body.

Each request sends `Authorization: Bearer <token>`. The store knows four tokens:

| Token | Tenant | Role |
|---|---|---|
| `tenant-a-writer` | a | writer |
| `tenant-a-reader` | a | reader |
| `tenant-b-writer` | b | writer |
| `tenant-b-reader` | b | reader |

A request without a token, or with a token the store doesn't know, returns 401 and changes nothing. A reader's `PUT` returns 403 and changes nothing. Each tenant has its own items: one tenant's requests never read or change another tenant's items, even when the names match.

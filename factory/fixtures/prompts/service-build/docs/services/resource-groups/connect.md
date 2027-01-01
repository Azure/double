# Connect a client

[Resource groups](README.md) / Connect a client

This guide points the released client at the emulator.

The released azure-mgmt-resource 23.1.1 package reaches the emulator through its [documented `base_url` argument](https://learn.microsoft.com/python/api/azure-mgmt-resource/azure.mgmt.resource.resourcemanagementclient). Pass the emulator's address as `base_url` when you create `ResourceManagementClient`; the client needs no other change.

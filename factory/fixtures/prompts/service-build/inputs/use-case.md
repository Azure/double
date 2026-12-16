# Resource groups from a Python application

The step fixtures share this use case.

## Required

- Create a resource group with azure-mgmt-resource 23.1.1, check that it exists, and list the
  subscription's resource groups, following every `nextLink`.
- Delete the resource group and wait for the poller to finish.

## Where it runs

The application runs offline, with network egress denied, against the double's endpoints.

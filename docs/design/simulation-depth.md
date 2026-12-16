# Simulation depth

This proposal describes how a test selects what Azure Double simulates and how the [service catalog](../supported-functionality.md) and test results report what ran. A test can check how an application handles a failed virtual machine extension without starting a virtual machine.

## Choose a depth

The default is **simulated state**. The provider validates requests and updates the [environment's state store](state-store.md#decision). A test can set an outcome for a particular resource. The provider still checks the request and the caller's access before applying that outcome.

A test can opt into **local execution** for an operation that has a supported local runtime. A runtime is eligible only if it runs with outbound network access blocked ([Stay on the machine](principles.md#p1-stay-on-the-machine)) and requires no additional runtime setup after installation ([No environment setup beyond install](principles.md#p5-no-environment-setup-beyond-install)). Choosing a runtime requires a separate proposal. The catalog lists the available depths for each operation and API version. A resource setting takes precedence over its service setting within the same environment. If the requested depth is unavailable, the harness reports the unsupported selection before changing state. It never substitutes a simulation for requested execution.

## Compute example: an extension fails

[Azure Virtual Machines](https://learn.microsoft.com/en-us/azure/virtual-machines/states-billing) reports a VM's power state separately from provisioning state. An application can read the [extension's provisioning state](https://learn.microsoft.com/en-us/rest/api/compute/virtual-machine-extensions/get?view=rest-compute-2025-04-01) even when the VM is running.

1. In a fresh environment, a test selects simulated state for Compute. It creates a VM called `worker`, sets its simulated power state to `PowerState/running`, and verifies that the VM's instance view reports `PowerState/running`. Only then does the test set the provisioning outcome for its `setup` extension to `Failed`.
2. The application submits a valid request for `Microsoft.Compute/virtualMachines/worker/extensions/setup`. The provider records the selected outcome. No guest boots and no extension code runs.
3. A released client reads the extension. The test checks that the extension read returns HTTP 200 and `properties.provisioningState` equal to `Failed`. Separately, the test checks that the VM's instance view still reports `PowerState/running`. The test checks that the application reports the failed setup.
4. The test repeats the request in a second environment with a successful outcome. The client sees `Succeeded` there and still sees `Failed` in the first environment.

## What a passing test proves

The catalog marks the VM and extension as **simulated state**. The [factory result](factory.md#checking-service-behavior) records the resource, operation, API and client versions, effective depth, observed outcome and supporting evidence. The example passes when the application detects the simulated failure. It proves nothing about whether the extension installs on a guest.

For local execution, the result also identifies the runtime and links to evidence that the operation ran. A scenario that mixes depths reports each operation separately. These labels belong in the catalog and results, outside the Azure response.

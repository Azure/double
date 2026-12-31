# Resource Manager location acceptance

This suite runs the released-client tests for `Subscriptions_ListLocations` against the packaged product with no external network. The clients are the Azure SDK for Python, `azure-mgmt-resource-subscriptions` 1.0.0, and Azure CLI 2.94.1.

Build the images and run the suite with its control:

```shell
cargo xtask acceptance-suite arm
```

- `pack.json` holds the locked scenarios, and `tests.json` maps each one to its tests.
- `product.py` is an adapter in the product image. It starts and stops the packaged executable for each test, so each test has fresh state.
- `product-client.py` stands in for the `azure-double` executable in the client images and calls the adapter.
- `azure-cli-sign-in.sh` is the sample that the [Azure CLI page](../../../docs/clients/azure-cli.md#sign-in-from-a-script) shows. Each Azure CLI test signs in by running it.
- `run_suite.py` runs the tests and writes one result for each scenario.

The control accepts and closes every connection, including connections to the adapter. A test that fails against it shows that the test needs the product to start. It doesn't show which of the product's answers the test checks.

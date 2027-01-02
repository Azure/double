# The released Azure CLI image, unchanged, with the suite's runner and tests beside it. The image
# then runs with no network.
FROM mcr.microsoft.com/azure-cli:2.94.1@sha256:32a819682322c5479caff119b47bf5d74ee2c745f779220b719046560c37903a
COPY tests/acceptance/shared/suite_runner.py /suite/tests/acceptance/shared/
COPY tests/acceptance/arm/run_suite.py tests/acceptance/arm/locations_product.py tests/acceptance/arm/product-client.py tests/acceptance/arm/list_locations_cli.py tests/acceptance/arm/azure-cli-sign-in.sh /suite/tests/acceptance/arm/
COPY tests/acceptance/arm/role-definitions/run_client.py tests/acceptance/arm/role-definitions/role_definitions_cli.py tests/acceptance/arm/role-definitions/pack.json tests/acceptance/arm/role-definitions/tests.json /suite/tests/acceptance/arm/role-definitions/
RUN chmod 755 /suite/tests/acceptance/arm/product-client.py
ENV AZURE_DOUBLE_BIN=/suite/tests/acceptance/arm/product-client.py PYTHONDONTWRITEBYTECODE=1
ENTRYPOINT ["python3", "/suite/tests/acceptance/arm/role-definitions/run_client.py"]

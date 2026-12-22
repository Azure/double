# The Python released-client runner: msgraph-sdk 1.68.0 with azure-identity 1.27.1, installed from
# a hash-locked list while the image builds. The image then runs with no network.
FROM mcr.microsoft.com/azurelinux/base/python:3.12.16-2-azl3.0.20261207-amd64@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
COPY tests/acceptance/graph/python/requirements-lock.txt /acceptance/requirements-lock.txt
RUN python3 -m venv /locked \
 && /locked/bin/python -m pip install --quiet --no-deps --only-binary=:all: --require-hashes -r /acceptance/requirements-lock.txt \
 && /locked/bin/python -m pip check
COPY tests/acceptance/shared/suite_runner.py tests/acceptance/graph/python/run.py tests/acceptance/graph/python/tests.json tests/acceptance/graph/python/pack.json /acceptance/
# The root that the product image exported.
COPY fixture/product-root.pem /acceptance/product-root.pem
COPY fixture/leaf.pem fixture/key.pem /fixture/
ENV GRAPH_CERTIFICATES=/fixture GRAPH_PRODUCT_ROOT=/acceptance/product-root.pem
WORKDIR /acceptance
ENTRYPOINT ["/locked/bin/python", "/acceptance/run.py"]

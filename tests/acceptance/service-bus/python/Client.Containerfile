# The Python released-client runner: azure-servicebus 7.15.0, installed from a hash-locked list while the
# image builds. The client trusts only the product's installation root, which the product image
# creates. Build the product image first, name it with --build-arg PRODUCT_IMAGE=<product image>, and
# rebuild this image whenever the product image changes.
ARG PRODUCT_IMAGE
FROM ${PRODUCT_IMAGE} AS product

FROM mcr.microsoft.com/azurelinux/base/python:3.12.16-2-azl3.0.20261207-amd64@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
COPY tests/acceptance/service-bus/python/requirements-lock.txt /acceptance/requirements-lock.txt
RUN python3 -m venv /locked \
 && /locked/bin/python -m pip install --quiet --no-deps --only-binary=:all: --require-hashes -r /acceptance/requirements-lock.txt \
 && /locked/bin/python -m pip check
COPY tests/acceptance/shared/suite_runner.py tests/acceptance/shared/messaging_namespace.py tests/acceptance/service-bus/python/run.py tests/acceptance/service-bus/python/tests.json tests/acceptance/service-bus/python/pack.json /acceptance/
COPY --from=product /acceptance/product-root.pem /trust/product-root.pem
ENV SSL_CERT_FILE=/trust/product-root.pem
WORKDIR /acceptance
ENTRYPOINT ["/locked/bin/python", "/acceptance/run.py"]

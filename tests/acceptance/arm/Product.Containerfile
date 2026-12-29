# The product: the static azure-double executable at the root of the build context, behind the
# adapter that starts it with fresh state for each launch a test asks for.
FROM mcr.microsoft.com/azurelinux/base/python:3.12.16-2-azl3.0.20261207-amd64@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
COPY azure-double /usr/local/bin/azure-double
COPY tests/acceptance/arm/product.py /acceptance/product.py
RUN chmod 755 /usr/local/bin/azure-double
ENTRYPOINT ["python3", "/acceptance/product.py"]

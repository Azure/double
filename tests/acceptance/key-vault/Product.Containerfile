FROM mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
COPY azure-double /usr/local/bin/azure-double
COPY tests/acceptance/key-vault/product.py /acceptance/product.py
RUN chmod 755 /usr/local/bin/azure-double
ENTRYPOINT ["python3", "/acceptance/product.py"]

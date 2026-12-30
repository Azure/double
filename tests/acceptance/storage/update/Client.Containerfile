ARG PRODUCT_IMAGE
FROM ${PRODUCT_IMAGE} AS product

FROM mcr.microsoft.com/azure-cli:2.94.1@sha256:fc2ba105c07d67414ed306c4c13acddddcd3af2b73d1fd7af42fe48681e6278e
ENV PYTHONPATH=/usr/lib/az/lib/python3.12/site-packages
COPY --from=product /tmp/product-root.pem /trust/product-root.pem
COPY tests/acceptance/storage/lifecycle/run.py /acceptance/lifecycle.py
COPY tests/acceptance/storage/listing/run.py /acceptance/listing.py
COPY tests/acceptance/storage/update/run.py /acceptance/update.py
COPY tests/acceptance/storage/update/pack.json /acceptance/pack.json
ENTRYPOINT ["python3", "/acceptance/update.py"]

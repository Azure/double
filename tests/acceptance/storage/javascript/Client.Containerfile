# The client adds the product's installation root, which the product image creates, to the roots that
# Node trusts. Build the product image first, name it with --build-arg PRODUCT_IMAGE=<product image>,
# and rebuild this image whenever the product image changes.
ARG PRODUCT_IMAGE
FROM ${PRODUCT_IMAGE} AS product

FROM mcr.microsoft.com/azurelinux/base/nodejs:24@sha256:71e1e7195cc8811513b5a82f8baea5af24f29ca8bfe7af4b1b8e9e4b96930a93
WORKDIR /acceptance
COPY tests/acceptance/storage/javascript/package.json tests/acceptance/storage/javascript/package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY tests/acceptance/storage/javascript/LICENSE tests/acceptance/storage/javascript/*.mjs ./
COPY tests/acceptance/storage/javascript/azure-exchanges.json tests/acceptance/storage/javascript/exchange-rules.json tests/acceptance/storage/javascript/new-answers.json ./
COPY --from=product /acceptance/product-root.pem /trust/product-root.pem
ENV NODE_EXTRA_CA_CERTS=/trust/product-root.pem
ENTRYPOINT ["node", "/acceptance/run.mjs"]

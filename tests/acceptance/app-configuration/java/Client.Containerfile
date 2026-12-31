# The Java released-client runner: azure-data-appconfiguration 1.12.2 and the libraries it depends
# on, each downloaded from Maven Central and checked against its hash in jars-lock.txt while the
# image builds. The client trusts only the product's installation root, which the product image
# creates. Build the product image first, name it with --build-arg PRODUCT_IMAGE=<product image>, and
# rebuild this image whenever the product image changes. The build context is the repository root.
ARG PRODUCT_IMAGE
FROM ${PRODUCT_IMAGE} AS product

FROM mcr.microsoft.com/openjdk/jdk:25-azurelinux@sha256:c766e5ec413657b324d03f854e29b9c807f2967b6ed69fa67cd5adf75fc5c74b
WORKDIR /acceptance
COPY tests/acceptance/app-configuration/java/jars-lock.txt ./
RUN mkdir maven && cd maven \
 && while read -r _ jar; do \
      curl -fsS --retry 5 --create-dirs -o "$jar" "https://repo1.maven.org/maven2/$jar" || exit 1; \
    done < ../jars-lock.txt \
 && sha256sum --quiet --strict -c ../jars-lock.txt \
 && mkdir ../lib && find . -name '*.jar' -exec mv {} ../lib/ ';'
COPY tests/acceptance/app-configuration/java/AppConfigurationAcceptance.java ./
RUN javac -cp 'lib/*' -d classes AppConfigurationAcceptance.java
COPY --from=product /acceptance/product-root.pem /trust/product-root.pem
RUN keytool -importcert -noprompt -alias product -file /trust/product-root.pem -keystore /trust/product-root.p12 -storepass changeit
ENTRYPOINT ["java", "-Djavax.net.ssl.trustStore=/trust/product-root.p12", "-Djavax.net.ssl.trustStorePassword=changeit", "--enable-native-access=ALL-UNNAMED", "-cp", "/acceptance/classes:/acceptance/lib/*", "AppConfigurationAcceptance"]

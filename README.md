# Azure Double

**Double** is a locally runnable emulator for Azure Services that allows you to test Azure solutions hermetically. Its name references the concept of Test Doubles given its aim to allow developers to test their changes locally before deployment. It implements fakes for portions of the Azure control plane and data plane that are not already covered by existing emulators (e.g., Azurite) and has a single executable and management experience. With Azure Double you can develop locally, and deploy globally.

## Project status

Azure Double includes a focused local Graph API fake. It runs as a native Node.js process and keeps its initial tenant in process memory.

The Graph fake supports HTTP requests for:

- `GET /v1.0/me`
- `GET /v1.0/users`
- `GET /v1.0/users/{id}`
- `GET /v1.0/groups`
- `GET /v1.0/groups/{id}`
- `GET /v1.0/groups/{id}/members`
- `GET /v1.0/users/{id}/memberOf`

Other operations return a Graph-shaped `unsupportedOperation` error. This is the current coverage boundary, not a general Graph implementation.

## Run the Graph API fake

Prerequisites: Node.js 20 or later.

```text
npm start
```

The default listening address is `127.0.0.1:8080`. Configure the address with `--host` and `--port`. The process prints its listening URL when ready.

Example:

```text
npm start -- --port 8080
curl http://127.0.0.1:8080/v1.0/me
```

The fake uses an initial tenant named Example Tenant. It accepts a bearer-style authorization header but does not validate real credentials. It makes no outbound cloud calls.

## Test

```text
npm test
```

The behavior suite starts the shipped executable, sends real HTTP requests, and asserts the Graph collection and error responses.

## Contributing

Contributions to documentation and project discussions are welcome. Read the [contribution guide](CONTRIBUTING.md) before opening an issue or pull request.

This project follows the [Microsoft Open Source Code of Conduct](CODE_OF_CONDUCT.md).

## Support and security

See [support](SUPPORT.md) for questions and bug reports. Report security vulnerabilities privately using the instructions in [SECURITY.md](SECURITY.md), not through public issues.

## License

This project is licensed under the [MIT License](LICENSE.TXT).

## Trademarks

This project may contain trademarks or logos for projects, products, or services. Authorized use of Microsoft trademarks or logos is subject to and must follow [Microsoft's Trademark & Brand Guidelines](https://www.microsoft.com/legal/intellectualproperty/trademarks/usage/general). Use of Microsoft trademarks or logos in modified versions of this project must not cause confusion or imply Microsoft sponsorship. Any use of third-party trademarks or logos is subject to those third parties' policies.

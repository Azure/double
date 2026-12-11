#!/usr/bin/env node

const http = require("node:http");
const { GraphFake } = require("../src/graph-fake");

function parseArgs(argv) {
  const options = { host: "127.0.0.1", port: 8080 };
  for (let index = 0; index < argv.length; index += 1) {
    if (argv[index] === "--host") options.host = argv[index + 1];
    if (argv[index] === "--port") options.port = Number(argv[index + 1]);
  }
  return options;
}

if (process.argv.includes("--help")) {
  console.log("Usage: azure-double [--host 127.0.0.1] [--port 8080]");
  process.exit(0);
}

const options = parseArgs(process.argv.slice(2));
if (!Number.isInteger(options.port) || options.port < 0 || options.port > 65535) {
  console.error("Error: --port must be an integer from 0 through 65535.");
  process.exit(1);
}

const fake = new GraphFake();
const server = http.createServer((request, response) => {
  const url = new URL(request.url, `http://${options.host}`);
  const result = fake.handle(request.method, url.pathname);

  response.statusCode = result.status;
  response.setHeader("content-type", "application/json; charset=utf-8");
  response.setHeader("cache-control", "no-store");
  response.end(JSON.stringify(result.body));
});

server.listen(options.port, options.host, () => {
  const address = server.address();
  console.log(`Azure Double listening at http://${options.host}:${address.port}`);
});

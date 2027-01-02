// What the ported tests share: the storage account and the released clients that call it with its
// key. In a run against Azure Double, the account is created through Azure Resource Manager as an
// application does in Azure. A run against Azure gets the account that `cargo xtask` created.
import assert from "node:assert";
import * as http from "node:http";
import * as https from "node:https";
import { setTimeout } from "node:timers/promises";
import * as blob from "@azure/storage-blob";
import * as queue from "@azure/storage-queue";

// The synthetic tenant, application, and subscription that ../tenant.json seeds.
const TENANT = "11111111-1111-4111-8111-111111111111";
const CLIENT = "22222222-2222-4222-8222-222222222222";
const SECRET = "synthetic-client-secret";
const SUBSCRIPTION = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

// The key of the temporary Azure account that an Azure run tests, or undefined in a run against
// Azure Double.
const AZURE_KEY = process.env.STORAGE_AZURE_KEY;
export const ON_AZURE = AZURE_KEY !== undefined;

export const BLOB_ENDPOINT = endpoint("BLOB_ENDPOINT", "http://127.0.0.1:7407/azuriteacceptance", "blob");
export const QUEUE_ENDPOINT = endpoint("QUEUE_ENDPOINT", "http://127.0.0.1:7406/azuriteacceptance", "queue");
export const ACCOUNT = ON_AZURE ? new URL(BLOB_ENDPOINT).hostname.split(".")[0] : new URL(BLOB_ENDPOINT).pathname.slice(1);

function endpoint(setting, fallback, service) {
  const url = new URL(process.env[setting] ?? fallback);
  if (ON_AZURE) {
    const azure = new RegExp(`^https://[a-z0-9]{3,24}\\.${service}\\.core\\.windows\\.net/$`);
    assert.match(url.toString(), azure, `Use an Azure Storage URL in ${setting}.`);
    return url.origin;
  }
  assert.ok(url.protocol === "http:" && url.hostname === "127.0.0.1", `Use a loopback URL in ${setting}.`);
  return url.toString().replace(/\/$/, "");
}

export async function request(method, url, { token, json, form } = {}) {
  const headers = token ? { Authorization: `Bearer ${token}` } : {};
  let body;
  if (json) {
    headers["Content-Type"] = "application/json";
    body = JSON.stringify(json);
  } else if (form) {
    body = new URLSearchParams(form);
  }
  const response = await fetch(url, { method, headers, body, redirect: "error" });
  assert.ok(response.ok, `${method} ${new URL(url).pathname} answered ${response.status}.`);
  return response.json();
}

export async function provisionAccount(name) {
  const authority = process.env.AUTHORITY ?? "https://localhost:7402";
  const manager = process.env.RESOURCE_MANAGER ?? "https://localhost:7401";
  const { access_token: token } = await request("POST", `${authority}/${TENANT}/oauth2/v2.0/token`, {
    form: {
      grant_type: "client_credentials",
      client_id: CLIENT,
      client_secret: SECRET,
      scope: "https://management.azure.com/.default",
    },
  });
  const group = `${manager}/subscriptions/${SUBSCRIPTION}/resourcegroups/azurite-acceptance`;
  await request("PUT", `${group}?api-version=2024-11-01`, { token, json: { location: "westus" } });
  const account = `${group}/providers/Microsoft.Storage/storageAccounts/${name}`;
  const resource = await request("PUT", `${account}?api-version=2026-09-01`, {
    token,
    json: { sku: { name: "Standard_LRS" }, kind: "StorageV2", location: "westus" },
  });
  const { keys } = await request("POST", `${account}/listKeys?api-version=2026-09-01`, { token });
  return {
    resource,
    key: keys.find((key) => key.keyName === "key1").value,
    deleteAccount: async () => {
      const response = await fetch(`${account}?api-version=2026-09-01`, {
        method: "DELETE",
        headers: { Authorization: `Bearer ${token}` },
        redirect: "error",
      });
      assert.equal(response.status, 200);
    },
  };
}

let accountKey;
export function key() {
  accountKey ??= ON_AZURE ? Promise.resolve(AZURE_KEY) : provisionAccount(ACCOUNT).then(({ key }) => key);
  return accountKey;
}

// The pipeline options that Azurite's tests give each client. Each client gets its own, because the
// Queue client writes its default timeout into the options it is given.
const options = () => ({ retryOptions: { maxTries: 1 }, keepAliveOptions: { enable: false } });

export async function blobService({ name = ACCOUNT, secret, credential, library = blob } = {}) {
  // Every test creates the account first, so a test that expects a refusal runs against a
  // product that holds the account.
  const real = await key();
  credential ??= new library.StorageSharedKeyCredential(name, secret ?? real);
  return new library.BlobServiceClient(BLOB_ENDPOINT, library.newPipeline(credential, options()));
}

// The signature of each shared access signature this run made. Each is a credential.
export const signatures = [];

// The address of the container `containerClient`, or of its blob `blobName`, with a shared access
// signature that the released client `library` makes with the account key or `secret`. It works for an
// hour unless `values` says otherwise.
export async function sasUrl(containerClient, { permissions, secret, library = blob, ...values }) {
  const credential = new library.StorageSharedKeyCredential(ACCOUNT, secret ?? (await key()));
  const kind = values.blobName ? library.BlobSASPermissions : library.ContainerSASPermissions;
  const signature = library.generateBlobSASQueryParameters(
    {
      containerName: containerClient.containerName,
      expiresOn: new Date(Date.now() + 60 * 60 * 1000),
      permissions: kind.parse(permissions),
      ...values,
    },
    credential,
  );
  signatures.push(signature.signature);
  const target = values.blobName ? containerClient.getBlobClient(values.blobName) : containerClient;
  return `${target.url}?${signature}`;
}

// A client of the container that has no key, only the signature that `sasUrl` makes of `values`.
export async function signedContainer(containerClient, values) {
  const { library = blob } = values;
  const { search } = new URL(await sasUrl(containerClient, values));
  const pipeline = library.newPipeline(new library.AnonymousCredential(), options());
  return new library.ContainerClient(`${containerClient.url}${search}`, pipeline);
}

// The answer to a GET of `url` with no header of a Storage client.
export function get(url) {
  const { get } = url.startsWith("https:") ? https : http;
  return new Promise((resolve, reject) => {
    get(url, { agent: false }, (response) => {
      const chunks = [];
      response.on("data", (chunk) => chunks.push(chunk));
      response.on("error", reject);
      response.on("end", () =>
        resolve({ status: response.statusCode, headers: response.headers, body: Buffer.concat(chunks).toString() }));
    }).on("error", reject);
  });
}

export async function queueService({ name = ACCOUNT, secret, credential } = {}) {
  const real = await key();
  credential ??= new queue.StorageSharedKeyCredential(name, secret ?? real);
  return new queue.QueueServiceClient(QUEUE_ENDPOINT, queue.newPipeline(credential, options()));
}

// A new Azure account's host names and key take a while to work everywhere. Returns Azure's time of
// the first answer.
export async function waitForAccount() {
  const deadline = Date.now() + 5 * 60_000;
  for (;;) {
    try {
      const { date } = await (await blobService()).getAccountInfo();
      await (await queueService()).getProperties();
      return date;
    } catch (error) {
      // The client's error can name the account's host, which a run doesn't print.
      const answer = `status ${error.statusCode ?? 0} ${error.code ?? ""}`;
      if (Date.now() > deadline) throw new Error(`The new account didn't work in time: ${answer}`);
      console.error(`Waiting for the new account: ${answer}`);
      await setTimeout(5000);
    }
  }
}

// Bytes that look random and are the same in every run, so a run against Azure and a run against
// Azure Double send the same content. `length` is a multiple of 4.
export function bytes(length) {
  const content = Buffer.alloc(length);
  let state = 0x9e3779b9;
  for (let offset = 0; offset < length; offset += 4) {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    content.writeUInt32LE(state >>> 0, offset);
  }
  return content;
}

let counter = 0;
export function uniqueName(prefix) {
  counter += 1;
  return `${prefix}${Date.now()}${String(counter).padStart(5, "0")}`;
}

// Azurite's beforeEach and afterEach: a fresh container, deleted after the test.
export async function withContainer(test) {
  const service = await blobService();
  const containerClient = service.getContainerClient(uniqueName("container"));
  await containerClient.create();
  try {
    await test(containerClient, service);
  } finally {
    await containerClient.delete();
  }
}

export async function withQueue(test) {
  const service = await queueService();
  const queueClient = service.getQueueClient(uniqueName("queue"));
  await queueClient.create();
  try {
    await test(queueClient, service);
  } finally {
    await queueClient.delete();
  }
}

// The error the service answered with. A request that gets no answer has no status, so it
// fails the test instead of passing for a refusal.
export async function refusal(operation) {
  try {
    await operation();
  } catch (error) {
    assert.ok(error.statusCode >= 400, `The service answered no refusal: ${error.message}`);
    return error;
  }
  assert.fail("The service accepted the request.");
}

// The service refuses a request that has no Authorization header. The clients set `error.code` only
// from a response body, and the answer to a HEAD request has none.
export async function assertNoCredential(operation) {
  const error = await refusal(operation);
  assert.strictEqual(error.statusCode, 401);
  assert.strictEqual(error.response.headers.get("x-ms-error-code"), "NoAuthenticationInformation");
}

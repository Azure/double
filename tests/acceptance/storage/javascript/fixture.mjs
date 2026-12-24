// What the ported tests share: the storage account, created through Azure Resource Manager as an
// application does in Azure, and the released clients that call Azure Double with its key.
import assert from "node:assert";
import * as blob from "@azure/storage-blob";
import * as queue from "@azure/storage-queue";

// The synthetic tenant, application, and subscription that ../tenant.json seeds.
const TENANT = "11111111-1111-4111-8111-111111111111";
const CLIENT = "22222222-2222-4222-8222-222222222222";
const SECRET = "synthetic-client-secret";
const SUBSCRIPTION = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

export const BLOB_ENDPOINT = endpoint("BLOB_ENDPOINT", "http://127.0.0.1:7407/azuriteacceptance");
export const QUEUE_ENDPOINT = endpoint("QUEUE_ENDPOINT", "http://127.0.0.1:7406/azuriteacceptance");
export const ACCOUNT = new URL(BLOB_ENDPOINT).pathname.slice(1);

function endpoint(setting, fallback) {
  const url = new URL(process.env[setting] ?? fallback);
  assert.ok(url.protocol === "http:" && url.hostname === "127.0.0.1", `Use a loopback URL in ${setting}.`);
  return url.toString().replace(/\/$/, "");
}

async function request(method, url, { token, json, form } = {}) {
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

async function createAccountKey() {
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
  const account = `${group}/providers/Microsoft.Storage/storageAccounts/${ACCOUNT}`;
  await request("PUT", `${account}?api-version=2026-09-01`, {
    token,
    json: { sku: { name: "Standard_LRS" }, kind: "StorageV2", location: "westus" },
  });
  const { keys } = await request("POST", `${account}/listKeys?api-version=2026-09-01`, { token });
  return keys.find((key) => key.keyName === "key1").value;
}

let accountKey;
export function key() {
  accountKey ??= createAccountKey();
  return accountKey;
}

// The pipeline options that Azurite's tests give each client.
const OPTIONS = { retryOptions: { maxTries: 1 }, keepAliveOptions: { enable: false } };

export async function blobService({ name = ACCOUNT, secret, credential } = {}) {
  // Every test creates the account first, so a test that expects a refusal runs against a
  // product that holds the account.
  const real = await key();
  credential ??= new blob.StorageSharedKeyCredential(name, secret ?? real);
  return new blob.BlobServiceClient(BLOB_ENDPOINT, blob.newPipeline(credential, OPTIONS));
}

export async function queueService({ name = ACCOUNT, secret, credential } = {}) {
  const real = await key();
  credential ??= new queue.StorageSharedKeyCredential(name, secret ?? real);
  return new queue.QueueServiceClient(QUEUE_ENDPOINT, queue.newPipeline(credential, OPTIONS));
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

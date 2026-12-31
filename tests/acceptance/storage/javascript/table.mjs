import assert from "node:assert/strict";
import { AzureNamedKeyCredential, TableClient, TableServiceClient } from "@azure/data-tables";
import { takeResponses } from "./exchanges.mjs";
import { provisionAccount, refusal, request, uniqueName } from "./fixture.mjs";

const TABLE = "Orchard";
const GREEN = { partitionKey: "north", rowKey: "pear", label: "Green", active: true };
const RED = { ...GREEN, label: "Red", active: false };

async function account(name = uniqueName("table")) {
  const { resource, key, deleteAccount } = await provisionAccount(name);
  const origin = new URL(process.env.TABLE_ORIGIN);
  assert.equal(origin.protocol, "https:");
  assert.equal(origin.hostname, "localhost");
  assert.equal(typeof resource.properties.primaryEndpoints.table, "string");
  const endpoint = new URL(resource.properties.primaryEndpoints.table);
  assert.equal(endpoint.origin, origin.origin);
  assert.equal(endpoint.pathname.replace(/\/$/, ""), `/${name}`);
  assert.equal(endpoint.search + endpoint.hash, "");
  const credential = new AzureNamedKeyCredential(name, key);
  return {
    key,
    deleteAccount,
    service: new TableServiceClient(endpoint.href, credential),
    entity: (secret = key) => new TableClient(endpoint.href, TABLE, new AzureNamedKeyCredential(name, secret)),
  };
}

async function expectStatus(method, status, action) {
  takeResponses();
  const result = await action();
  assert.deepEqual(takeResponses().map((line) => line.split(" ").slice(0, 2).join(" ")), [`${method} ${status}`]);
  return result;
}

async function tables(service) {
  return expectStatus("GET", 200, async () => {
    const names = [];
    for await (const table of service.listTables()) names.push(table.name);
    return names;
  });
}

async function orchard(storage) {
  storage ??= await account();
  await expectStatus("POST", 201, () => storage.service.createTable(TABLE));
  return storage.entity();
}

function insert(client, input = GREEN) {
  return expectStatus("POST", 204, () => client.createEntity(input));
}

async function read(client, input = GREEN) {
  const { partitionKey, rowKey, label, active, etag, timestamp } =
    await expectStatus("GET", 200, () => client.getEntity(input.partitionKey, input.rowKey));
  assert.deepEqual({ partitionKey, rowKey, label, active }, input);
  assert.ok(typeof etag === "string" && etag.length > 0);
  return { etag, timestamp };
}

async function expectRefusal(status, code, operation) {
  const error = await refusal(operation);
  assert.equal(error.statusCode, status);
  const body = error.response?.parsedBody;
  const headers = error.response?.headers;
  assert.ok([body?.odataError?.code, body?.["odata.error"]?.code, body?.error?.code,
    headers?.get("x-ms-error-code"), error.code].includes(code), `Expected the service code ${code}.`);
}

export const tests = {
  "table-endpoint-from-local-arm": async () => {
    const { service } = await account("tableorchard");
    assert.deepEqual(await tables(service), []);
  },

  "table-create-list-delete": async () => {
    const { service } = await account();
    await expectStatus("POST", 201, () => service.createTable(TABLE));
    assert.deepEqual(await tables(service), [TABLE]);
    await expectStatus("DELETE", 204, () => service.deleteTable(TABLE));
    assert.deepEqual(await tables(service), []);
    for (let index = 0; index < 1000; index += 1) await service.createTable(`Table${index}`);
    assert.equal((await tables(service)).length, 1000);
    await service.createTable("Overflow");
    await expectRefusal(501, "NotImplemented", async () => {
      for await (const unused of service.listTables()) assert.fail(`Unexpected table: ${unused.name}`);
    });
    await service.deleteTable("Overflow");
    assert.equal((await tables(service)).length, 1000);
  },

  "reserved-table-name-refused": async () => {
    const { service } = await account();
    await expectRefusal(400, "InvalidInput", () => service.createTable("TaBlEs"));
    assert.deepEqual(await tables(service), []);
  },

  "entity-insert-read-delete": async () => {
    const client = await orchard();
    const input = { ...GREEN, partitionKey: "north',RowKey='east", rowKey: "grower's pear" };
    await insert(client, input);
    const { etag } = await read(client, input);
    await expectStatus("DELETE", 204, () => client.deleteEntity(input.partitionKey, input.rowKey, { etag }));
    await expectRefusal(404, "EntityNotFound", () => client.getEntity(input.partitionKey, input.rowKey));
    await insert(client, input);
    await expectStatus("DELETE", 204, () => client.deleteEntity(input.partitionKey, input.rowKey));
    await expectRefusal(404, "EntityNotFound", () => client.getEntity(input.partitionKey, input.rowKey));
  },

  "unsupported-entity-type-refused": async () => {
    const client = await orchard();
    await expectRefusal(501, "NotImplemented", () => client.createEntity({ ...GREEN, label: 9007199254740993n }));
    await expectRefusal(404, "EntityNotFound", () => client.getEntity(GREEN.partitionKey, GREEN.rowKey));
    for (const key of ["bad/key", "bad\\key", "bad#key", "bad?key", "bad\u0001key", "bad\u0080key", "x".repeat(1025)]) {
      for (const field of ["partitionKey", "rowKey"]) {
        const input = { ...GREEN, [field]: key };
        await expectRefusal(400, "InvalidInput", () => client.createEntity(input));
        await expectRefusal(404, "EntityNotFound", () => client.getEntity(input.partitionKey, input.rowKey));
      }
    }
    await insert(client);
    await read(client);
    const limit = { ...GREEN, partitionKey: "x".repeat(1024), rowKey: "limit" };
    await insert(client, limit);
    await read(client, limit);
  },

  "entity-limits-enforced": async () => {
    const client = await orchard();
    // U+1F350 takes two UTF-16 code units.
    const pears = "\u{1f350}".repeat(16_384);
    const properties = (count) => Object.fromEntries(Array.from({ length: count }, (_, index) => [`p${index}`, "Fruit"]));
    const accepted = [
      { rowKey: "longest", label: "x".repeat(32_768) },
      { rowKey: "paired", label: pears },
      { rowKey: "widest", ...properties(252) },
    ];
    for (const fields of accepted) {
      const input = { partitionKey: "north", ...fields };
      await insert(client, input);
      const entity = await expectStatus("GET", 200, () => client.getEntity(input.partitionKey, input.rowKey));
      for (const [name, value] of Object.entries(input)) assert.equal(entity[name], value);
    }
    const refused = [
      ["PropertyValueTooLarge", { rowKey: "long", label: "x".repeat(32_769) }],
      ["PropertyValueTooLarge", { rowKey: "overpaired", label: `${pears}x` }],
      ["TooManyProperties", { rowKey: "wide", ...properties(253) }],
    ];
    for (const [code, fields] of refused) {
      await expectRefusal(400, code, () => client.createEntity({ partitionKey: "north", ...fields }));
      await expectRefusal(404, "EntityNotFound", () => client.getEntity("north", fields.rowKey));
    }
  },

  "duplicate-entity-preserves-original": async () => {
    const client = await orchard();
    await insert(client);
    const { etag } = await read(client);
    await expectRefusal(409, "EntityAlreadyExists", () => client.createEntity(RED));
    assert.equal((await read(client)).etag, etag);
  },

  "stale-etag-preserves-entity": async () => {
    const client = await orchard();
    await insert(client);
    const current = await read(client);
    const other = { ...GREEN, rowKey: "apple" };
    const clock = "http://127.0.0.1:7400/api/management/time";
    assert.equal(typeof current.timestamp, "string");
    const instant = new Date(Date.parse(current.timestamp) + 1000).toISOString();
    await request("PUT", clock, { json: { instant } });
    try {
      await insert(client, other);
      const stale = await read(client, other);
      assert.equal(typeof stale.timestamp, "string");
      assert.notEqual(stale.timestamp, current.timestamp);
      assert.notEqual(stale.etag, current.etag);
      await expectRefusal(412, "UpdateConditionNotSatisfied",
        () => client.deleteEntity(GREEN.partitionKey, GREEN.rowKey, { etag: stale.etag }));
      assert.equal((await read(client)).etag, current.etag);
    } finally {
      await request("POST", `${clock}/synchronize`, { json: {} });
    }
  },

  "table-and-entity-account-isolation": async () => {
    let orchardAccount = await account("tableorchard");
    const meadowAccount = await account("tablemeadow");
    const first = await orchard(orchardAccount);
    const second = await orchard(meadowAccount);
    try {
      await insert(first);
      await insert(second, RED);
      await read(first);
      await read(second, RED);
      const repeated = await account("tableorchard");
      assert.equal(repeated.key, orchardAccount.key);
      await read(first);
      await orchardAccount.deleteAccount();
      await expectRefusal(403, "AuthenticationFailed", () => first.getEntity(GREEN.partitionKey, GREEN.rowKey));
      const replacement = await account("tableorchard");
      assert.notEqual(replacement.key, orchardAccount.key);
      orchardAccount = replacement;
      assert.deepEqual(await tables(replacement.service), []);
      await expectRefusal(403, "AuthenticationFailed", () => first.getEntity(GREEN.partitionKey, GREEN.rowKey));
      await read(second, RED);
      await insert(await orchard(replacement));
      await read(replacement.entity());
    } finally {
      await orchardAccount.service.deleteTable(TABLE);
      await meadowAccount.service.deleteTable(TABLE);
    }
  },

  "wrong-account-key-refused": async () => {
    const first = await account("tableorchard");
    const second = await account("tablemeadow");
    const client = await orchard(second);
    await insert(client, RED);
    await read(client, RED);
    await expectRefusal(403, "AuthenticationFailed",
      () => second.entity(first.key).getEntity(RED.partitionKey, RED.rowKey));
  },
};

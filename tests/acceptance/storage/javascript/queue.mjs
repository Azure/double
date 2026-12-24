// Ported from Azurite's Queue Storage tests (https://github.com/Azure/Azurite, commit
// b84d407df0df5901a4ab8cb2141db6bbde408d8d), Copyright (c) Microsoft Corporation, MIT license in
// LICENSE beside this file. Each group names its Azurite file, and pack.json links each test's line.
import assert from "node:assert";
import { setTimeout } from "node:timers/promises";
import { AnonymousCredential } from "@azure/storage-queue";
import { assertNoCredential, queueService, refusal, uniqueName, withQueue } from "./fixture.mjs";

const sameRequestId = (result) =>
  assert.equal(result._response.request.headers.get("x-ms-client-request-id"), result.clientRequestId);

// An Azurite test of queue/queueAuthentication.test.ts that expects the request to be refused.
async function assertQueueRefused(options) {
  const service = await queueService(options);
  const queueClient = service.getQueueClient(uniqueName("queue-with-dash"));
  const error = await refusal(() => queueClient.create());
  assert.strictEqual(error.statusCode, 403);
}

// The properties that Azurite's message tests expect of each answer.
const present = (result, ...names) => names.forEach((name) => assert.ok(result[name], `The answer has no ${name}.`));
const ANSWER = ["date", "requestId", "version"];
const SENT = [...ANSWER, "expiresOn", "insertedOn", "messageId", "popReceipt", "nextVisibleOn"];

async function send(queueClient, text, options) {
  const sent = await queueClient.sendMessage(text, options);
  present(sent, ...SENT);
  return sent;
}

// One peeked or received message is the sent one.
function sameMessage(item, sent, text, dequeueCount) {
  assert.deepStrictEqual(item.messageText, text);
  assert.deepStrictEqual(item.dequeueCount, dequeueCount);
  assert.deepStrictEqual(item.messageId, sent.messageId);
  assert.deepStrictEqual(item.insertedOn, sent.insertedOn);
  assert.deepStrictEqual(item.expiresOn, sent.expiresOn);
}

// Azurite's send, peek and receive of one message.
const roundTrip = (text) =>
  withQueue(async (queueClient) => {
    const sent = await send(queueClient, text, { messageTimeToLive: 40, visibilityTimeout: 0 });
    const peeked = await queueClient.peekMessages({ numberOfMessages: 2 });
    present(peeked, ...ANSWER);
    assert.deepStrictEqual(peeked.peekedMessageItems.length, 1);
    sameMessage(peeked.peekedMessageItems[0], sent, text, 0);
    const received = await queueClient.receiveMessages({ visibilityTimeout: 10, numberOfMessages: 2 });
    present(received, ...ANSWER);
    assert.deepStrictEqual(received.receivedMessageItems.length, 1);
    sameMessage(received.receivedMessageItems[0], sent, text, 1);
    present(received.receivedMessageItems[0], "popReceipt", "nextVisibleOn");
  });

const SPECIAL_MESSAGE = "!@#$%^&*()_+`-=[]|};'\":,./?><`~漢字㒈保ᨍ揫^p[뷁)׷񬓔7񈺝l鮍򧽶ͺ簣ڞ츊䈗㝯綞߫⯹?ÎᦡC왶żsmt㖩닡򈸱𕩣ОլFZ򃀮9tC榅ٻ컦驿Ϳ[𱿛봻烌󱰷򙥱Ռ򽒏򘤰δŊϜ췮㐦9ͽƙp퐂ʩ由巩KFÓ֮򨾭⨿󊻅aBm󶴂旨Ϣ񓙠򻐪񇧱򆋸ջ֨ipn򒷐ꝷՆ򆊙斡賆𒚑m˞𻆕󛿓򐞺Ӯ򡗺򴜍<񐸩԰Bu)򁉂񖨞á<џɏ嗂�⨣1PJ㬵┡ḸI򰱂ˮaࢸ۳i灛ȯɨb𹺪򕕱뿶uٔ䎴񷯆Φ륽󬃨س_NƵ¦\u00E9";

export const tests = {
  // queue/apis/messages.test.ts
  "queue-message-lifecycle-defaults": () =>
    withQueue(async (queueClient) => {
      const content = "Hello World";
      const sent = await send(queueClient, content);
      await queueClient.sendMessage(content);
      const peeked = await queueClient.peekMessages();
      present(peeked, ...ANSWER);
      assert.deepStrictEqual(peeked.peekedMessageItems.length, 1);
      assert.deepStrictEqual(peeked.peekedMessageItems[0].messageText, content);
      assert.deepStrictEqual(peeked.peekedMessageItems[0].messageId, sent.messageId);
      const received = await queueClient.receiveMessages();
      present(received, ...ANSWER);
      assert.deepStrictEqual(received.receivedMessageItems.length, 1);
      present(received.receivedMessageItems[0], "popReceipt");
      assert.deepStrictEqual(received.receivedMessageItems[0].messageText, content);
      assert.deepStrictEqual(received.receivedMessageItems[0].messageId, sent.messageId);
      sameRequestId(received);
      const cleared = await queueClient.clearMessages();
      present(cleared, ...ANSWER);
      sameRequestId(cleared);
      const after = await queueClient.peekMessages();
      present(after, "date");
      assert.deepStrictEqual(after.peekedMessageItems.length, 0);
    }),

  "queue-message-empty-text": () => roundTrip(""),

  "queue-message-special-characters": () => roundTrip(SPECIAL_MESSAGE),

  "queue-message-64-kib": () => roundTrip("a".repeat(64 * 1024)),

  "queue-message-invalid-requests-refused": () =>
    withQueue(async (queueClient) => {
      const content = "Hello World";
      const sent = await send(queueClient, content, { messageTimeToLive: 40 });
      await refusal(() => queueClient.sendMessage(content, { messageTimeToLive: 30, visibilityTimeout: 30 }));
      await refusal(() => queueClient.peekMessages({ numberOfMessages: 100 }));
      const peeked = await queueClient.peekMessages({ numberOfMessages: 2 });
      present(peeked, ...ANSWER);
      assert.deepStrictEqual(peeked.peekedMessageItems.length, 1);
      sameMessage(peeked.peekedMessageItems[0], sent, content, 0);
      // The visibility timeout of a receive can be longer than the message's time to live.
      await queueClient.receiveMessages({ visibilityTimeout: 40, numberOfMessages: 2 });
    }),

  "queue-message-expired-refused": () =>
    withQueue(async (queueClient) => {
      const sent = await send(queueClient, "Hello World", { messageTimeToLive: 8, visibilityTimeout: 1 });
      await setTimeout(1000);
      let peeked = await queueClient.peekMessages({ numberOfMessages: 2 });
      present(peeked, ...ANSWER);
      assert.deepStrictEqual(peeked.peekedMessageItems.length, 1);
      const received = await queueClient.receiveMessages({ visibilityTimeout: 1, numberOfMessages: 1 });
      present(received, ...ANSWER);
      assert.deepStrictEqual(received.receivedMessageItems.length, 1);
      const [{ messageId, popReceipt }] = received.receivedMessageItems;
      const updated = await queueClient.updateMessage(messageId, popReceipt, "", 1);
      present(updated, ...ANSWER, "nextVisibleOn", "popReceipt");
      const deadline = sent.expiresOn.getTime() + 5000;
      for (;;) {
        peeked = await queueClient.peekMessages({ numberOfMessages: 2 });
        present(peeked, ...ANSWER);
        if (peeked.peekedMessageItems.length === 0) break;
        assert.ok(Date.now() < deadline, "The message didn't expire.");
        await setTimeout(200);
      }
      const after = await queueClient.receiveMessages({ visibilityTimeout: 10, numberOfMessages: 2 });
      present(after, ...ANSWER);
      assert.deepStrictEqual(after.receivedMessageItems.length, 0);
      await refusal(() => queueClient.updateMessage(messageId, popReceipt, "", 1));
      await refusal(() => queueClient.deleteMessage(messageId, popReceipt));
    }),

  // queue/apis/messageid.test.ts
  "queue-delete-message-wrong-receipt": () =>
    withQueue(async (queueClient) => {
      const sent = await queueClient.sendMessage("Hello World");
      await refusal(() => queueClient.deleteMessage(sent.messageId, "invalid"));
    }),

  // queue/apis/queue.test.ts
  "queue-create-with-metadata": () =>
    withQueue(async (queueClient, service) => {
      const other = service.getQueueClient(uniqueName("queue"));
      const metadata = { key: "value" };
      await other.create({ metadata });
      const result = await other.getProperties();
      assert.deepEqual(result.metadata, metadata);
    }),

  "queue-missing-properties": () =>
    withQueue(async (queueClient, service) => {
      const missing = service.getQueueClient(uniqueName("queue2"));
      const error = await refusal(() => missing.getProperties());
      assert.deepEqual(error.statusCode, 404);
      assert.ok(error.response.bodyAsText.includes("QueueNotFound"));
    }),

  "queue-set-metadata": () =>
    withQueue(async (queueClient) => {
      const metadata = { key0: "val0", keya: "vala", keyb: "valb" };
      sameRequestId(await queueClient.setMetadata(metadata));
      const result = await queueClient.getProperties();
      assert.deepEqual(result.metadata, metadata);
      sameRequestId(result);
    }),

  // queue/queueAuthentication.test.ts
  "queue-wrong-account-key-refused": () => assertQueueRefused({ secret: "invalidkey" }),

  "queue-wrong-account-name-refused": () => assertQueueRefused({ name: "invalid" }),

  "queue-anonymous-refused": () =>
    withQueue(async (queueClient) => {
      const service = await queueService({ credential: new AnonymousCredential() });
      const queue = service.getQueueClient(queueClient.name);
      await assertNoCredential(() => service.getQueueClient(uniqueName("queue-with-dash")).create());
      await assertNoCredential(() => queue.getProperties());
      await assertNoCredential(() => queue.sendMessage("Hello World"));
      await assertNoCredential(() => queue.peekMessages());
    }),

  "queue-shared-key-accepted": async () => {
    const service = await queueService();
    const queueClient = service.getQueueClient(uniqueName("queue-with-dash"));
    await queueClient.create();
    await queueClient.delete();
  },
};

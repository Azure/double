"""Released-client acceptance tests for Service Bus, through `azure-servicebus` for Python.

`run.py --results <path>` runs each case's named test in its own process. `run.py --test <name>`
runs one test. The acceptance check resolves the host name of the run's namespace. The client
connects over TLS and trusts only the product's root.
"""

import sys

from azure.servicebus import ServiceBusClient, ServiceBusMessage, ServiceBusSubQueue
from azure.servicebus.exceptions import MessageNotFoundError, ServiceBusAuthenticationError, ServiceBusError

from messaging_namespace import check, main, with_wrong_key


def queue(namespace, name):
    namespace.request("PUT", f"/queues/{name}", {"properties": {}})
    return name


def connect(connection_string, root):
    return ServiceBusClient.from_connection_string(connection_string, connection_verify=root, retry_total=0)


def bodies(messages):
    return [b"".join(message.body).decode() for message in messages]


def test_send_and_settle(namespace, root):
    work = queue(namespace, "work")
    with connect(namespace.connection_string(), root) as client:
        with client.get_queue_sender(work) as sender:
            sender.send_messages(ServiceBusMessage("keep", message_id="1"))
            sender.send_messages(ServiceBusMessage("refuse", message_id="2"))
        with client.get_queue_receiver(work, max_wait_time=5) as receiver:
            first = receiver.receive_messages(max_message_count=1)
            check(bodies(first) == ["keep"], f"the first message is {bodies(first)}")
            receiver.abandon_message(first[0])
            again = receiver.receive_messages(max_message_count=1)
            check(bodies(again) == ["keep"] and again[0].delivery_count == 1, f"after the abandon: {again}")
            receiver.complete_message(again[0])
            second = receiver.receive_messages(max_message_count=1)
            check(bodies(second) == ["refuse"], f"the second message is {bodies(second)}")
            receiver.dead_letter_message(second[0], reason="Refused", error_description="By the test")
            check(receiver.receive_messages(max_message_count=1) == [], "the queue isn't empty")
        with client.get_queue_receiver(work, sub_queue=ServiceBusSubQueue.DEAD_LETTER,
                                       max_wait_time=5) as receiver:
            dead = receiver.receive_messages(max_message_count=2)
            check(bodies(dead) == ["refuse"], f"the dead-letter queue holds {bodies(dead)}")
            check(dead[0].dead_letter_reason == "Refused", f"reason {dead[0].dead_letter_reason}")
            receiver.complete_message(dead[0])


def test_topic(namespace, root):
    namespace.request("PUT", "/topics/news", {"properties": {}})
    namespace.request("PUT", "/topics/news/subscriptions/readers", {"properties": {}})
    with connect(namespace.connection_string(), root) as client:
        with client.get_topic_sender("news") as sender:
            sender.send_messages(ServiceBusMessage("published"))
        with client.get_subscription_receiver("news", "readers", max_wait_time=5) as receiver:
            received = receiver.receive_messages(max_message_count=2)
            check(bodies(received) == ["published"], f"the subscription holds {bodies(received)}")
            receiver.complete_message(received[0])


def refused(connection_string, name, root):
    try:
        with connect(connection_string, root) as client, client.get_queue_sender(name) as sender:
            sender.send_messages(ServiceBusMessage("refused"))
    except ServiceBusAuthenticationError:
        return
    raise AssertionError("the send succeeded")


def test_wrong_key(namespace, root):
    locked = queue(namespace, "locked")
    refused(with_wrong_key(namespace.connection_string()), locked, root)


def test_missing_queue(namespace, root):
    refused(namespace.connection_string(), "absent", root)


# A sequence number that a new queue hasn't assigned.
UNKNOWN = 987654321


def raises(error_type, condition, status, call, *arguments):
    """Checks the error of a `$management` request, whose text names the reply's condition and status."""
    try:
        call(*arguments)
    except ServiceBusError as error:
        expected = f"Error condition: {condition}. Status Code: {status}."
        check(type(error) is error_type and expected in str(error), f"{type(error).__name__}: {error}")
        return
    raise AssertionError(f"{call.__name__} succeeded")


def test_missing_deferred(namespace, root):
    name = queue(namespace, "deferred")
    with connect(namespace.connection_string(), root) as client, client.get_queue_receiver(name) as receiver:
        raises(MessageNotFoundError, "com.microsoft:message-not-found", 500,
               receiver.receive_deferred_messages, UNKNOWN)


def test_missing_scheduled(namespace, root):
    name = queue(namespace, "scheduled")
    with connect(namespace.connection_string(), root) as client, client.get_queue_sender(name) as sender:
        raises(MessageNotFoundError, "com.microsoft:message-not-found", 500,
               sender.cancel_scheduled_messages, UNKNOWN)
        raises(ServiceBusError, "amqp:not-allowed", 400, sender.cancel_scheduled_messages, UNKNOWN)


if __name__ == "__main__":
    tests = {name: test for name, test in globals().items() if name.startswith("test_")}
    sys.exit(main(__file__, tests, "Microsoft.ServiceBus", "sbacceptance", "2026-01-01"))

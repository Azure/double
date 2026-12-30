"""Released-client acceptance tests for Event Hubs, through `azure-eventhub` for Python.

`run.py --results <path>` runs each case's named test in its own process. `run.py --test <name>`
runs one test. The acceptance check resolves the host name of the run's namespace. The client
connects over TLS and trusts only the product's root.
"""

import functools
import sys
import threading

from azure.eventhub import EventData, EventHubConsumerClient, EventHubProducerClient, TransportType
from azure.eventhub._transport import _pyamqp_transport
from azure.eventhub.exceptions import AuthenticationError, ConnectError, EventDataSendError

from messaging_namespace import check, main, with_wrong_key


def event_hub(namespace, name):
    namespace.request("PUT", f"/eventhubs/{name}",
                      {"properties": {"partitionCount": 1, "messageRetentionInDays": 1}})
    return name


def producer(connection_string, hub, root):
    return EventHubProducerClient.from_connection_string(
        connection_string, eventhub_name=hub, connection_verify=root,
        transport_type=TransportType.Amqp, retry_total=0)


def read_events(connection_string, hub, root, count, on_read=lambda: None):
    """Reads `count` events from the start of partition 0, each as its body and sequence number.

    `on_read` runs as each event arrives, while the receiver is open.
    """
    read, errors, done = [], [], threading.Event()
    consumer = EventHubConsumerClient.from_connection_string(
        connection_string, "$Default", eventhub_name=hub, connection_verify=root,
        transport_type=TransportType.Amqp, retry_total=0)

    def on_event(_, event):
        read.append((event.body_as_str(), event.sequence_number))
        on_read()
        if len(read) == count:
            done.set()

    def on_error(_, error):
        errors.append(error)
        done.set()

    receiving = threading.Thread(
        target=consumer.receive, args=(on_event,), daemon=True,
        kwargs={"on_error": on_error, "partition_id": "0", "starting_position": "-1"})
    receiving.start()
    done.wait(30)
    consumer.close()
    receiving.join(10)
    check(not errors, f"the consumer reported {errors!r}")
    return read


def test_send_and_read(namespace, root):
    hub, connection_string = event_hub(namespace, "events"), namespace.connection_string()
    with producer(connection_string, hub, root) as client:
        client.send_batch([EventData("first"), EventData("second")], partition_id="0")
        client.send_batch([EventData("third")], partition_id="0")
    read = read_events(connection_string, hub, root, 3)
    check(read == [("first", 0), ("second", 1), ("third", 2)], f"events differ: {read}")


def test_event_over_receiver_limit(namespace, root):
    hub, connection_string = event_hub(namespace, "limited"), namespace.connection_string()
    bodies = ["a" * 10, "b" * 5000, "c" * 20]
    with producer(connection_string, hub, root) as client:
        client.send_batch([EventData(body) for body in bodies], partition_id="0")
    # No public option sets the limit that a receiver states, so the client's own AMQP receiver
    # gets it. The limit is read back from the link that the receiver opened.
    receivers, create = [], _pyamqp_transport.ReceiveClient

    @functools.wraps(create)
    def limited(*args, **kwargs):
        receivers.append(create(*args, max_message_size=1000, **kwargs))
        return receivers[-1]

    limits = []
    _pyamqp_transport.ReceiveClient = limited
    read = read_events(connection_string, hub, root, 3,
                       lambda: limits.append(receivers[-1]._link.max_message_size))
    check(read == [(body, index) for index, body in enumerate(bodies)],
          f"the lengths differ: {[(len(body), index) for body, index in read]}")
    check(limits == [1000] * 3, f"the receiver stated the limits {limits}")


def refused(connection_string, hub, root):
    try:
        with producer(connection_string, hub, root) as client:
            client.send_batch([EventData("refused")])
    except AuthenticationError as error:
        check("CBS Token authentication failed" in str(error), f"another error: {error}")
        return
    raise AssertionError("the send succeeded")


def test_wrong_key(namespace, root):
    hub = event_hub(namespace, "locked")
    refused(with_wrong_key(namespace.connection_string()), hub, root)


def test_missing_event_hub(namespace, root):
    refused(namespace.connection_string(), "absent", root)


def test_refused_event(namespace, root):
    hub, connection_string = event_hub(namespace, "strict"), namespace.connection_string()
    event = EventData("refused")
    # Azure Double refuses an annotation that no receiver would get.
    event.raw_amqp_message.annotations = {"x-custom": "1"}
    with producer(connection_string, hub, root) as client:
        try:
            client.send_batch([event], partition_id="0")
        except EventDataSendError as error:
            check("the message annotation x-custom" in str(error), f"another error: {error}")
        else:
            raise AssertionError("the send succeeded")
        client.send_batch([EventData("taken")], partition_id="0")
        properties = client.get_partition_properties("0")
        check(properties["last_enqueued_sequence_number"] == 0, f"the partition holds {properties}")


def test_closed_connection(namespace, root):
    hub, connection_string = event_hub(namespace, "closed"), namespace.connection_string()
    with producer(connection_string, hub, root) as client:
        client.send_batch([EventData("first")], partition_id="0")
        # No public method of the client makes a service close the connection with an error, so the
        # client's own connection opens a second time, which AMQP doesn't allow.
        client._producers["0"]._handler._connection._outgoing_open()
        try:
            client.send_batch([EventData("second")], partition_id="0")
        except ConnectError as error:
            check("The connection is already open." in str(error), f"another error: {error}")
            return
        raise AssertionError("the send succeeded")


if __name__ == "__main__":
    tests = {name: test for name, test in globals().items() if name.startswith("test_")}
    sys.exit(main(__file__, tests, "Microsoft.EventHub", "ehacceptance", "2026-01-01"))

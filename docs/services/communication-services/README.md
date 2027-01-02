# Azure Communication Services

Test applications that send email with [Azure Communication Services](https://learn.microsoft.com/en-us/azure/communication-services/concepts/email/email-overview) locally. Create a resource through the management API, send with the released client and an access key or a [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) token, and read each message in Azure Double's [mailbox](../../mail.md). No message leaves your machine.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Start the listener, create a resource, and connect the released client. |
| [Seed test data](seed.md) | Create a resource, send a message, and read it in the mailbox. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Sending | A send is accepted, and its operation succeeds.<br>An operation's status reads back by its ID. | [`test_email_send_and_poll_access_key.cs`](../../../tests/acceptance/communication-services/Program.cs#L93)<br>[`test_email_get_send_result_by_id.cs`](../../../tests/acceptance/communication-services/Program.cs#L120)<br>[`test_email_offline_send.cs`](../../../tests/acceptance/communication-services/Program.cs#L317) | [⚠️](differences.md#operation-status) |
| Delivery | Each recipient's inbox gets a copy of the message.<br>A Bcc recipient is hidden from the others.<br>Reply-to addresses, headers, and attachments are kept. | [`test_email_inbox_delivery.cs`](../../../tests/acceptance/communication-services/Program.cs#L141)<br>[`test_email_multiple_recipients_bcc_hidden.cs`](../../../tests/acceptance/communication-services/Program.cs#L155)<br>[`test_email_reply_to_headers_attachment.cs`](../../../tests/acceptance/communication-services/Program.cs#L190) | [⚠️](differences.md#message-settings) |
| Repeated sends | Two sends with one operation ID deliver one copy. | [`test_email_same_operation_id_single_delivery.cs`](../../../tests/acceptance/communication-services/Program.cs#L300) | [⚠️](differences.md#repeated-operation-id) |
| Microsoft Entra sign-in | A granted application sends with a token.<br>Without a grant, the send fails and delivers nothing. | [`test_email_send_entra_token_credential.cs`](../../../tests/acceptance/communication-services/Program.cs#L215) | [⚠️](differences.md#permissions) |
| Refused sends | A wrong access key fails and delivers nothing.<br>The client refuses a message without a recipient. | [`test_email_wrong_access_key_refused.cs`](../../../tests/acceptance/communication-services/Program.cs#L254)<br>[`test_email_no_recipient_refused_by_client.cs`](../../../tests/acceptance/communication-services/Program.cs#L279) | [⚠️](differences.md#refused-requests) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of the email API does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |

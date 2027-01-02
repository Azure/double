//! The provider's routes: six Resource Manager operations, and the data-plane operations of custom
//! topics and namespaces on the Event Grid listener.
//!
//! Azure gives each topic and namespace its own host name. Azure Double serves them all on one
//! origin, so the endpoint of a custom topic names the topic in its query, and the host name of a
//! namespace has the namespace's path after it.

use azure_double_provider::routes;

routes! {
    /// A Resource Manager request for `Microsoft.EventGrid`.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum ResourceRoute<'r> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventGrid/topics/{topicName}", operation = "Topics_CreateOrUpdate")]
        PutTopic { subscriptionId, resourceGroupName, topicName } = "topic-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventGrid/topics/{topicName}", operation = "Topics_Get")]
        GetTopic { subscriptionId, resourceGroupName, topicName } = "topic-get",
        #[route(POST, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventGrid/topics/{topicName}/listKeys", operation = "Topics_ListSharedAccessKeys")]
        ListKeys { subscriptionId, resourceGroupName, topicName } = "topic-keys",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventGrid/namespaces/{namespaceName}", operation = "Namespaces_CreateOrUpdate")]
        PutNamespace { subscriptionId, resourceGroupName, namespaceName } = "namespace-put",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventGrid/namespaces/{namespaceName}/topics/{topicName}", operation = "NamespaceTopics_CreateOrUpdate")]
        PutNamespaceTopic { subscriptionId, resourceGroupName, namespaceName, topicName } = "namespace-topic-put",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventGrid/namespaces/{namespaceName}/topics/{topicName}/eventSubscriptions/{eventSubscriptionName}", operation = "NamespaceTopicEventSubscriptions_CreateOrUpdate")]
        PutSubscription { subscriptionId, resourceGroupName, namespaceName, topicName, eventSubscriptionName } = "namespace-topic-subscription-put",
    }
}

impl ResourceRoute<'_> {
    /// The Azure action that the request needs.
    pub(crate) fn action(self) -> &'static str {
        match self {
            Self::PutTopic { .. } => "Microsoft.EventGrid/topics/write",
            Self::GetTopic { .. } => "Microsoft.EventGrid/topics/read",
            Self::ListKeys { .. } => "Microsoft.EventGrid/topics/listKeys/action",
            Self::PutNamespace { .. } => "Microsoft.EventGrid/namespaces/write",
            Self::PutNamespaceTopic { .. } => "Microsoft.EventGrid/namespaces/topics/write",
            Self::PutSubscription { .. } => {
                "Microsoft.EventGrid/namespaces/topics/eventSubscriptions/write"
            }
        }
    }
}

routes! {
    /// A publish to a custom topic. Both operations are a POST to one path, and the topic's input
    /// schema tells them apart, so the first route answers both.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum TopicRoute on Named("eventGrid") {
        #[route(POST, "/api/events", operation = "PublishEventGridEvents")]
        PublishEvents = "topic-publish-event-grid-events",
        #[route(POST, "/api/events", operation = "PublishCloudEventEvents")]
        PublishCloudEventBatch = "topic-publish-cloud-events",
    }
}

routes! {
    /// A request to a namespace topic or its event subscription.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum DataRoute<'r> on Named("eventGrid") {
        // The content type tells these two apart, so the first route answers both.
        #[route(POST, "/namespaces/{subscriptionId}/{resourceGroupName}/{namespaceName}/topics/{topicName}:publish", operation = "PublishCloudEvent")]
        Publish { subscriptionId, resourceGroupName, namespaceName, topicName } = "namespace-publish-cloud-event",
        #[route(POST, "/namespaces/{subscriptionId}/{resourceGroupName}/{namespaceName}/topics/{topicName}:publish", operation = "PublishCloudEvents")]
        PublishBatch { subscriptionId, resourceGroupName, namespaceName, topicName } = "namespace-publish-cloud-events",
        #[route(POST, "/namespaces/{subscriptionId}/{resourceGroupName}/{namespaceName}/topics/{topicName}/eventsubscriptions/{eventSubscriptionName}:receive", operation = "ReceiveCloudEvents")]
        Receive { subscriptionId, resourceGroupName, namespaceName, topicName, eventSubscriptionName } = "namespace-receive",
        #[route(POST, "/namespaces/{subscriptionId}/{resourceGroupName}/{namespaceName}/topics/{topicName}/eventsubscriptions/{eventSubscriptionName}:acknowledge", operation = "AcknowledgeCloudEvents")]
        Acknowledge { subscriptionId, resourceGroupName, namespaceName, topicName, eventSubscriptionName } = "namespace-acknowledge",
        #[route(POST, "/namespaces/{subscriptionId}/{resourceGroupName}/{namespaceName}/topics/{topicName}/eventsubscriptions/{eventSubscriptionName}:release", operation = "ReleaseCloudEvents")]
        Release { subscriptionId, resourceGroupName, namespaceName, topicName, eventSubscriptionName } = "namespace-release",
        #[route(POST, "/namespaces/{subscriptionId}/{resourceGroupName}/{namespaceName}/topics/{topicName}/eventsubscriptions/{eventSubscriptionName}:reject", operation = "RejectCloudEvents")]
        Reject { subscriptionId, resourceGroupName, namespaceName, topicName, eventSubscriptionName } = "namespace-reject",
    }
}

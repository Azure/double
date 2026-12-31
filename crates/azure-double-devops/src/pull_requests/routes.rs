//! The routes of pull requests.

use azure_double_provider::routes;

routes! {
    /// A request that creates, lists, or finds pull requests, or lists the policy evaluations of
    /// one.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum PullRequestsRoute<'a> on DevOps {
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests")]
        Create { organization, projectId, repositoryId } = "devops.pullRequests.create",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests")]
        List { organization, projectId, repositoryId } = "devops.pullRequests.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/pullRequests")]
        ByProject { organization, projectId } = "devops.pullRequests.byProject",
        #[route(GET, "/{organization}/{projectId}/_apis/git/pullRequests/{pullRequestId}")]
        ById { organization, projectId, pullRequestId } = "devops.pullRequest.byId",
        #[route(GET, "/{organization}/{projectId}/_apis/policy/evaluations", operation = "Evaluations_List")]
        Evaluations { organization, projectId } = "devops.evaluations.list",
    }
}

routes! {
    /// A request that reads one stored pull request.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum PullRequestRead<'a> on DevOps {
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}")]
        Get { organization, projectId, repositoryId, pullRequestId } = "devops.pullRequest.get",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses")]
        ListStatuses { organization, projectId, repositoryId, pullRequestId } = "devops.statuses.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels")]
        ListLabels { organization, projectId, repositoryId, pullRequestId } = "devops.labels.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/iterations")]
        ListIterations { organization, projectId, repositoryId, pullRequestId } = "devops.iterations.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/iterations/{iterationId}")]
        GetIteration { organization, projectId, repositoryId, pullRequestId, iterationId } = "devops.iteration.get",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads")]
        ListThreads { organization, projectId, repositoryId, pullRequestId } = "devops.threads.get",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}")]
        GetThread { organization, projectId, repositoryId, pullRequestId, threadId } = "devops.thread.get",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers")]
        ListReviewers { organization, projectId, repositoryId, pullRequestId } = "devops.reviewers.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}")]
        GetReviewer { organization, projectId, repositoryId, pullRequestId, reviewerId } = "devops.reviewer.get",
    }
}

routes! {
    /// A request that changes one stored pull request.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum PullRequestWrite<'a> on DevOps {
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}")]
        Update { organization, projectId, repositoryId, pullRequestId } = "devops.pullRequest.update",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses")]
        AddStatus { organization, projectId, repositoryId, pullRequestId } = "devops.statuses.create",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses")]
        RemoveStatuses { organization, projectId, repositoryId, pullRequestId } = "devops.statuses.update",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels")]
        AddLabel { organization, projectId, repositoryId, pullRequestId } = "devops.labels.create",
        #[route(DELETE, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels/{labelIdOrName}")]
        RemoveLabel { organization, projectId, repositoryId, pullRequestId, labelIdOrName } = "devops.label.delete",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers")]
        AddReviewers { organization, projectId, repositoryId, pullRequestId } = "devops.reviewers.create",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers")]
        ResetVotes { organization, projectId, repositoryId, pullRequestId } = "devops.reviewers.reset",
        #[route(PUT, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}")]
        PutReviewer { organization, projectId, repositoryId, pullRequestId, reviewerId } = "devops.reviewer.put",
        #[route(DELETE, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}")]
        RemoveReviewer { organization, projectId, repositoryId, pullRequestId, reviewerId } = "devops.reviewer.delete",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}")]
        FlagReviewer { organization, projectId, repositoryId, pullRequestId, reviewerId } = "devops.reviewer.flag",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads")]
        CreateThread { organization, projectId, repositoryId, pullRequestId } = "devops.threads.create",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}")]
        UpdateThread { organization, projectId, repositoryId, pullRequestId, threadId } = "devops.thread.update",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}/comments")]
        AddComment { organization, projectId, repositoryId, pullRequestId, threadId } = "devops.comments.create",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}/comments/{commentId}")]
        EditComment { organization, projectId, repositoryId, pullRequestId, threadId, commentId } = "devops.comment.update",
    }
}

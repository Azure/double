//! The routes of pull requests.

use azure_double_provider::routes;

routes! {
    /// A request that creates, lists, or finds pull requests, or lists the policy evaluations of
    /// one.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum PullRequestsRoute<'a> on DevOps {
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests", operation = "Pull Requests_Create")]
        Create { organization, projectId, repositoryId } = "devops.pullRequests.create",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests", operation = "Pull Requests_Get Pull Requests")]
        List { organization, projectId, repositoryId } = "devops.pullRequests.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/pullRequests", operation = "Pull Requests_Get Pull Requests By Project")]
        ByProject { organization, projectId } = "devops.pullRequests.byProject",
        #[route(GET, "/{organization}/{projectId}/_apis/git/pullRequests/{pullRequestId}", operation = "Pull Requests_Get Pull Request By Id")]
        ById { organization, projectId, pullRequestId } = "devops.pullRequest.byId",
        #[route(GET, "/{organization}/{projectId}/_apis/policy/evaluations", operation = "Evaluations_List")]
        Evaluations { organization, projectId } = "devops.evaluations.list",
    }
}

routes! {
    /// A request that reads one stored pull request.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum PullRequestRead<'a> on DevOps {
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}", operation = "Pull Requests_Get Pull Request")]
        Get { organization, projectId, repositoryId, pullRequestId } = "devops.pullRequest.get",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses", operation = "Pull Request Statuses_List")]
        ListStatuses { organization, projectId, repositoryId, pullRequestId } = "devops.statuses.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels", operation = "Pull Request Labels_List")]
        ListLabels { organization, projectId, repositoryId, pullRequestId } = "devops.labels.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/iterations", operation = "Pull Request Iterations_List")]
        ListIterations { organization, projectId, repositoryId, pullRequestId } = "devops.iterations.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/iterations/{iterationId}", operation = "Pull Request Iterations_Get")]
        GetIteration { organization, projectId, repositoryId, pullRequestId, iterationId } = "devops.iteration.get",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads", operation = "Pull Request Threads_List")]
        ListThreads { organization, projectId, repositoryId, pullRequestId } = "devops.threads.get",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}", operation = "Pull Request Threads_Get")]
        GetThread { organization, projectId, repositoryId, pullRequestId, threadId } = "devops.thread.get",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers", operation = "Pull Request Reviewers_List")]
        ListReviewers { organization, projectId, repositoryId, pullRequestId } = "devops.reviewers.list",
        #[route(GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}", operation = "Pull Request Reviewers_Get")]
        GetReviewer { organization, projectId, repositoryId, pullRequestId, reviewerId } = "devops.reviewer.get",
    }
}

routes! {
    /// A request that changes one stored pull request.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum PullRequestWrite<'a> on DevOps {
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}", operation = "Pull Requests_Update")]
        Update { organization, projectId, repositoryId, pullRequestId } = "devops.pullRequest.update",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses", operation = "Pull Request Statuses_Create")]
        AddStatus { organization, projectId, repositoryId, pullRequestId } = "devops.statuses.create",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses", operation = "Pull Request Statuses_Update")]
        RemoveStatuses { organization, projectId, repositoryId, pullRequestId } = "devops.statuses.update",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels", operation = "Pull Request Labels_Create")]
        AddLabel { organization, projectId, repositoryId, pullRequestId } = "devops.labels.create",
        #[route(DELETE, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels/{labelIdOrName}", operation = "Pull Request Labels_Delete")]
        RemoveLabel { organization, projectId, repositoryId, pullRequestId, labelIdOrName } = "devops.label.delete",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers", operation = "Pull Request Reviewers_Create Pull Request Reviewers")]
        AddReviewers { organization, projectId, repositoryId, pullRequestId } = "devops.reviewers.create",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers", operation = "Pull Request Reviewers_Update Pull Request Reviewers")]
        ResetVotes { organization, projectId, repositoryId, pullRequestId } = "devops.reviewers.reset",
        #[route(PUT, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}", operation = "Pull Request Reviewers_Create Pull Request Reviewer")]
        PutReviewer { organization, projectId, repositoryId, pullRequestId, reviewerId } = "devops.reviewer.put",
        #[route(DELETE, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}", operation = "Pull Request Reviewers_Delete")]
        RemoveReviewer { organization, projectId, repositoryId, pullRequestId, reviewerId } = "devops.reviewer.delete",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}", operation = "Pull Request Reviewers_Update Pull Request Reviewer")]
        FlagReviewer { organization, projectId, repositoryId, pullRequestId, reviewerId } = "devops.reviewer.flag",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads", operation = "Pull Request Threads_Create")]
        CreateThread { organization, projectId, repositoryId, pullRequestId } = "devops.threads.create",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}", operation = "Pull Request Threads_Update")]
        UpdateThread { organization, projectId, repositoryId, pullRequestId, threadId } = "devops.thread.update",
        #[route(POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}/comments", operation = "Pull Request Thread Comments_Create")]
        AddComment { organization, projectId, repositoryId, pullRequestId, threadId } = "devops.comments.create",
        #[route(PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}/comments/{commentId}", operation = "Pull Request Thread Comments_Update")]
        EditComment { organization, projectId, repositoryId, pullRequestId, threadId, commentId } = "devops.comment.update",
    }
}

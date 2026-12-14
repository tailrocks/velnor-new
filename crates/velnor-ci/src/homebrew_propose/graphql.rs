// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

use crate::error::CiError;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GraphqlAutoMerge {
    #[serde(rename = "mergeMethod")]
    pub merge_method: String,
    #[serde(rename = "commitHeadline")]
    pub commit_headline: Option<String>,
    #[serde(rename = "commitBody")]
    pub commit_body: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GraphqlPullState {
    pub id: String,
    #[serde(rename = "headRefOid")]
    pub head_ref_oid: String,
    #[serde(rename = "mergeStateStatus")]
    pub merge_state_status: String,
    #[serde(rename = "autoMergeRequest")]
    pub auto_merge_request: Option<GraphqlAutoMerge>,
}

impl GraphqlPullState {
    #[must_use]
    pub fn matches_request(&self, headline: &str, body: &str) -> bool {
        self.auto_merge_request.as_ref().is_some_and(|request| {
            request.merge_method == "SQUASH"
                && request.commit_headline.as_deref() == Some(headline)
                && request.commit_body.as_deref() == Some(body)
        })
    }
}

pub const PULL_GRAPHQL_QUERY: &str = "query($owner:String!, $repo:String!, $number:Int!) { repository(owner:$owner, name:$repo) { pullRequest(number:$number) { id headRefOid mergeStateStatus autoMergeRequest { mergeMethod commitHeadline commitBody } } } }";
pub const DISABLE_AUTO_MERGE_MUTATION: &str = "mutation($pullRequestId:ID!) { disablePullRequestAutoMerge(input:{pullRequestId:$pullRequestId}) { clientMutationId } }";
pub const ENABLE_AUTO_MERGE_MUTATION: &str = "mutation($pullRequestId:ID!, $commitHeadline:String!, $commitBody:String!, $expectedHeadOid:GitObjectID!) { enablePullRequestAutoMerge(input:{pullRequestId:$pullRequestId, mergeMethod:SQUASH, commitHeadline:$commitHeadline, commitBody:$commitBody, expectedHeadOid:$expectedHeadOid}) { pullRequest { id } } }";
pub const MERGE_PULL_REQUEST_MUTATION: &str = "mutation($pullRequestId:ID!, $commitHeadline:String!, $commitBody:String!, $expectedHeadOid:GitObjectID!) { mergePullRequest(input:{pullRequestId:$pullRequestId, mergeMethod:SQUASH, commitHeadline:$commitHeadline, commitBody:$commitBody, expectedHeadOid:$expectedHeadOid}) { pullRequest { id merged } } }";

pub fn parse_pull_graphql(response: &serde_json::Value) -> Result<GraphqlPullState, CiError> {
    let pr = response
        .pointer("/data/repository/pullRequest")
        .ok_or_else(|| CiError::new("GraphQL pullRequest response missing data"))?;
    serde_json::from_value(pr.clone())
        .map_err(|_| CiError::new("GraphQL pullRequest payload is invalid"))
}

pub fn require_mutation_field(response: &serde_json::Value, pointer: &str) -> Result<(), CiError> {
    if response
        .pointer(pointer)
        .is_none_or(serde_json::Value::is_null)
    {
        return Err(CiError::new(format!(
            "GraphQL mutation response missing {pointer}"
        )));
    }
    Ok(())
}

//! Only the execution environment can turn an approved dispatch into a capture.
//! The dispatch function consumes the immutable snapshot and owns backend I/O.

use super::contracts::{ExecutionEnvironment, ToolOutput, ToolRequest};
use super::observations::{Response, Source};
use super::permissions::{
    ApprovedExecution, ExecutionScope, ExecutionSpec, ExecutionTrust, PermissionError,
};
use serde_json::Value;
use std::{future::Future, path::Path};

/// Keep the origin private. An adapter can relay a claim but cannot label it
/// as an independently captured result.
pub(crate) struct Capture(Source, Response);

impl Capture {
    pub(crate) fn simulated(output: Value) -> Self {
        Self(Source::Simulator, Response::Simulated { output })
    }

    #[cfg(test)]
    pub(crate) fn reported(output: Value) -> Self {
        Self(Source::AgentReport, Response::Reported { output })
    }

    pub(crate) fn declined(reason: String) -> Self {
        Self(Source::Recorder, Response::Declined { reason })
    }

    pub(super) fn into_parts(self) -> (Source, Response) {
        (self.0, self.1)
    }
}

/// Supply the active target independently of the proposed mapping. Neither
/// the model nor the mapping gets to choose which target is running.
pub(crate) struct Controlled<'a, B> {
    pub root: &'a Path,
    pub target: &'a str,
    pub current: &'a ExecutionSpec,
    pub trust: &'a mut ExecutionTrust,
    pub dispatch: B,
}

impl<B, F> ExecutionEnvironment for Controlled<'_, B>
where
    B: FnMut(ApprovedExecution) -> F + Send,
    F: Future<Output = Result<(ToolOutput, Response), String>> + Send,
{
    type Capture = Capture;

    async fn invoke(
        &mut self,
        request: &ToolRequest,
        expected_plan: Option<&str>,
    ) -> Result<(ToolOutput, Capture), String> {
        let deny = |error: PermissionError| {
            let reason = error.to_string();
            Ok((Err(reason.clone()), Capture::declined(reason)))
        };
        let Some(digest) = expected_plan else {
            return deny(PermissionError::ApprovalRequired);
        };
        let scope = ExecutionScope {
            target: self.target.to_owned(),
            tool: request.name.clone(),
            arguments: request.arguments.clone(),
        };
        let approved = match self
            .trust
            .authorize(self.root, self.current.clone(), &scope)
        {
            Ok(approved) => approved,
            Err(error) => return deny(error),
        };
        if approved.plan().digest() != digest {
            return deny(PermissionError::Changed);
        }
        let (output, result) = (self.dispatch)(approved).await?;
        if !matches!(result, Response::Captured { .. }) {
            return Err("missing independent execution capture".into());
        }
        Ok((output, Capture(Source::Sandbox, result)))
    }
}

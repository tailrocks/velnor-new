async function sub(f: string, old: string, add: string) {
  const t = await Bun.file(f).text();
  if (t.split(old).length - 1 !== 1) throw new Error(`${f}: ${old.slice(0, 50)}`);
  await Bun.write(f, t.replace(old, add));
}
const fault = "launch/execution_authorization/source/verifier/fault.rs";
await sub(fault, "    Retryable(&'static str),\n    Final", "    Retryable(&'static str),\n    Unreadable,\n    Final");
await sub(
  fault,
  `            WorkflowRunError::Uncertain
            | WorkflowRunError::Malformed
            | WorkflowRunError::ResponseTooLarge
            | WorkflowRunError::HttpStatus(408 | 429) => Self::Retryable("source_api_unavailable"),
`,
  `            WorkflowRunError::Uncertain | WorkflowRunError::HttpStatus(408 | 429) => {
                Self::Retryable("source_api_unavailable")
            }
            WorkflowRunError::Malformed | WorkflowRunError::ResponseTooLarge => Self::Unreadable,
`,
);
await sub(fault, "            Self::Retryable(_) => HostError::Identity,", "            Self::Retryable(_) | Self::Unreadable => HostError::Identity,");

const steps = "launch/steps/source.rs";
await sub(steps, "    ApiUnavailable,\n\n    SourceMismatch,", "    ApiUnavailable,\n\n    ResponseUnreadable,\n\n    SourceMismatch,");
await sub(steps, `            Self::ApiUnavailable => "source_api_unavailable",\n`, `            Self::ApiUnavailable => "source_api_unavailable",\n            Self::ResponseUnreadable => "source_response_unreadable",\n`);
await sub(steps, "        SourceFault::Retryable(_) => SourceBlock::ApiUnavailable,\n", "        SourceFault::Retryable(_) => SourceBlock::ApiUnavailable,\n        SourceFault::Unreadable => SourceBlock::ResponseUnreadable,\n");

const ctl = "rust_runner/controller/source.rs";
await sub(ctl, "    Unavailable(&'static str),\n}", "    Unavailable(&'static str),\n    Unreadable(&'static str),\n}");
await sub(ctl, "            Self::Blocked(code) | Self::Unavailable(code) => code,", "            Self::Blocked(code) | Self::Unavailable(code) | Self::Unreadable(code) => code,");
await sub(ctl, "    pub(super) const fn is_unavailable(self) -> bool {\n        matches!(self, Self::Unavailable(_))\n    }\n\n", "");
await sub(ctl, "            SourceFault::Retryable(code) => Self::Unavailable(code),\n", "            SourceFault::Retryable(code) => Self::Unavailable(code),\n            SourceFault::Unreadable => Self::Unreadable(SourceBlock::ResponseUnreadable.code()),\n");
await sub(
  ctl,
  `            if matches!(block, SourceBlock::ApiUnavailable) {
                Refusal::Unavailable(block.code())
            } else {
                Refusal::Blocked(block.code())
            }
`,
  `            match block {
                SourceBlock::ApiUnavailable => Refusal::Unavailable(block.code()),
                SourceBlock::ResponseUnreadable => Refusal::Unreadable(block.code()),
                _ => Refusal::Blocked(block.code()),
            }
`,
);

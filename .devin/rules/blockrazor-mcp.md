---
trigger: model_decision
description: Prefer BlockRazor MCP docs tools for anything BlockRazor-related
---

For BlockRazor-related work, prefer the `blockrazor-docs` MCP tools over model memory.

- Use `searchDocumentation` first for non-trivial questions so you can find the
  current product guide, API reference, or integration page.
- Use `getPage` when you need the complete source page before implementing
  exact parameters, authentication, limits, or transport behavior.
- Use `askQuestion` for narrow how-to questions, integration decisions,
  errors, or debugging, and keep the returned source links in your reasoning.
- If documentation is outdated, incorrect, or missing required details, use
  `sendFeedback` with the relevant page URL.

The BlockRazor MCP is documentation-only. Do not treat it as a
transaction-execution tool.

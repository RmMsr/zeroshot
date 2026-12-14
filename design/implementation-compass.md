---
intent-docs-version: 0.30.1
---

# Implementation Compass

This document complements the Solution Intent Record and contains technical
decisions, deliberate non-obvious choices and general guidelines to steer the
implementation. Concrete specifications must be followed. This document should
not contain common practices or repeat functional design.

## Baseline

- Development, CI and runtime must use the same context and dependencies,
  pinned toolchains and locked dependency versions.
- Commit messages must follow Conventional Commits. Changes land on the main
  line as one squashed commit per pull request whose subject carries the pull
  request number; a scope naming the affected area should be given, and
  breaking changes must be marked with `!`.
- Errors should be transparent and easy for the user to understand, and should
  carry an actionable recovery hint where possible.

## Technology stack

- The engine, CLI and cluster protocol, client and server must be written in
  Rust with a pinned toolchain.
- The Workspace UI must be written in TypeScript. Node is used only as the
  delivery channel for the npm installer, not as a runtime for the engine.
- The SDK must be provided for Python.
- Deployment artifacts must be a container image and a Helm chart.
- Clients must talk to the cluster only through the versioned wire protocol,
  using its generated artifacts, and must pass its conformance tests.
- Tooling and integrations for developers should follow common practices, be
  enterprise ready and keep up with current security practices.

## Complexity budget

- Completely local, isolated runs must work: the local engine must not depend
  on any service beyond the agent harness and git, such as a database server,
  a message broker or telemetry.
- A small built-in feature should be preferred over a large dependency. A new
  runtime dependency should only be added when it covers a real need that
  would be costly to build.
- Harness- and forge-specific code must stay behind a common interface at the
  edges of the system.

## Quality

- All code must pass its language's formatter and linter in CI.
- A wire protocol change must come with regenerated artifacts and passing
  conformance tests.
- Core behaviour should be covered by end-to-end tests that run real graphs.
- Outdated and insecure dependencies must be detected automatically.

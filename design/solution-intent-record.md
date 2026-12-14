---
intent-docs-version: 0.30.1
---

# Solution Intent Record

This document captures the intention behind this solution. For technical
choices and limitations use the `Implementation Compass`.

## Practical information

This solution will be presented as:

- Name: Zeroshot, an open-source workflow engine for coding agents
- Locations:
  - Source: https://github.com/the-open-engine/zeroshot
  - Website and documentation: https://zeroshot.sh
  - Hosted platform: https://app.zeroshot.sh
  - Packages: npm `@the-open-engine-company/zeroshot`, PyPI
    `the-open-engine-zeroshot`, target image
    `ghcr.io/the-open-engine/zeroshot-target` and its Helm chart
- Desired state: production solution
- License: MIT, open to everyone without further restrictions

## Purpose

Coding agents are capable on single tasks but unreliable on their own. Zeroshot
is a meta factory: teams build software factories for coding agents by defining
their process as a graph, so every engineer's task runs through the team's QA
process. The graph says who writes a change, who reviews it and where rejected
work goes for repair; Zeroshot enforces those routes and retry limits. The
result is reviewed work that arrives reliably and at lower cost: a two-node
review loop on a cheaper model can match a stronger model's single session at a
fraction of the cost.

Local runs use the existing agent CLI's credentials, need no account and send no
telemetry. Teams that want shared runs can use the hosted platform.

### Use-case 1: A team's process, from issue to merge

Primary users are engineering teams on the hosted platform. A run starts from a
GitHub issue or comment, follows the team's shared graph, and ends in a pull
request, CI and merge. Lessons learned are kept for the whole team and carried
into later runs. Like CI, but it starts at the issue.

### Use-case 2: Organised research on a local setup

A researcher uses a local Zeroshot setup to carry out organised research: a
predictable, controlled approach with verified results.

### Use-case 3: Organisational workflows for enterprises, self-hosted

An enterprise organisation runs Zeroshot self-hosted on its own premises and
uses it to create organisational workflows that its teams follow.

## Domain

Most important data:

- Graph: the process definition, made of nodes (steps, verifiers, loops, joins)
  and the routes and limits between them
- Profile: a saved, reusable graph shared within a team
- Run: one execution of a graph for a goal, with its state, attempts and
  checkpoints
- Signal / verdict: what a node reports (accept, reject or an error code); it
  drives routing
- Runtime plan: which agent harness, provider and model each node uses
- Target: where a run executes (local, container, cluster or platform VM)
- Delivery: the resulting change as local edits, a branch, a pull request or a
  merge
- Active Memory: lessons carried across runs
- Organization and lane (platform): shared providers, profiles and capacity

Most important processing flows:

- Graph design: using an agent to talk about, customize, create and tune graphs
- Graph admission: a graph is parsed, validated and verified before it may
  run; schema validation alone does not admit a graph
- Run execution: nodes run as the graph routes them; verifiers return verdicts,
  rejected work is routed back for repair, and retry and iteration limits are
  enforced until the run succeeds or fails
- Delivery: accepted work becomes local edits, a branch, a pull request, CI and
  a merge, or is withdrawn safely
- Start from an issue (platform): a GitHub issue or comment starts a run of a
  team profile
- Recovery: a stopped run resumes from a checkpoint
- Learning: lessons from a run are kept in Active Memory for later runs

State over time:

- Run: started → running → stopped or waiting for a human → succeeded or failed
- Delivery: pull request open → CI → merged or withdrawn

## Success criteria

Measurable aspects that the solution needs to contain or avoid.

- Local engine: one engineer per machine with their own credentials; no
  account and no shared state required.
- Platform: many organizations on one system, each isolated with its own
  profiles, providers, memory and SSO; every run gets its own VM.
- Self-hosted: one organization runs the whole solution on its own premises.
- Agents never see real credentials, only placeholders; graphs cannot carry
  credentials or executable paths.
- Extendability: the solution is expected to grow towards improved user
  interfaces, more integrations, and enterprise features for monitoring and
  observability.
- Environments: locally on Linux, macOS and Windows; in a container or on
  Kubernetes; on the hosted platform with one VM per run; and self-hosted on
  premises.
- Reliability: locally and self-hosted, the operator is responsible; Zeroshot
  makes failures visible with clear stop reasons and resumable checkpoints, so
  a run can be recovered rather than lost. On the hosted platform, The Open
  Engine Company is responsible for availability.
- Cost: retry and iteration limits bound every run's spend. Local runs cost
  nothing beyond the user's own model subscription or API keys. A good graph
  reaches a stronger model's quality at a fraction of its cost.
- User interface, in order of priority:
  1. The user's own coding agent, in natural language ("use zeroshot to …"),
     through installed skills and the MCP plugin
  2. The platform's browser UI, to watch runs and answer agent questions
  3. Git forge issues and comments, to start runs
  4. Everything else: the CLI for direct control and the SDKs for programmatic
     use
- Interaction should feel predictable and calm: the user always sees what is
  running, why it stopped and what to do next, and nothing irreversible
  happens unasked.
- Dependencies: Zeroshot is a "bring your own tokens" setup. Locally it needs a
  signed-in agent CLI and a git repository, and no Zeroshot account. Inference
  API keys are required only implicitly, by harnesses that need them. Remote
  targets need git forge API keys, provided through connections.
- Configuration: graphs and saved profiles define the process; the runtime
  plan picks harness, provider and model per node; delivery can be local edits
  or a pull request.

## General principles

In doubt, use this values to decide:

- Open and local-first: the engine is MIT licensed, works without an account,
  sends no telemetry and runs on the user's own tokens.
- Enforced process over agent judgment: routes, reviews and limits are
  guaranteed by the engine, not left to an agent's discretion.
- Verified results over speed: nothing counts as done until it has been
  reviewed or verified.
- Least privilege: agents get no credentials and no authority beyond what the
  graph grants.
- Transparency: every stop, failure and cost can be explained to the user.
- Feature parity: core functionality works the same across all supported
  harnesses and git forges.
- Close to the community: contributions are always welcome.

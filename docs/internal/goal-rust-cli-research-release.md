# Goal: Publish the complete Avanzarr research CLI

Work in `/Users/smarzola/projects/avanzarr`.

Build and publish Avanzarr as an unofficial, source-only Rust CLI for research
against Avanza's undocumented web API. The CLI must implement the operations in
`docs/avanza-api.openapi.yaml`, authenticate with BankID or stored TOTP
credentials, protect credentials and sessions, and compile without mutation
operations by default. A build with the `write` feature may call every researched
mutation without an autonomous-agent policy layer.

Source of truth: the user's requirements in the current Codex thread, the pinned
wire research in `docs/avanza-api.md`, and the machine-readable operation inventory
in `docs/avanza-api.openapi.yaml`.

Starting branch: `main`. Goal branch: `feat/rust-cli-research-release`. Base
commit: `b8b02028f531ab567c6971a68dd73155daa73ca0`.

## Target state

When this goal is complete:

- The default `cargo build --release` produces a read-only `avanzarr` CLI. The
  executable contains no callable API operation marked `x-mutation: true`.
- `cargo build --release --features write` adds all mutation operations from the
  OpenAPI source without adding an MCP server or autonomous-use policy system.
- The CLI supports public reads, authenticated reads, JSON requests and responses,
  binary output, and SSE streams through fixed, researched Avanza operations. It
  offers no arbitrary URL or raw-path escape hatch.
- TOTP login works without a person after one-time credential provisioning. BankID
  remains an interactive login option. Credentials and serialized sessions live in
  the operating-system credential store, never in command arguments or plaintext
  configuration.
- Tests cover operation inventory, read/write compilation boundaries, request
  construction, auth state transitions, secret redaction, and CLI behavior without
  making live Avanza requests.
- Public documentation states the project's limits in direct language. It does not
  claim support for agents, MCP, autonomous systems, trading strategies, or official
  Avanza compatibility.
- The public `smarzola/avanzarr` GitHub repository contains the complete source on
  `main`, passing CI, an Apache-2.0 license, upstream notices, and no prebuilt binary
  publication path.

## Current-state evidence

Verified on 2026-08-09:

- `git status --short --branch`: the repository started on `main` with the
  research README change and `docs/` and `redocly.yaml` uncommitted. These changes
  were created in the preceding research turns and belong to this goal.
- `git log -1 --oneline`: the base is `b8b0202 chore: initialize project`.
- `git remote -v`: no remote exists.
- `gh auth status`: the `smarzola` account is authenticated through the macOS
  keyring; `gh repo view smarzola/avanzarr` reports that no such repository exists.
- `rustc --version` and `cargo --version`: Rust and Cargo 1.97.1 are installed.
- `docs/avanza-api.openapi.yaml`: 70 paths, 72 operations, 58 schemas, and 16
  operations marked `x-mutation: true`; Redocly validation passed before this goal.
- No repository `AGENTS.md` or `CONTRIBUTING.md` exists yet.

Unknowns that affect verification but not the target state:

- Authenticated Avanza behavior remains unverified because no credentials have been
  supplied. Live testing starts only after implementation and remains read-only
  unless the user separately authorizes a specific mutation.
- Avanza can change the undocumented interface at any time.

## Constraints and non-goals

- Preserve the existing research documents and their pinned source evidence.
- Do not add MCP, an HTTP server, a daemon, an SDK promise, trading strategies,
  autonomous-system examples, or an agent policy engine.
- Do not publish executables, crates, packages, containers, installers, or workflow
  artifacts. Set `publish = false`; CI may build binaries only as transient checks.
- Do not make live Avanza requests until implementation is complete. Never make a
  live authenticated or mutating request without credentials and explicit scope.
- Do not accept passwords, TOTP seeds, cookies, or security tokens through command
  arguments. Redact them from errors, debug output, fixtures, and logs.
- Use a fixed production origin and same-origin redirects. Do not expose arbitrary
  methods, paths, URLs, headers, or cookies through the CLI.
- Keep the default feature set read-only. Treat unknown operation classifications as
  build errors rather than silently exposing them.
- Write documentation in plain English. Apply Orwell's rules by cutting needless
  words, stale phrases, passive constructions, and avoidable jargon. Apply Google's
  developer-documentation guidance: address the reader as "you," use active voice,
  put conditions before actions, use sentence-case headings, and use numbered steps
  for procedures.
- Use the smallest coherent design that fully meets this contract. Prefer a shared
  typed service and a generated fixed-operation registry over duplicated commands or
  a general HTTP framework. Do not omit required behavior, security, tests, or docs
  in the name of simplicity.

## Authorization and decisions

The user authorized local edits, branch creation, commits, creation of a new public
GitHub repository, and pushing the finished work to `main`. This goal does not
authorize live trades, GitHub releases, packages, prebuilt binaries, credentials,
destructive actions, or material scope expansion.

Continue through routine implementation decisions using repository evidence. Ask
only when an ambiguity would materially change behavior, architecture, security, or
authorization. Exhaust safe in-scope alternatives before reporting a blocker.

Decisions:

- License original work under Apache-2.0. Preserve MIT notices for the four source
  clients in `THIRD_PARTY_NOTICES.md`.
- Use the OpenAPI operation IDs as the CLI's stable operation names. Generate a
  compile-time registry from the spec and exclude mutation entries unless the
  `write` feature is enabled.
- Store credentials and session material in the OS credential store behind an
  internal trait so tests use an in-memory fake. Do not persist plaintext fallbacks.
- Expose authentication as dedicated commands. Keep authentication endpoints out of
  the general operation-call path.

## Success criteria

The goal is complete only when:

1. The operation coverage test accounts for all 72 OpenAPI operations and all 16
   mutation operations.
2. A default build lists and calls only non-mutation operations; a `write` build
   lists all permitted API operations.
3. Every request uses the fixed Avanza origin, encoded path values, declared query
   parameters, bounded bodies, timeouts, rate limiting, same-origin redirects, and
   the session cookie jar and CSRF token when required.
4. TOTP credential provisioning uses hidden prompts and the OS credential store;
   unattended reauthentication, session persistence, removal, redaction, and
   failure paths have deterministic tests.
5. BankID start, polling, restart, login selection, session priming, and session
   verification are implemented without treating BankID as unattended auth.
6. The CLI handles JSON, text, empty, binary, and SSE responses and returns stable
   exit behavior without leaking secrets.
7. The source tree contains no MCP capability, autonomous-use positioning, secret
   material, or binary publication workflow.
8. README, CLI guide, authentication guide, API research, security policy,
   disclaimer, contributing guide, license, and upstream notices are accurate and
   mutually consistent.
9. Formatting, linting, unit tests, feature-matrix tests, release builds, OpenAPI
   lint, documentation checks, and an adversarial final audit pass.
10. `main` is pushed to a new public `smarzola/avanzarr` repository, GitHub reports
    the expected visibility and default branch, and CI passes without release assets.

## Milestones

- [x] Milestone 1: Secure session and fixed-operation core
- [x] Milestone 2: Complete read-only and write-enabled CLI
- [x] Milestone 3: Public research documentation and source-only CI

### Checkpoint protocol

At the end of each milestone:

1. Satisfy its acceptance criteria.
2. Run its verification commands and inspect the results.
3. Obtain a clean adversarial review from the retained reviewer.
4. Mark its checkbox `[x]` and add a dated status note with the commands and results.
5. Commit the implementation, tests, docs, and goal update with a focused
   Conventional Commit message.
6. Report the commit hash before starting the next milestone.

If verification fails, leave the milestone unchecked and repair the defect. Do not
weaken a test or acceptance criterion to make it pass.

## Milestone 1: Secure session and fixed-operation core

Acceptance criteria:

- Cargo metadata defines a source-only Rust package with an empty default feature set
  and an additive `write` feature.
- Build-time generation produces a fixed operation registry from the OpenAPI source,
  rejects ambiguous classifications, and excludes mutations from default builds.
- The HTTP and authentication layers meet success criteria 3 through 5 behind
  deterministic fakes; no live request runs.

Likely touchpoints: `Cargo.toml`, `build.rs`, `src/operation.rs`, `src/http.rs`,
`src/auth.rs`, `src/secrets.rs`, and focused tests.

Verification:

```bash
cargo fmt --check
cargo test --locked --lib
cargo test --locked --lib --features write
cargo clippy --locked --lib -- -D warnings
cargo clippy --locked --lib --features write -- -D warnings
```

Status: Complete on 2026-08-09. `cargo fmt --check`, locked default and
write-feature tests, locked default and write-feature clippy with `-D warnings`,
the all-target/all-feature clippy pass, and `git diff --check` passed. The final
matrix ran 23 default library tests plus 2 specification-contract tests and 24
write-feature library tests plus the same 2 contract tests. The retained reviewer
required three rounds: request path boundaries, body bounds, explicit mutation
classification, and deterministic auth orchestration were repaired in round one;
empty path identifiers were repaired in round two; round three returned `CLEAN`.

## Milestone 2: Complete read-only and write-enabled CLI

Acceptance criteria:

- Dedicated auth, operation-list, operation-describe, operation-call, capability, and
  completion/help paths are coherent and documented by `--help`.
- The default CLI exposes all researched non-mutation operations except internal auth
  steps; the write build also exposes all 16 mutations.
- JSON, text, empty, binary, and SSE response behavior has fixture-backed tests.

Likely touchpoints: `src/main.rs`, `src/cli.rs`, `src/service.rs`, and integration
tests under `tests/`.

Verification:

```bash
cargo test --locked --all-targets
cargo test --locked --all-targets --features write
cargo run --locked -- capabilities
cargo run --locked -- api list
cargo run --locked --features write -- api list
```

Status: Complete on 2026-08-09. The locked all-target test matrix passed with
34 default library tests, 6 default CLI tests, and 2 contract tests; the write
build passed 35 library tests, 6 CLI tests, and 2 contract tests. Strict
all-target/all-feature clippy, formatting, and `git diff --check` passed. The CLI
reported 48 default operations with no mutations and 64 write-build operations
with 16 mutations. In review round one, credential replacement, empty responses,
atomic output, and final TOTP verification were repaired. Round two returned
`CLEAN`.

## Milestone 3: Public research documentation and source-only CI

Acceptance criteria:

- Public documents meet success criteria 7 and 8 and follow the required prose rules.
- GitHub Actions tests both build modes without uploading or publishing artifacts.
- The repository passes the full verification suite and contains no credential-like
  fixtures or accidental generated binaries.

Likely touchpoints: `README.md`, `docs/`, `LICENSE`, `THIRD_PARTY_NOTICES.md`,
`DISCLAIMER.md`, `SECURITY.md`, `CONTRIBUTING.md`, and `.github/workflows/ci.yml`.

Verification:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --features write -- -D warnings
cargo test --locked --all-targets
cargo test --locked --all-targets --features write
cargo build --locked --release
cargo build --locked --release --features write
npx --yes @redocly/cli lint --config redocly.yaml docs/avanza-api.openapi.yaml
git diff --check
```

Status: Complete on 2026-08-09. Formatting, strict default and write-feature
clippy, Rust 1.88 checks, release builds, Redocly 2.46.0 validation,
`git diff --check`, and local Markdown link checks passed. The locked test matrix
passed with 36 default library tests, 6 CLI tests, and 2 contract tests; the
write build passed 37 library tests, 6 CLI tests, and 2 contract tests. The
retained reviewer required SSE content negotiation, output preflight before
authentication and network I/O, and corrections to write-boundary and repeated
parameter documentation. After repair, round two returned `CLEAN`.

## Final verification and publication

Run the milestone 3 suite, inspect both compiled capability manifests and operation
counts, run the fresh independent audit, and scan the full repository history for
secrets. Only then fast-forward `main`, create the public GitHub repository, push
`main`, and verify repository metadata and GitHub Actions. Do not create a GitHub
release or upload an executable.

Final audit status on 2026-08-09: `CLEAN` after two repair rounds. The fresh
auditor required BankID sessions to remove older TOTP identity material, bounded
authentication request bodies, a committed-tree whitespace check, and loopback
origins in regression tests. After repair, the full locked matrix passed with 39
default library tests, 6 CLI tests, and 2 contract tests; the write build passed
40 library tests, 6 CLI tests, and 2 contract tests. Strict default and write
clippy, Rust 1.88 checks, formatting, the pinned-range whitespace check, and the
targeted audit regression tests passed.

Publication status on 2026-08-09: Complete. Local `main` was fast-forwarded to
the audited implementation commit `bc0f0d8`, then pushed to the new public
`smarzola/avanzarr` repository. GitHub reports `main` as the default branch and
CI run `31291029806` passed all four jobs against that commit. Private
vulnerability reporting is enabled. The repository has no releases, tags, or
workflow artifacts, and no executable was uploaded.

## Resume protocol

Read this file, repository instructions, `git status`, status notes, and recent
commits. Verify completed checkpoints and continue from the first unchecked
milestone. Do not redo accepted work or weaken the target state.

## Final report

Lead with `Achieved` or `Not achieved`. Report success criteria, checkpoint commits,
files changed, exact verification results, reviewer rounds, GitHub repository and CI
evidence, and residual risks. State plainly that authenticated and mutation behavior
remains live-unverified unless the final authorized test scope changes.

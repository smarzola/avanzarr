# Goal: Redesign Avanzarr as a human-oriented CLI

Work in `/Users/smarzola/projects/avanzarr`.

Replace the public OpenAPI operation catalogue with a task-oriented brokerage
CLI. People should be able to inspect a portfolio, find an instrument, review an
order, or manage a watchlist without knowing Avanza operation IDs, request field
names, paths, or response shapes. Keep the researched OpenAPI client as an
internal transport detail.

Source of truth: the user's requirements in the current Codex thread, the pinned
wire research in `docs/avanza-api.md`, and the machine-readable contract in
`docs/avanza-api.openapi.yaml`.

Starting branch: `main`. Goal branch: `feat/human-cli`. Base commit:
`9e90700526fe28fd3f5d78a29c1994de86a1c791`.

## Target state

When this goal is complete:

- The public CLI is organized around brokerage tasks such as accounts,
  positions, instruments, orders, watchlists, alerts, and savings.
- `api list`, `api describe`, `api call`, raw request bodies, raw parameter maps,
  and operation IDs are absent from the CLI, its help, its examples, and its
  operator guide. The API research and OpenAPI contract retain operation IDs as
  internal wire evidence.
- Commands accept typed, domain-named arguments. They resolve friendly names
  when the researched data supports unambiguous resolution and reject ambiguous
  matches. They never guess an account or instrument.
- Normal output is concise and readable in a terminal. `--json` provides a stable,
  CLI-owned envelope. When a response schema is incomplete, the envelope marks an
  experimental `source` value that mirrors unstable upstream JSON. Downloads and
  event streams retain explicit binary and streaming behavior.
- The default build contains only read commands. `--features write` adds the
  complete researched mutation surface as typed task commands; it does not add a
  runtime policy engine.
- BankID, TOTP provisioning and unattended TOTP login, OS-keyring storage,
  session persistence, and secret redaction keep their existing security
  properties.
- Deterministic tests prove semantic operation coverage, help behavior, argument
  validation, output behavior, and the read/write compile boundary without live
  Avanza requests.
- The public GitHub repository contains the finished source and current
  documentation on `main`. It still publishes no binaries, packages, containers,
  or GitHub releases.

## Current-state evidence

Verified on 2026-08-09:

- `main` and `origin/main` point to
  `9e90700526fe28fd3f5d78a29c1994de86a1c791`; the worktree was clean before
  `feat/human-cli` was created.
- The public CLI exposes `api list`, `api describe`, and `api call OPERATION`
  with `--param NAME=VALUE` and `--body FILE`.
- A default build registers 48 read operations. A write-feature build registers
  64 operations, including 16 mutations.
- Authentication is already separate from the generic operation caller and has
  deterministic tests for BankID, TOTP, keyring storage, sessions, and redaction.
- The repository has no MCP server or binary publication workflow.

The API is undocumented and can change at any time. Live behavior remains
unverified until the user separately authorizes testing with an account.

## Constraints and non-goals

- Do not expose arbitrary URLs, methods, paths, headers, cookies, query maps,
  JSON bodies, or operation IDs through the public CLI.
- Do not add MCP, an SDK promise, an HTTP server, a daemon, trading strategies,
  autonomous-system examples, or an agent policy layer.
- Do not add a mandatory runtime confirmation or write-policy mechanism. The
  compile-time `write` feature is the requested write boundary.
- Do not weaken the fixed-origin, redirect, timeout, body-bound, rate-limit,
  cookie, CSRF, credential-store, or redaction protections.
- Do not collapse Avanza's distinct account, scrambled-account, encrypted-account,
  instrument, and orderbook identifiers. Use discovery commands and precise
  domain terms where friendly resolution is unsafe.
- Do not make live Avanza requests. Tests may use deterministic fakes and
  loopback servers only.
- Do not publish executables, crates, packages, containers, installers, workflow
  artifacts, or releases.
- Write documentation in plain English. Apply Orwell's rules: prefer short words,
  cut needless words, use active voice, and replace jargon when ordinary English
  works. Apply Google's technical writing guidance: address the reader as “you,”
  put conditions before actions, use sentence-case headings, and use numbered
  steps for procedures.
- Prefer one typed domain service shared by the CLI over request-building logic in
  command handlers. Keep the OpenAPI registry and transport internal.

## Authorization and decisions

The user authorized local edits, branch creation, commits, and delivery of the
finished source to the existing public GitHub repository. This goal does not
authorize live requests, trades, GitHub releases, packages, binaries,
credentials, destructive actions, or material scope expansion.

Continue through routine implementation decisions using repository evidence.
Ask only when an ambiguity would materially change behavior, architecture,
security, or authorization.

Decisions:

- Remove the entire public `api` command group. Do not hide or rename the generic
  call path.
- Keep `auth`, `capabilities`, and `completions` as operator commands, but present
  domain capabilities rather than an API operation catalogue.
- Use task groups for overview, accounts, positions, portfolio, instruments and
  market data, orders and stop-loss orders, watchlists, alerts, monthly savings,
  contract notes, offers and ideas, and event streams.
- Use a generic human renderer for drift-prone objects and focused views for core
  workflows. Arrays of flat records render as tables; objects render as labeled
  fields or sections. `--json` returns a versioned, CLI-owned envelope. For an
  incompletely specified response, the envelope includes `experimental: true` and
  a `source` field whose shape is not part of the stable CLI contract.
- Treat every researched non-auth operation as either a public semantic command
  or a documented internal step of a semantic workflow. A checked manifest must
  prevent silent coverage loss.

## Success criteria

The goal is complete only when:

1. Help output contains no `api` command, operation ID, raw parameter map, or raw
   request-body option.
2. A semantic coverage test accounts for all 64 callable non-auth operations and
   identifies all 16 feature-gated mutations.
3. The default binary contains no mutation operation names or write command
   variants; the write build exposes every researched mutation through a typed
   task command. A release-binary string check covers all 16 mutation operation
   IDs in addition to help and parsing tests.
4. Commands use typed enums, dates, integers, decimals, booleans, and repeated
   values where the contract permits them. Missing, invalid, or ambiguous inputs
   fail before a mutating request is sent.
5. Normal output is readable without JSON knowledge. `--json` produces a versioned
   CLI-owned envelope for structured commands; documentation identifies any
   unstable upstream `source` value. Binary downloads use an explicit output path,
   and SSE commands stream events without buffering the feed.
6. Authentication commands and storage preserve their current security and
   unattended TOTP behavior.
7. Unit and integration tests cover command parsing, request mapping, resolution,
   human and JSON output, binary and SSE handling, and both build modes without a
   live request.
8. README, CLI guide, authentication guide, disclaimer, security policy,
   contributing guide, and API research describe the present product consistently
   and follow the required prose rules.
9. Formatting, strict linting, default and write-feature tests, release builds,
   OpenAPI lint, documentation checks, retained review, and an independent final
   audit pass.
10. The completed source is on public `main`; GitHub CI passes and the repository
    has no releases, packages, or prebuilt assets.

## Milestones

- [x] Milestone 1: Typed domain service and presentation layer
- [x] Milestone 2: Complete semantic CLI in both build modes
- [x] Milestone 3: Human-focused documentation and public delivery

### Checkpoint protocol

At the end of each milestone:

1. Satisfy its acceptance criteria.
2. Run its verification commands and inspect the results.
3. Obtain a clean adversarial review from the retained reviewer.
4. Mark its checkbox `[x]` and add a dated status note with commands and results.
5. Commit the implementation, tests, documentation, and goal update with a focused
   Conventional Commit message.
6. Report the commit hash before starting the next milestone.

If verification fails, leave the milestone unchecked and repair the defect. Do
not weaken a test or acceptance criterion to make it pass.

## Milestone 1: Typed domain service and presentation layer

Acceptance criteria:

- A typed domain layer maps every researched callable operation to a semantic
  action or an internal workflow step.
- Reusable input types validate identifiers, dates, decimals, enums, pagination,
  and ambiguous friendly-name resolution before transport execution.
- A presentation layer renders human tables, fields, JSON, downloads, and SSE
  streams without leaking transport concepts into command handlers.
- Fixed-origin transport and authentication protections remain unchanged.

Likely touchpoints: `src/service.rs`, new focused modules under `src/`,
`src/transport.rs`, and unit tests.

Verification:

```bash
cargo fmt --check
cargo test --locked --lib
cargo test --locked --lib --features write
cargo clippy --locked --lib -- -D warnings
cargo clippy --locked --lib --features write -- -D warnings
```

## Milestone 2: Complete semantic CLI in both build modes

Acceptance criteria:

- The top-level command tree covers the complete semantic inventory with typed
  options and task-oriented names.
- The public `api` group and its generic caller are removed from parsing, help,
  completions, code paths, tests, and public documentation.
- Default and write builds expose the correct read and mutation commands, and the
  default executable contains no mutation operation names.
- Fixture-backed integration tests cover parsing, mapping, human output, JSON,
  binary downloads, and SSE behavior.

Likely touchpoints: `src/cli.rs`, `src/main.rs`, command modules, `tests/cli.rs`,
and coverage tests.

Verification:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --features write -- -D warnings
cargo test --locked --all-targets
cargo test --locked --all-targets --features write
cargo run --locked -- --help
cargo run --locked --features write -- --help
```

## Milestone 3: Human-focused documentation and public delivery

Acceptance criteria:

- Public documentation starts with common human tasks, uses the semantic command
  names, and contains no instructions for the removed API caller.
- Reference material clearly separates friendly references from Avanza's distinct
  opaque identifiers and documents human, JSON, binary, and streaming output.
- Source-only scope, authentication guidance, disclaimer, security policy,
  licensing, and contribution rules remain accurate and consistent.
- Full local verification and an independent final audit pass before delivery.
- The finished branch is integrated into `main`, pushed to GitHub, and verified
  through the repository view and CI. No release or asset is created.

Likely touchpoints: `README.md`, `docs/cli.md`, `docs/authentication.md`,
`docs/avanza-api.md`, `DISCLAIMER.md`, `SECURITY.md`, `CONTRIBUTING.md`, and CI
checks where needed.

Verification:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --features write -- -D warnings
cargo test --locked --all-targets
cargo test --locked --all-targets --features write
cargo build --locked --release
cargo build --locked --release --features write
npx --yes @redocly/cli@2.46.0 lint --config redocly.yaml docs/avanza-api.openapi.yaml
git diff --check
```

## Progress log

- 2026-08-09 — Milestone 1 complete. Added the typed task model, semantic
  operation manifest, brokerage service, deterministic name resolution, bounded
  human and JSON presentation, atomic downloads, incremental SSE output, and
  fail-closed mutation reconciliation. Preserved the existing authentication,
  credential-store, session, origin, and transport protections. Verification:
  `cargo fmt --all -- --check`; strict all-target Clippy in default and `write`
  builds; all-target tests in default (58 library, 6 CLI, and 2 specification
  tests) and `write` (63 library, 6 CLI, and 2 specification tests) builds; and
  `git diff --check`. Deterministic loopback tests made no live Avanza requests.
  The retained adversarial reviewer returned `CLEAN` after three repair rounds.
- 2026-08-09 — Milestone 2 complete. Removed the public API caller and replaced
  it with a complete semantic command tree in read-only and `write` builds.
  Added focused human views for core tasks, a versioned JSON envelope, atomic PDF
  downloads, incremental human and NDJSON streams, parsed-command loopback
  fixtures, and a CI check for all 16 mutation names in the read-only release
  executable. Replaced public instructions for the removed caller with human
  task examples. Verification: strict all-target Clippy; all-target tests in
  default (61 library, 6 CLI, and 2 specification tests) and `write` (66 library,
  6 CLI, and 2 specification tests) builds; both release builds; top-level and
  nested help inspection; the 16-name read-only binary check; public-doc search;
  and `git diff --check`. Tests used deterministic fixtures and loopback servers,
  not live Avanza requests. The retained adversarial reviewer returned `CLEAN`
  after one repair round.
- 2026-08-09 — Milestone 3 release candidate ready; public delivery remains.
  Rewrote the operator documentation around human brokerage tasks and checked
  authentication, exact references, output formats, source-only scope, security,
  disclaimer, license, contribution rules, and the internal API research
  boundary for present-state consistency. Used distinct build directories for
  read-only and read-write examples. Required PDF media types before contract-note
  publication and made top-level help match each build mode. Verification: format;
  strict all-target Clippy; all-target tests in default (62 library, 6 CLI, and 2
  specification tests) and `write` (67 library, 6 CLI, and 2 specification tests)
  builds; both release builds; the 16-name read-only binary check; Redocly 2.46.0;
  local Markdown links; public-doc searches; and `git diff --check`. The retained
  adversarial reviewer returned `CLEAN` after one repair round. No live Avanza
  requests were made.
- 2026-08-09 — Independent-audit repairs ready for review. Watchlist add and
  remove tasks now read the watchlist collection after Avanza's empty response
  and fail unless the result proves the requested membership. A dedicated
  instrument-ID type accepts a bare ID or `instrument:ID` and rejects unrelated
  prefixes before transport. The read-only and read-write help introductions now
  describe their compiled capabilities exactly. Verification: format; strict
  all-target Clippy; all-target tests in default (62 library, 6 CLI, and 2
  specification tests) and `write` (70 library, 6 CLI, and 2 specification
  tests) builds; both release builds; the 16-name read-only binary check;
  Rust 1.88 checks in both build modes; Redocly 2.46.0; local Markdown links;
  public-doc searches; and `git diff --check`. Loopback fixtures proved
  successful add and remove readbacks and a failed no-op readback. No live
  Avanza requests were made. The independent final auditor returned `CLEAN`
  after one repair round.
- 2026-08-09 — Milestone 3 complete. Fast-forwarded the six audited commits to
  public `main` at product commit
  `1eda57c1b51faa274538301025f657186253aef7`. GitHub read back that exact SHA,
  and CI run `31308431218` passed its format, OpenAPI, Rust 1.88, read-only, and
  read-write checks. GitHub reported no releases, no Actions artifacts, and no
  repository packages. The final goal-state commit changes only this operating
  record. No live Avanza requests were made and no binary, package, container,
  or release was published.

- 2026-08-09: Created the goal from clean public `main` at
  `9e90700526fe28fd3f5d78a29c1994de86a1c791` and started `feat/human-cli`.

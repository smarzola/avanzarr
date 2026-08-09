# Contributing

Contributions must preserve the project's research scope and compile-time
read/write boundary.

## Prepare a change

1. Create a focused branch from `main`.
2. Update the OpenAPI specification before code that depends on a changed route.
3. Cite a pinned public source for every new or changed wire claim. Mark behavior
   as unknown when the evidence does not establish it.
4. Set `x-mutation` to an explicit Boolean on every operation. Never infer safety
   from the HTTP method.
5. Add deterministic tests. Do not use a real account, credential, BankID session,
   or mutation in the test suite.
6. Update the user documentation when behavior changes.

Do not add a raw HTTP escape hatch, an MCP server, a daemon, a binary publication
workflow, a plaintext secret store, or examples for autonomous use.

## Write clear documentation

Address the reader as "you." Use active voice and sentence-case headings. Put a
condition before the action that depends on it. Use numbered lists for procedures.
Cut words that do not add meaning, avoid stale phrases, and prefer familiar short
words when they are precise.

These rules follow George Orwell's
[plain-language guidance](https://www.orwellfoundation.com/the-orwell-foundation/orwell/essays-and-other-works/politics-and-the-english-language/)
and the [Google developer documentation style guide](https://developers.google.com/style/highlights).

## Verify the change

Run:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --features write -- -D warnings
cargo test --locked --all-targets
cargo test --locked --all-targets --features write
cargo build --locked --release
scripts/check-read-only-binary.sh target/release/avanzarr
cargo build --locked --release --features write
npx --yes @redocly/cli@2.46.0 lint --config redocly.yaml docs/avanza-api.openapi.yaml
git diff --check
```

The tests must not contact Avanza. Local loopback servers are allowed for synthetic
transport fixtures.

Use a Conventional Commit subject, such as `fix: reject ambiguous route values`.
Explain the evidence, risk, and verification in the pull request.

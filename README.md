# Avanzarr

Avanzarr is an unofficial, source-only Rust CLI for researching Avanza's
undocumented web interface. It offers commands for human tasks such as checking
positions, finding an instrument, reviewing an order, and managing a watchlist.

Avanza does not publish or support this interface. It can change without notice.
Write commands can move money or place real orders. Read the
[disclaimer](DISCLAIMER.md) before you use the project. Do not use Avanzarr with
autonomous systems.

## Build the read-only CLI

You need Rust 1.88 or later and an operating-system credential store.

```bash
git clone https://github.com/smarzola/avanzarr.git
cd avanzarr
cargo build --locked --release --target-dir target/read-only
./target/read-only/release/avanzarr capabilities
```

The default build contains read commands only. The project does not publish
executables, packages, or containers. Build the source revision that you have
reviewed. The examples below use `avanzarr` for brevity. Replace it with
`./target/read-only/release/avanzarr` unless you have put that reviewed executable
on your `PATH`.

## Start with common tasks

```bash
avanzarr accounts list
avanzarr overview
avanzarr positions list --account "Long-term ISK"
avanzarr transactions list --from 2026-08-01 --to 2026-08-09
avanzarr instruments search VOLV-B --type stock
avanzarr stocks quote VOLV-B
avanzarr orders list
avanzarr watchlists list
```

Commands accept names, tickers, and ISINs where Avanzarr can resolve them
without guessing. If a name is ambiguous, Avanzarr stops and lists the matching
identifiers. See the [CLI guide](docs/cli.md) for exact reference prefixes,
output formats, downloads, streams, and every command group.

## Authenticate

Avanzarr supports interactive BankID and locally generated TOTP codes. It stores
credentials and sessions in the operating-system credential store. It never
accepts passwords, TOTP seeds, cookies, or security tokens as command arguments.

```bash
avanzarr auth totp configure
avanzarr auth totp login
avanzarr auth bankid
avanzarr auth status
```

Read the [authentication guide](docs/authentication.md) before you provision a
profile.

## Build with write commands

If you need write commands, opt in when you compile:

```bash
cargo build --locked --release --features write --target-dir target/read-write
./target/read-write/release/avanzarr capabilities
```

The write build adds 16 typed commands for orders, stop-loss orders, watchlists,
fund trades, monthly savings, and price alerts. It does not add confirmations,
transaction limits, approval rules, or strategy controls. You are responsible
for every command that you run.

## Project documents

- [CLI guide](docs/cli.md)
- [Authentication and credential storage](docs/authentication.md)
- [Unofficial API wire research](docs/avanza-api.md)
- [OpenAPI 3.1 research contract](docs/avanza-api.openapi.yaml)
- [Security policy](SECURITY.md)
- [Disclaimer](DISCLAIMER.md)
- [Contributing guide](CONTRIBUTING.md)
- [Upstream notices](THIRD_PARTY_NOTICES.md)

## License

Original work is licensed under the [Apache License 2.0](LICENSE). The research
builds on MIT-licensed upstream projects listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

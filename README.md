# Avanzarr

Avanzarr is an unofficial, source-only Rust CLI for research into Avanza's
undocumented web API. It provides fixed commands for the operations recorded in
this repository's OpenAPI specification.

Avanza does not publish or support this interface. Routes and authentication
flows can change without notice. Write operations can move money or place real
orders. Read the [disclaimer](DISCLAIMER.md) before you use the project. Do not
use it with autonomous systems.

## Build the read-only CLI

The default build omits all 16 operations marked as mutations. You need Rust
1.88 or later and an operating-system credential store.

```bash
git clone https://github.com/smarzola/avanzarr.git
cd avanzarr
cargo build --locked --release
./target/release/avanzarr capabilities
```

The project does not publish prebuilt executables, packages, or containers.
Build it from the reviewed source revision that you intend to run.

## Inspect and call an operation

Use the OpenAPI operation ID as the command's operation name:

```bash
avanzarr api list
avanzarr api describe getStock
avanzarr api call getStock --param orderbookId=12345
```

`api list`, `api describe`, and `capabilities` return JSON. See the
[CLI guide](docs/cli.md) for request bodies, output files, response types, and
exit behavior.

## Authenticate

Avanzarr supports interactive BankID and locally generated TOTP codes. It stores
credentials and sessions in the operating-system credential store. It does not
accept passwords, TOTP seeds, cookies, or security tokens as command arguments.

```bash
avanzarr auth totp configure
avanzarr auth totp login
avanzarr auth bankid
avanzarr auth status
```

Read the [authentication guide](docs/authentication.md) before you provision a
profile.

## Build with write operations

You must opt in at compile time:

```bash
cargo build --locked --release --features write
./target/release/avanzarr capabilities
```

The write build includes all 16 researched mutations. It does not add
confirmations, transaction limits, approval rules, or strategy controls. If you
compile this mode, you are responsible for every command you run.

## Research and project documents

- [CLI guide](docs/cli.md)
- [Authentication and credential storage](docs/authentication.md)
- [Unofficial API wire specification](docs/avanza-api.md)
- [OpenAPI 3.1 specification](docs/avanza-api.openapi.yaml)
- [Security policy](SECURITY.md)
- [Disclaimer](DISCLAIMER.md)
- [Contributing guide](CONTRIBUTING.md)
- [Upstream notices](THIRD_PARTY_NOTICES.md)

## License

Original work is licensed under the [Apache License 2.0](LICENSE). The research
builds on MIT-licensed upstream projects listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

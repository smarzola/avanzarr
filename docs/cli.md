# CLI guide

This guide describes the Avanzarr command line. The CLI calls only the fixed
Avanza origin and operations compiled from `avanza-api.openapi.yaml`. It has no
raw URL, path, method, header, or cookie command.

## Choose a build mode

Build the default read-only executable:

```bash
cargo build --locked --release
```

This build exposes 48 callable operations and no mutations. Eight internal
authentication operations are implemented through dedicated `auth` commands and
do not appear under `api`.

If you need the researched mutations, build a separate write-enabled executable:

```bash
cargo build --locked --release --features write
```

This build exposes 64 callable operations, including 16 mutations. The feature
changes the compiled operation registry. There is no runtime switch that can add
writes to a read-only executable.

Run `avanzarr capabilities` to verify the executable before you use it.

## Discover operations

List every callable operation as JSON:

```bash
avanzarr api list
```

Describe one operation:

```bash
avanzarr api describe getStock
```

The description includes its method, fixed path template, access class,
parameters, request-body requirements, evidence level, and mutation status.

## Call an operation

Pass each path, query, or declared header parameter as `NAME=VALUE`:

```bash
avanzarr api call getStock --param orderbookId=12345
```

Repeat `--param` for array parameters:

```bash
avanzarr api call getTransactions \
  --param from=2026-01-01 \
  --param to=2026-01-31 \
  --param accountIds=account-a \
  --param accountIds=account-b
```

Avanzarr percent-encodes dynamic path segments and rejects values that could
change the fixed route. It rejects unknown parameters and missing required
parameters before it sends a request.

### Send a JSON body

Store the body in a file:

```bash
cat > search.json <<'JSON'
{"query":"volvo","searchFilter":{"types":["STOCK"]},"pagination":{"from":0,"size":10}}
JSON
avanzarr api call searchInstruments --body search.json
```

Use `-` to read the body from standard input:

```bash
printf '%s\n' '{"query":"volvo","searchFilter":{"types":["STOCK"]},"pagination":{"from":0,"size":10}}' |
  avanzarr api call searchInstruments --body -
```

The input must be valid JSON and no larger than 1 MiB. The CLI sends a body only
when the OpenAPI operation declares one.

Before you call a mutation, inspect it with `api describe` and read its schema in
the [OpenAPI specification](avanza-api.openapi.yaml). A successful write can take
effect even if the connection fails before the CLI receives the response. Do not
blindly retry a mutation.

## Handle responses

Avanzarr applies these output rules:

| Response | Behavior |
|---|---|
| JSON | Validate it, format it with indentation, and add a final newline. |
| Text | Preserve the response bytes. |
| Empty | Write nothing and exit successfully. |
| Binary | Preserve the bytes. Require `--output` when standard output is a terminal. |
| Server-sent events | Forward each event as it arrives until the stream ends. |

Non-streaming responses are limited to 32 MiB. Server-sent event streams are not
size-limited because they can remain open.

Write any response to a file with `--output`:

```bash
avanzarr api call downloadContractNote \
  --param urlParameterId=ACCOUNT \
  --param noteId=NOTE \
  --output note.pdf
```

The command refuses to replace an existing file. Add `--force` to replace it.
Avanzarr writes to a temporary file in the destination directory and publishes
the result atomically only after the response ends successfully. This also means
an SSE output file does not appear at its final path until the stream ends.

## Use profiles

The default credential-store profile is `default`. Choose another profile with a
global option:

```bash
avanzarr --profile research auth status
avanzarr --profile research api call getAccountOverview
```

You can also set `AVANZARR_PROFILE`. The profile name is not secret. It may contain
1-64 ASCII letters, digits, hyphens, or underscores.

## Generate completions

Generate completion code for Bash, Elvish, Fish, PowerShell, or Zsh:

```bash
avanzarr completions zsh > _avanzarr
```

Load the file according to your shell's completion rules.

## Interpret exit status

- Exit `0`: the command completed successfully.
- Exit `1`: Avanzarr rejected the input, authentication failed, the server returned
  a non-success status, or local I/O failed.
- Exit `2`: command-line parsing failed.

Errors go to standard error. Avanzarr does not print server error bodies because
they can contain account data.

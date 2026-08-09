# CLI guide

Avanzarr groups commands by brokerage task. You do not need to know HTTP routes,
request fields, or internal operation names. Run `avanzarr --help` to see the
groups in your build, then run `avanzarr GROUP --help` to see its commands.

Avanzarr uses a fixed Avanza origin. It provides no command for custom URLs,
methods, headers, cookies, request maps, or JSON request bodies.

## Choose a build mode

To build the read-only executable, run:

```bash
cargo build --locked --release --target-dir target/read-only
./target/read-only/release/avanzarr capabilities
```

The default executable contains 48 researched reads and no mutation code.
The examples in this guide use `avanzarr` for brevity. Replace it with
`./target/read-only/release/avanzarr` unless you have put that reviewed executable
on your `PATH`.

If you need write commands, build a separate executable:

```bash
cargo build --locked --release --features write --target-dir target/read-write
./target/read-write/release/avanzarr capabilities
```

The write build adds 16 mutations. A read-only executable cannot enable them at
runtime. For write examples, use `./target/read-write/release/avanzarr` in place
of the bare command name.

## Complete common tasks

### Check accounts and positions

```bash
avanzarr accounts list
avanzarr overview
avanzarr positions list
avanzarr positions list --account "Long-term ISK"
```

`accounts list` shows the names and references that other commands accept.
Avanzarr never chooses an account merely because it is the only result.

### Review transactions and performance

```bash
avanzarr transactions list \
  --from 2026-08-01 \
  --to 2026-08-09 \
  --account "Long-term ISK" \
  --limit 100

avanzarr performance values \
  --account account-encrypted:ENCRYPTED_ID \
  --date 2026-08-01 \
  --date 2026-08-09

avanzarr performance chart \
  --account account-scrambled:SCRAMBLED_ID \
  --period one-month
```

You can repeat `--account` and `--date`. Performance commands require their
specific opaque account references because the researched account lists do not
expose a safe mapping for those identifiers.

### Find and inspect instruments

```bash
avanzarr instruments search VOLV-B --type stock
avanzarr stocks show VOLV-B
avanzarr stocks quote VOLV-B
avanzarr stocks depth orderbook:5247
avanzarr stocks chart VOLV-B --period one-month
avanzarr stocks compare VOLV-B VOLV-A --period one-year
avanzarr funds show instrument:FUND_ID
avanzarr etfs show instrument:ETF_ID
```

The instrument groups are `instruments`, `stocks`, `certificates`, `warrants`,
`etfs`, and `funds`. Their help lists the views supported for each type.

### Review orders and savings

```bash
avanzarr orders list
avanzarr orders show ORDER_ID --account "Long-term ISK"
avanzarr stop-loss list
avanzarr savings list
avanzarr watchlists list
avanzarr alerts list VOLV-B
```

To validate an exchange order and estimate its fee without placing it, run:

```bash
avanzarr orders preview \
  --account "Long-term ISK" \
  --instrument VOLV-B \
  --side buy \
  --price 300 \
  --quantity 10 \
  --isin SE0000115446 \
  --currency SEK \
  --market XSTO
```

### Use the other read groups

The remaining groups cover these tasks:

| Group | Task |
|---|---|
| `credit show credited` | Show credited account information. |
| `deals list` | List completed deals. |
| `ideas list` and `ideas show` | Browse inspiration collections. |
| `insights show` | Show an account insights report. |
| `offers list` | List current customer offers. |
| `contract-notes download` | Save one contract-note PDF. |
| `streams` | Follow order-depth, order, or stop-loss events. |

## Use exact references

Avanzarr accepts an exact account name, ticker, ISIN, or numeric identifier when
the available data makes the match unique. It rejects a partial or ambiguous
match and prints candidates. It never falls back to the sole search result.

If you already know an opaque identifier, use its prefix:

| Prefix | Meaning |
|---|---|
| `orderbook:ID` | Tradable instrument orderbook. |
| `instrument:ID` | General instrument record. |
| `account:ID` | Trading account. |
| `account-url:ID` | Account reference used by positions and documents. |
| `account-encrypted:ID` | Account reference used by dated values. |
| `account-scrambled:ID` | Account reference used by performance charts. |

Do not substitute one account reference type for another. The command help names
the required type.

## Choose an output format

By default, Avanzarr prints tables for lists and labeled fields for one item.
Core views use stable, task-specific columns. Less understood responses use a
generic table or labeled sections so the CLI does not invent field meanings.

To receive machine-readable output, add the global `--json` option:

```bash
avanzarr --json positions list --account "Long-term ISK"
```

Structured commands return one JSON object and a final newline:

```json
{
  "schema_version": 1,
  "kind": "positions",
  "experimental": true,
  "source": {}
}
```

The envelope fields are the CLI contract. When `experimental` is `true`,
`source` mirrors an undocumented Avanza response and can change without notice.
Do not treat its current shape as stable.

## Download a contract note

Provide an explicit PDF path:

```bash
avanzarr contract-notes download NOTE_ID \
  --account "Long-term ISK" \
  --output note.pdf
```

Avanzarr refuses to replace an existing file. Add `--force` if you intend to
replace it. The CLI writes a temporary file in the destination directory and
publishes the final path only after a complete successful response. With
`--json`, it prints the path, byte count, and content type in the standard
envelope.

## Follow an event stream

```bash
avanzarr streams depth VOLV-B
avanzarr streams orders --after LAST_EVENT_ID
avanzarr streams stop-loss
```

Human output uses one concise line per server-sent event. With `--json`, the CLI
prints one versioned JSON object per line. Treat this mode as NDJSON, not as one
JSON document. Avanzarr flushes each event as it arrives and limits one event to
1 MiB.

## Use write commands

The `write` build adds these commands:

- `orders place`, `orders update`, and `orders cancel`
- `stop-loss create`, `stop-loss update`, and `stop-loss cancel`
- `watchlists add` and `watchlists remove`
- `funds buy` and `funds sell`
- `savings create`, `savings pause`, `savings resume`, and `savings delete`
- `alerts create` and `alerts delete`

Every command uses typed flags. Run its `--help` before you act. For example:

```bash
avanzarr orders place \
  --account "Long-term ISK" \
  --instrument VOLV-B \
  --side buy \
  --price 300 \
  --quantity 10
```

When you create a monthly saving, Avanzarr asks for the external clearing and
account number in a hidden terminal prompt. It never accepts that value as a
command argument. Fund percentages must total 100, and the debit day must come
before the fund purchase day.

The write build adds no confirmation prompt, limit, approval rule, or strategy
control. A successful request can take effect even if the connection fails
before the CLI receives the reply. Do not retry a write blindly. For stop-loss
and monthly-saving deletion, Avanzarr reads the collection again and reports
success only when it can prove that the target is absent. After you add or
remove a watchlist instrument, Avanzarr reads the watchlist again and reports
success only when it can prove the requested membership.

## Use profiles

The default credential-store profile is `default`. To use another profile, add
the global option:

```bash
avanzarr --profile research auth status
avanzarr --profile research overview
```

You can also set `AVANZARR_PROFILE`. A profile name may contain 1–64 ASCII
letters, digits, hyphens, or underscores. The name is not secret.

## Generate completions

Generate completion code for Bash, Elvish, Fish, PowerShell, or Zsh:

```bash
avanzarr completions zsh > _avanzarr
```

Load the file according to your shell's completion rules.

## Interpret exit status

- Exit `0` means the command completed successfully.
- Exit `1` means Avanzarr rejected the input, authentication failed, Avanza
  returned an error, or local I/O failed.
- Exit `2` means command-line parsing failed.

Errors go to standard error. Avanzarr does not print server error bodies because
they can contain account data.

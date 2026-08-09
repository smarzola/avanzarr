# Unofficial Avanza API wire specification

Status: research snapshot, 2026-08-09. This is not an official Avanza API.

Machine-readable companion: [OpenAPI 3.1 specification](avanza-api.openapi.yaml).

Avanza does not publish or support this interface. The contract below is
reverse-engineered from open-source clients and a small set of anonymous,
read-only live probes. Any route, field, authentication step, or response type
can change without notice. Trading calls affect real money.

## Evidence and confidence

The labels in this document mean:

- **Live**: an anonymous GET returned HTTP 200 and JSON on 2026-08-09.
- **Current source**: present in a client updated in 2026, but not exercised
  against an authenticated account for this research.
- **Corroborated**: independently present in at least two clients.
- **Legacy source**: present only in an older implementation or an old route
  family such as `/_mobile`; availability is unknown.

The source snapshots are pinned so later drift can be audited:

| Source | Revision | Date | Used for |
|---|---|---:|---|
| [Qluxzz/avanza](https://github.com/Qluxzz/avanza/tree/05ef5c1dfb85583f33987c9723a7064c77c3fcbe) | `05ef5c1` | 2026-03-28 | TOTP auth, broad REST inventory, response models |
| [fhqvst/avanza](https://github.com/fhqvst/avanza/tree/858772175db425fe594c4110f98f8af991e7c9b3) | `8587721` | 2023-08-26 | Original client, TOTP cookie handoff, Bayeux/WebSocket protocol |
| [shaglund/go-avanza](https://github.com/shaglund/go-avanza/tree/4e19d3e4ec4efbccef2b19d302a3eb18e792804b) | `4e19d3e` | 2026-07-13 | Corroborating TOTP, accounts, and Bayeux/WebSocket behavior |
| [vmorsell/avanza-sdk-go](https://github.com/vmorsell/avanza-sdk-go/tree/43f39025751c05ff73a85e708dadee4bfa9da2ca) | `43f3902` | 2026-07-05 | BankID, current REST routes, SSE, request/response types |

The Qluxzz project explicitly derives from `fhqvst/avanza`. The shaglund
client also credits it. The vmorsell client is a separate, more recent
web-client reverse engineering effort.

Key evidence files are Qluxzz's [REST/auth implementation](https://github.com/Qluxzz/avanza/blob/05ef5c1dfb85583f33987c9723a7064c77c3fcbe/avanza/avanza.py)
and [route inventory](https://github.com/Qluxzz/avanza/blob/05ef5c1dfb85583f33987c9723a7064c77c3fcbe/avanza/constants.py),
fhqvst's [client and Bayeux implementation](https://github.com/fhqvst/avanza/blob/858772175db425fe594c4110f98f8af991e7c9b3/lib/index.js),
shaglund's [TOTP client](https://github.com/shaglund/go-avanza/blob/4e19d3e4ec4efbccef2b19d302a3eb18e792804b/avanza/auth/client.go),
and vmorsell's [BankID flow](https://github.com/vmorsell/avanza-sdk-go/blob/43f39025751c05ff73a85e708dadee4bfa9da2ca/auth/auth.go),
[session transport](https://github.com/vmorsell/avanza-sdk-go/blob/43f39025751c05ff73a85e708dadee4bfa9da2ca/client/client.go),
and [current endpoint overview](https://github.com/vmorsell/avanza-sdk-go/tree/43f39025751c05ff73a85e708dadee4bfa9da2ca#public-market-data-no-authentication).

## Protocol baseline

| Item | Contract |
|---|---|
| Origin | `https://www.avanza.se` |
| REST encoding | JSON requests and responses unless noted otherwise |
| Session | One persistent, redirect-capable cookie jar per authenticated identity |
| CSRF | Send `X-SecurityToken: <token>` when a token is available |
| Content negotiation | `Accept: application/json, text/plain, */*`; JSON writes use `Content-Type: application/json` |
| Path values | Treat every ID as an opaque string and percent-encode each path segment |
| Errors | Treat every non-2xx response as failure; error JSON is not stable |
| Empty success | Some mutations return a successful status with an empty body |
| Binary success | Contract notes return PDF bytes, not JSON |

Browser-like `Origin`, `Referer`, language, and user-agent headers appear in
some clients. They may be operationally necessary for individual routes, but
they are observed frontend behavior rather than a stable API contract.

## Authentication

Two login mechanisms are represented in 2026 clients. Implement them as
separate strategies that both populate one common `AuthenticatedSession`.
Do not assume that every Avanza account has both mechanisms enabled.

An authenticated session consists of:

- the complete cookie jar set by Avanza;
- a CSRF/security token, normally the `AZACSRF` cookie value for BankID or the
  `X-SecurityToken` response header for TOTP;
- optionally `authenticationSession`, `pushSubscriptionId`, and `customerId`
  when the selected login flow returns them.

Never log passwords, TOTP secrets or codes, QR payloads, cookies, security
tokens, transaction IDs, login paths, personal identity numbers, or raw
authentication responses. If a client persists credentials or session data,
it should use the operating-system credential store without a plaintext
fallback.

### BankID QR flow

Confidence: **current source**. The current BankID client describes this as its
only authentication mechanism. This research did not start a real BankID
transaction. The session-info route was verified anonymously on 2026-08-09;
it returned HTTP 200 and the documented logged-out JSON shape.

```mermaid
sequenceDiagram
    participant C as Client
    participant A as www.avanza.se
    participant U as User / BankID
    C->>A: GET / (seed cookie jar)
    C->>A: POST /_api/authentication/v2/sessions/bankid
    A-->>C: transactionId, expires, qrToken + cookies
    C-->>U: Render qrToken
    loop While OUTSTANDING_TRANSACTION
        C->>A: POST .../bankid/collect {}
        A-->>C: state, hintCode, hint, rfa
        opt QR must rotate
            C->>A: POST .../bankid/restart {}
            A-->>C: new qrToken
            C-->>U: Replace displayed QR
        end
    end
    A-->>C: COMPLETE + logins[]
    C->>A: GET selected login.loginPath
    C->>A: GET /handla/order.html
    C->>A: GET /_api/authentication/session/info/session
    A-->>C: user.loggedIn, securityToken, push metadata + cookies
```

#### BankID endpoints

| Method | Path | Request | Success response |
|---|---|---|---|
| `GET` | `/` | none | HTML ignored; establishes initial cookies such as persistence/routing cookies |
| `POST` | `/_api/authentication/v2/sessions/bankid` | `{"method":"QR_START","returnScheme":"NULL"}` | `200` or `202`; `BankIDStartResponse` |
| `POST` | `/_api/authentication/v2/sessions/bankid/restart` | `{}` | `200` or `202`; refreshed `BankIDStartResponse` |
| `POST` | `/_api/authentication/v2/sessions/bankid/collect` | `{}` | `200` or `202`; `BankIDCollectResponse` |
| `GET` | `{loginPath}` | none | Selects a customer/login and sets session cookies |
| `GET` | `/handla/order.html` | none | HTML ignored; primes additional trading-session cookies |
| `GET` | `/_api/authentication/session/info/session` | none | **Live anonymous**; `SessionInfo`; use to verify `user.loggedIn == true` |

`BankIDStartResponse`:

```json
{
  "transactionId": "opaque string",
  "expires": "opaque timestamp/string",
  "qrToken": "sensitive QR payload"
}
```

`BankIDCollectResponse` has this stable observed envelope:

```json
{
  "name": "string",
  "transactionId": "opaque string",
  "state": "OUTSTANDING_TRANSACTION | COMPLETE | FAILED",
  "hintCode": "string",
  "hint": "string",
  "rfa": "string",
  "identificationNumber": "sensitive string",
  "logins": [
    {
      "customerId": "opaque string",
      "username": "sensitive string",
      "accounts": [{"accountName": "string", "accountType": "string"}],
      "loginPath": "/server-returned/relative/path"
    }
  ],
  "recommendedTargetCustomers": [],
  "poa": {"letters": []}
}
```

When multiple `logins` are returned, the caller must choose one explicitly.
Do not silently choose element zero. Accept `loginPath` only if it is a
same-origin relative path; do not follow an absolute or cross-origin value.

`SessionInfo`:

```json
{
  "invalidSessionId": "string",
  "user": {
    "loggedIn": true,
    "greetingName": "string",
    "pushSubscriptionId": "opaque string",
    "pushBaseUrl": "string",
    "securityToken": "sensitive string",
    "company": false,
    "minor": false,
    "start": false,
    "customerGroup": "string",
    "id": "opaque string"
  }
}
```

The current implementation observes `csid`, `cstoken`, and `AZACSRF` as
essential cookies for authenticated SSE. It mirrors the `AZACSRF` value in the
`X-SecurityToken` header. Preserve every other cookie too; cookie names and
roles are not a stable public contract.

### Username/password + TOTP flow

Confidence: **corroborated current source**. It appears in both Qluxzz and
shaglund 2026 snapshots and in the older source client. It was not exercised
with credentials for this research.

```mermaid
sequenceDiagram
    participant C as Client
    participant A as www.avanza.se
    C->>A: POST /_api/authentication/sessions/usercredentials
    A-->>C: twoFactorLogin + AZAMFATRANSACTION cookie
    C->>A: POST /_api/authentication/sessions/totp (same cookie jar)
    A-->>C: login metadata + X-SecurityToken + session cookies
    C->>A: API request + cookies + X-SecurityToken
```

#### TOTP endpoints

| Method | Path | Request | Success response |
|---|---|---|---|
| `POST` | `/_api/authentication/sessions/usercredentials` | `UserCredentialsRequest` | Either `twoFactorLogin`, or a direct `successfulLogin` |
| `POST` | `/_api/authentication/sessions/totp` | `TOTPRequest`, using the same cookie jar | `TOTPLoginResponse`; `X-SecurityToken` response header |

```json
{
  "username": "sensitive string",
  "password": "sensitive string",
  "maxInactiveMinutes": 1440
}
```

`maxInactiveMinutes` is observed as an integer from 30 through 1440. A client
may request less, and must not claim that the server guarantees the requested
lifetime.

The first response normally contains:

```json
{
  "twoFactorLogin": {
    "transactionId": "opaque string",
    "method": "TOTP"
  }
}
```

It also sets an `AZAMFATRANSACTION` cookie. Cookie continuity between the two
POSTs is mandatory. The older JavaScript client had to copy this cookie
explicitly because its HTTP helper had no cookie jar; a normal cookie jar is
preferred.

```json
{
  "method": "TOTP",
  "totpCode": "six digit string"
}
```

The code used by the clients is standard RFC 6238 TOTP with HMAC-SHA1 and a
30-second step. Accept a one-time code directly so applications do not need to
store the TOTP seed. If generating from a seed, keep it only in protected
memory and consider one bounded retry after the next time window on a 401.

The successful TOTP response is observed as:

```json
{
  "authenticationSession": "opaque string",
  "pushSubscriptionId": "opaque string",
  "customerId": "opaque string",
  "registrationComplete": true
}
```

For subsequent requests, preserve the cookie jar and send
`X-SecurityToken`. The older JavaScript client also sends
`X-AuthenticationSession`; the newer Python client succeeds using the cookie
jar plus `X-SecurityToken`. Supporting the additional header when the value is
available is reasonable, but it must not replace cookies.

### Expiry and reauthentication

- Consider a session expired on `401`, `403`, missing required cookies, or
  `SessionInfo.user.loggedIn != true`.
- BankID needs human presence; surface `ReauthenticationRequired` rather than
  retrying mutations or starting a hidden login flow.
- TOTP clients commonly reauthenticate one minute before their requested
  inactivity timeout. That is client behavior, not a server guarantee.
- Never retry a trading mutation automatically after a timeout or ambiguous
  transport failure. Reauthenticate, then reconcile using order reads.
- No logout endpoint was identified. Dropping the local cookies/tokens only
  disconnects the client; it is not evidence of server-side session revocation.

## REST endpoint inventory

The sections below separate public reads, session reads, and mutations.
Avanzarr includes mutations only when compiled with its `write` feature. The
public CLI maps these routes to typed brokerage tasks. It does not expose the
operation names, raw parameters, or raw request bodies listed in this research.

### Public market data

These routes are presented as public by the current vmorsell source. The four
marked **Live** were also probed anonymously on 2026-08-09.

| Evidence | Method | Path | Inputs | Response summary |
|---|---|---|---|---|
| Current source | `POST` | `/_api/search/filtered-search` | `SearchRequestBody` | Search hits, facets, pagination |
| **Live** | `GET` | `/_api/market-guide/stock/{orderbookId}` | path ID | Stock, listing, marketplace, quote, key indicators |
| Current source | `GET` | `/_api/market-guide/certificate/{orderbookId}` | path ID | Certificate overview |
| Current source | `GET` | `/_api/market-guide/warrant/{orderbookId}` | path ID | Warrant overview |
| Current source | `GET` | `/_api/market-guide/stock/{orderbookId}/details` | path ID | Company, ownership, dividends, exposure, terms |
| Current source | `GET` | `/_api/market-guide/certificate/{orderbookId}/details` | path ID | Issuer, leverage, documents, collateral/terms |
| Current source | `GET` | `/_api/market-guide/warrant/{orderbookId}/details` | path ID | Issuer, documents, order book, terms |
| **Live** | `GET` | `/_api/market-guide/stock/{orderbookId}/quote` | path ID | Quote object |
| **Live** | `GET` | `/_api/market-guide/stock/{orderbookId}/orderdepth` | path ID | `receivedTime`, depth `levels` |
| Current source | `GET` | `/_api/market-guide/stock/{orderbookId}/marketplace` | path ID | Venue state and schedule |
| Current source | `GET` | `/_push/market-offhours-price/latest/{orderbookId}` | path ID | Optional pre/post-market quote |
| **Live** | `GET` | `/_api/price-chart/stock/{orderbookId}?timePeriod={period}` | path ID, period | OHLC, metadata, date range, previous close |
| Current source | `GET` | `/_api/price-chart/stock/{orderbookId}/compare/{compareOrderbookId}?timePeriod={period}` | two IDs, period | Comparison OHLC |
| Current source | `GET` | `/_api/price-chart/marketmaker/{orderbookId}?timePeriod={period}` | path ID, period | OHLC plus market-maker bid/ask samples |
| Current source | `GET` | `/_api/market-guide/news/{orderbookId}` | path ID | News articles |
| Current source | `GET` | `/_api/market-guide/forum/{orderbookId}` | path ID | Forum posts |

The anonymous live probes returned these top-level shapes:

| Route | Top-level fields |
|---|---|
| stock | `orderbookId`, `name`, `isin`, `instrumentId`, `sectors`, `tradable`, `listing`, `marketPlace`, `historicalClosingPrices`, `keyIndicators`, `quote`, `type` |
| quote | `buy`, `sell`, `last`, `highest`, `lowest`, `change`, `changePercent`, `spread`, `timeOfLast`, `totalValueTraded`, `totalVolumeTraded`, `updated`, `volumeWeightedAveragePrice`, `isRealTime` |
| order depth | `receivedTime`, `levels` |
| stock chart | `ohlc`, `metadata`, `from`, `to`, `previousClosingPrice` |

### Authenticated account and trading reads

| Evidence | Method | Path | Inputs | Response summary |
|---|---|---|---|---|
| Current source | `GET` | `/_api/account-overview/overview/categorizedAccounts` | none | Categories, accounts, loans |
| Current source | `GET` | `/_api/trading-critical/rest/accounts` | none | Trading accounts and balances |
| Current source | `GET` | `/_api/position-data/positions/{urlParameterId}` | account URL parameter ID | Positions and cash positions |
| Qluxzz current source | `GET` | `/_api/position-data/positions` | none | Positions for all accounts |
| Current source | `GET` | `/_api/transactions/list` | transaction query | Transactions and applied filter |
| Current source | `POST` | `/_api/account-performance/aggregatedAccountsValues` | encrypted account IDs and dates | Dated account values |
| Current source | `GET` | `/_api/trading/rest/orders` | none | Stock, fund, and cancelled orders |
| Current source | `GET` | `/_api/trading-critical/rest/order/find` | `orderId`, `cAccountId` query | One order |
| Current source | `GET` | `/_api/trading-critical/rest/orderbook/{orderbookId}` | path ID | Tick sizes, features, validity dates |
| Current source | `GET` | `/_api/trading-critical/rest/marketdata/{orderbookId}` | path ID | Quote, depth, recent trades |
| Current source | `GET` | `/_api/trading/stoploss/` | none | Active stop-loss orders |
| Current source | `GET` | `/_api/trading/stoploss/{accountUrlParameterId}/{stoplossOrderId}` | two path IDs | One stop-loss order |

The current source labels several market routes public but does not label the
`trading-critical` orderbook and market-data routes public. Treat those two as
session routes until an anonymous probe proves otherwise.

### Authenticated mutations

| Method | Path | Body | Semantic success |
|---|---|---|---|
| `POST` | `/_api/trading-critical/rest/order/validation/validate` | `ValidateOrderRequest` | all returned validation objects inspected |
| `POST` | `/_api/trading/preliminary-fee/preliminaryfee` | `PreliminaryFeeRequest` | fee response decoded |
| `POST` | `/_api/trading-critical/rest/order/new` | `PlaceOrderRequest` | `orderRequestStatus == "SUCCESS"` |
| `POST` | `/_api/trading-critical/rest/order/modify` | `ModifyOrderRequest` | `orderRequestStatus == "SUCCESS"` |
| `POST` | `/_api/trading-critical/rest/order/delete` | `DeleteOrderRequest` | `orderRequestStatus == "SUCCESS"` |
| `POST` | `/_api/trading/stoploss/new` | `PlaceStopLossRequest` | `status == "SUCCESS"` |
| `POST` | `/_api/trading/stoploss/modify` | `ModifyStopLossRequest` | `status == "SUCCESS"` |
| `DELETE` | `/_api/trading/stoploss/{accountId}/{stoplossOrderId}` | none | HTTP 200; reconcile by readback |

Validation and fee calculation are read-like POSTs, but they still expose
sensitive account/order intent and require a session. Before a real order,
perform validation and fee calculation, show the normalized order and fees to
the user, obtain confirmation, submit once, then read the resulting order.

### Additional routes from Qluxzz

These broaden the known surface, but were not corroborated by the current
BankID client or live-tested in this research. Treat all as **current source,
availability unknown**; `/_mobile` and `/_cqbe` routes carry extra drift risk.

#### Reads

| Method | Path | Purpose / inputs |
|---|---|---|
| `POST` | `/_api/account-performance/overview/chart/accounts/timeperiod` | performance chart; `{scrambledAccountIds, timePeriod}` |
| `GET` | `/_api/superloan/creditinfo/{creditType}` | credit information; `credited` or `uncredited` |
| `GET` | `/_api/watchlist/watchlist` | watchlists |
| `GET` | `/_api/fund-guide/guide/{fundId}` | fund details |
| `GET` | `/_api/market-guide/stock/{instrumentId}/analysis` | stock analysis |
| `POST` | `/_api/insights-development/insights` | `{timePeriod, accountIds}` |
| `GET` | `/_mobile/marketing/inspirationlist/` | list inspiration lists |
| `GET` | `/_mobile/marketing/inspirationlist/{listId}` | one inspiration list |
| `GET` | `/_api/trading/rest/deals` | active/recent deals |
| `GET` | `/_mobile/transfer/monthly-savings/` | all monthly savings |
| `GET` | `/_mobile/transfer/monthly-savings/{accountId}` | account monthly savings |
| `GET` | `/_api/contract-notes/documents/{urlParameterId}/{noteId}/note.pdf` | contract-note PDF |
| `GET` | `/_cqbe/marketing/service/alert/{orderbookId}` | price alerts |
| `GET` | `/_api/customer-offer/currentoffers/` | current offers |

The generic market-guide routes observed by Qluxzz are
`/_api/market-guide/{instrumentType}/{instrumentId}` and the same path with
`/details`. Its ETF exception uses `/_api/market-etf/{instrumentId}/details`.

#### Mutations

| Method | Path | Purpose / body |
|---|---|---|
| `POST` | `/_api/watchlist/watchlist/add/{watchlistId}/{instrumentId}` | add to watchlist; empty body |
| `POST` | `/_api/watchlist/watchlist/remove/{watchlistId}/{instrumentId}` | remove from watchlist; empty body |
| `POST` | `/_api/fund-guide/fund-order-page/buy` | `{orderbookId, accountId, amount}` |
| `POST` | `/_api/fund-guide/fund-order-page/sell` | `{orderbookId, accountId, volume}` |
| `POST` | `/_api/transfer/monthly-savings/{accountId}` | create monthly saving |
| `PUT` | `/_api/transfer/monthly-savings/{accountId}/{savingId}/pause` | pause saving |
| `PUT` | `/_api/transfer/monthly-savings/{accountId}/{savingId}/resume` | resume saving |
| `DELETE` | `/_api/transfer/monthly-savings/{accountId}/{savingId}/` | delete saving |
| `POST` | `/_cqbe/marketing/service/alert/{orderbookId}` | create price alert |
| `DELETE` | `/_cqbe/marketing/service/alert/{orderbookId}/{alertId}` | delete price alert |

Watchlist mutations are reported to return an empty HTTP 200 even when the
body cannot prove the requested state. Always read the watchlist back.

### Superseded and legacy route families

The fhqvst and shaglund clients contain the following older routes. Newer
clients have replaced most of them with the `/_api` routes above. Keep this
inventory for compatibility research, but do not make these the default
Avanzarr transport without a fresh probe.

| Method | Legacy path | Newer counterpart / note |
|---|---|---|
| `GET` | `/_mobile/account/positions` | `/_api/position-data/positions` |
| `GET` | `/_mobile/account/overview` | categorized-accounts or total-values endpoint |
| `GET` | `/_mobile/account/{accountId}/overview` | `/_api/account-overview/overview/account/{accountId}` in shaglund |
| `GET` | `/_api/account-performance/overview/total-values` | shaglund 2026 source; not present in the other current clients |
| `GET` | `/_api/account-overview/overview/account/{accountId}` | shaglund 2026 source; account-specific overview |
| `GET` | `/_mobile/account/dealsandorders` | split into `/_api/trading/rest/deals` and `/orders` |
| `GET` | `/_cqbe/market/my-company-events` | held-company dividends, splits, and other events |
| `GET` | `/_mobile/usercontent/watchlist` | `/_api/watchlist/watchlist` |
| `PUT`, `DELETE` | `/_api/usercontent/watchlist/{watchlistId}/orderbooks/{instrumentId}` | newer Qluxzz routes use two action-specific POST paths |
| `GET` | `/_mobile/market/{instrumentType}/{instrumentId}` | `/_api/market-guide/{instrumentType}/{instrumentId}` |
| `GET` | `/_mobile/market/search/{instrumentType}?limit={n}&query={query}` | `POST /_api/search/filtered-search` |
| `GET` | `/_cqbe/trading/marketdata/{orderbookId}` | `/_api/trading-critical/rest/marketdata/{orderbookId}` |
| `GET` | `/_mobile/order/{instrumentType}?orderbookId={orderbookId}` | current orderbook route uses the orderbook ID as a path value |
| `GET` | `/_mobile/market/orderbooklist/{commaSeparatedIds}?sort=name` | no current bulk counterpart found |
| `GET` | `/_mobile/chart/orderbook/{orderbookId}?timePeriod={period}` | `/_api/price-chart/stock/{orderbookId}` |
| `GET` | `/_mobile/account/transactions/{accountIdOrType}` | `/_api/transactions/list` |
| `POST`, `DELETE` | `/_api/order` | current trading-critical new/delete routes |
| `PUT` | `/_api/order/{instrumentType}/{orderId}` | current trading-critical modify route |

The old transaction category values are lowercase: `options`, `forex`,
`deposit-withdraw`, `buy-sell`, `dividend`, `interest`, and `foreign-tax`.

## Streaming

### SSE transport

Confidence: **current source**.

| Endpoint | Auth | Event name | Data |
|---|---|---|---|
| `GET /_push/order-depth-web-push/{orderbookId}` | session | `ORDER_DEPTH` | orderbook ID, bid/ask levels, market-maker level indexes |
| `GET /_push/trading/orders/` | session | `ORDER` | current order event |
| `GET /_push/trading/stoploss/` | session | `STOPLOSS` | stop-loss order event |

Required observed request behavior:

- `Accept: text/event-stream`;
- the authenticated cookies and `X-SecurityToken`;
- `aza-do-not-touch-session: true`;
- a route-appropriate same-origin `Referer`;
- `Last-Event-ID` on reconnect when the server supplied an event ID.

Parse standard SSE fields `event`, one or more `data` lines, `id`, and `retry`.
Do not impose the default 64 KiB line limit; the reference client allows 1
MiB. Reconnect only on transport errors and retryable statuses, with bounded
exponential backoff. Consumers must be told when events may have been missed.

### Bayeux over WebSocket

Confidence: **legacy/corroborated source**. Prefer SSE for newly implemented
channels when it covers the use case.

- URL: `wss://www.avanza.se/_push/cometd`
- Protocol: Bayeux 1.0 JSON arrays over WebSocket.
- Handshake: `channel=/meta/handshake`, connection types `websocket`,
  `long-polling`, `callback-polling`, and
  `ext.subscriptionId=<pushSubscriptionId>`.
- Connect: `channel=/meta/connect`, the returned `clientId`, and
  `connectionType=websocket`.
- Subscribe/unsubscribe through `/meta/subscribe` and `/meta/unsubscribe`.

Observed channel paths:

| Channel | Subscription key |
|---|---|
| `/quotes/{orderbookId}` | one orderbook ID |
| `/orderdepths/{orderbookId}` | one orderbook ID |
| `/trades/{orderbookId}` | one orderbook ID |
| `/brokertradesummary/{orderbookId}` | one orderbook ID |
| `/positions/{ids}` | account/orderbook composite used by the frontend; source clients disagree on exact construction |
| `/orders/{ids}` | account/order IDs; source clients disagree on exact construction |
| `/deals/{ids}` | account IDs |
| `/accounts/{id}` | account ID |

Because the older clients disagree on some private subscription keys, capture
them from the current first-party web client before implementing private
Bayeux channels.

## Core wire models

This section specifies request bodies needed to implement the current route
set. Unknown/null-friendly fields are kept as JSON values because the
first-party frontend varies them by instrument and order type.

### Search

```json
{
  "query": "investor",
  "searchFilter": {"types": ["STOCK"]},
  "screenSize": "DESKTOP",
  "originPath": "/hem/hem.html",
  "originPlatform": "PWA",
  "searchSessionId": "UUID",
  "pagination": {"from": 0, "size": 30}
}
```

Observed search types include `STOCK`, `FUND`, `BOND`, `OPTION`,
`FUTURE_FORWARD`, `CERTIFICATE`, `WARRANT`, `EXCHANGE_TRADED_FUND`, `INDEX`,
`PREMIUM_BOND`, `SUBSCRIPTION_OPTION`, `EQUITY_LINKED_BOND`, and `CONVERTIBLE`.
An empty type list means all types in the current client.

### Chart periods and resolutions

The current chart client sends lowercase values. Observed periods are `today`,
`one_week`, `one_month`, `three_months`, `six_months`, `this_year`, `one_year`,
and `infinity`. Other current sources also define `three_years` and
`five_years`; do not assume each route accepts every value.

Observed optional resolutions are `minute`, `two_minutes`, `five_minutes`,
`ten_minutes`, `thirty_minutes`, `hour`, `day`, `week`, `month`, and `quarter`.
The current price-chart response reports the resolution it selected and its
`availableResolutions`; prefer those server-advertised values on subsequent
requests.

### Transactions and aggregated values

`GET /_api/transactions/list` query parameters:

| Parameter | Required | Type | Notes |
|---|---:|---|---|
| `from` | yes | `YYYY-MM-DD` | inclusive interpretation not verified |
| `to` | yes | `YYYY-MM-DD` | must not precede `from` |
| `accountIds` | no | repeated string | account URL parameter IDs |
| `maxElements` | no | integer | bounded page/result size |
| `includeResult` | no | boolean | include settled P&L where available |
| `transactionTypes` | legacy variant | comma-separated enum | `DIVIDEND`, `BUY`, `SELL`, `WITHDRAW`, `DEPOSIT`, `UNKNOWN` |
| `isin` | legacy variant | string | instrument filter |

Aggregated values request:

```json
{
  "encryptedAccountIds": ["opaque-account-id"],
  "dates": ["2026-08-01", "2026-08-08"]
}
```

Response: an array of `{date, value}`, where `value` is a money object.

### Orders

`PlaceOrderRequest`:

```json
{
  "isDividendReinvestment": false,
  "requestId": "UUID",
  "orderRequestParameters": null,
  "price": 245.5,
  "volume": 10,
  "openVolume": null,
  "accountId": "opaque-trading-account-id",
  "side": "BUY",
  "orderbookId": "5247",
  "validUntil": "2026-08-10",
  "metadata": {
    "orderEntryMode": "STANDARD",
    "hasTouchedPrice": "false"
  },
  "condition": "NORMAL"
}
```

Observed sides are `BUY` and `SELL`. Current order conditions are `NORMAL` and
`FILL_OR_KILL`; Qluxzz additionally defines `FILL_AND_KILL`. Do not send an
unverified value merely because it exists in a client enum.

`ValidateOrderRequest` is the place-order body plus `isin`, `currency`, and
`marketPlace`. Its response contains `{valid: boolean}` objects named
`commissionWarning`, `employeeValidation`, `largeInScaleWarning`,
`orderValueLimitWarning`, `priceRampingWarning`, and `canadaOddLotWarning`.

`PreliminaryFeeRequest` uses strings for price and volume:

```json
{
  "accountId": "opaque-trading-account-id",
  "orderbookId": "5247",
  "price": "245.50",
  "volume": "10",
  "side": "BUY"
}
```

Its monetary response fields are also strings: `commission`, `marketFees`,
`totalFees`, `totalSum`, `totalSumWithoutFees`, `orderbookCurrency`, optional
`transactionTax`, `currencyExchangeFee`, and optional `campaign`.

Modify sends `orderId`, `price`, `volume`, `openVolume`, `accountId`,
`validUntil`, and `metadata`. Delete sends only `accountId` and `orderId`.
Place, modify, and delete respond with:

```json
{
  "orderRequestStatus": "SUCCESS | ERROR",
  "message": "string",
  "parameters": [],
  "orderId": "opaque string"
}
```

HTTP 200 is insufficient; inspect `orderRequestStatus`.

### Stop loss

```json
{
  "parentStopLossId": "0",
  "accountId": "opaque-trading-account-id",
  "orderBookId": "5247",
  "stopLossTrigger": {
    "type": "LESS_OR_EQUAL",
    "value": 230.0,
    "valueType": "MONETARY",
    "validUntil": "2026-09-09",
    "triggerOnMarketMakerQuote": false
  },
  "stopLossOrderEvent": {
    "type": "SELL",
    "price": 228.0,
    "volume": 10,
    "validDays": 1,
    "priceType": "MONETARY",
    "shortSellingAllowed": false
  }
}
```

The capital `B` in stop-loss `orderBookId` is intentional; normal order
requests use `orderbookId`. Trigger types are `LESS_OR_EQUAL` and
`MORE_OR_EQUAL`. Trigger/order value types are `MONETARY` and `PERCENTAGE`.
Create/modify responses use `{status, stoplossOrderId}` and require
`status == "SUCCESS"`.

### Price alerts

The source-observed create body is:

```json
{
  "price": 245.5,
  "validUntil": "2026-09-09",
  "notification": true,
  "email": false,
  "sms": false
}
```

### Monthly savings

The source-observed create body is:

```json
{
  "amount": 1000,
  "autogiro": {
    "dayOfMonth": 25,
    "externalClearingAndAccount": "sensitive external bank account"
  },
  "fundDistribution": {
    "dayOfMonth": 27,
    "fundDistributions": {"41567": 100}
  }
}
```

The clients require an amount of at least SEK 100, days from 1 through 31,
transfer day before purchase day, and allocation percentages totaling 100.
These are client-side observations, not a substitute for server validation.

## Identifier rules

Do not collapse these values into one `AccountId` type:

| Name | Use |
|---|---|
| `customerId` | authenticated customer identity |
| `account.id` / `accountId` | trading and order bodies |
| `urlParameterId` | positions, stop-loss lookup, and document paths |
| `scrambledAccountId` | performance chart requests in the Qluxzz client |
| `encryptedAccountId` | aggregated-value requests in the current vmorsell client |
| `instrumentId` | underlying instrument identity |
| `orderbookId` | listed/tradable instrument identity and most market routes |
| `orderId` | placed order identity |
| `stoplossOrderId` | stop-loss identity; sometimes contains `^` and must be path-escaped |

All are opaque strings even when they contain only digits in examples.

## Response conventions and drift handling

- Dates are commonly `YYYY-MM-DD`; date-times may be ISO strings or Unix epoch
  milliseconds. Type each field from observed evidence rather than guessing.
- Monetary values appear both as JSON numbers and decimal strings. Do not use
  binary floating point for money in the domain layer.
- Instrument-specific objects are not uniform. Preserve unknown fields and
  tolerate additions; fail or quarantine a response when a required field is
  removed or changes type.
- A nullable field and an absent field are distinct observations. Be tolerant
  on reads and deliberate on writes.
- Decode error bodies as raw bounded bytes first. Avanza error envelopes are
  inconsistent.
- Cap response bodies and SSE event lines to protect memory, while allowing
  the observed 1 MiB SSE line ceiling.
- PDF responses must be checked for both status and an appropriate content
  type before saving.

## Retry, rate, and mutation safety

No official rate-limit contract was found. One current client spaces requests
by at least 100 ms, but that is a conservative client default, not evidence of
a server quota.

- Rate-limit all traffic per session and use bounded concurrency.
- Honor `Retry-After` when supplied; otherwise use exponential backoff with
  jitter for `429` and transient `5xx` responses.
- Retry idempotent reads only. Never blindly retry order, stop-loss, fund-order,
  alert, watchlist, or monthly-saving mutations.
- A `requestId` is present on current stock-order bodies, but its server-side
  idempotency semantics are undocumented. Do not rely on it to make retries
  safe.
- On an ambiguous mutation result, mark the outcome `Unknown`, query current
  state using stable identifiers, and require operator resolution if the read
  cannot prove what happened.
- After every mutation, perform a readback when a read endpoint exists.

## Avanzarr capability boundary

The CLI exposes public and authenticated read tasks in every build. It includes
trading and account mutations only when compiled with `--features write`.

Compile-time inclusion is the only write gate. The CLI validates typed inputs
before transport and checks the documented semantic status fields for order and
stop-loss responses. After a stop-loss or monthly-saving deletion, it reads the
matching collection and reports success only when it can prove that the target
is absent. It also reads a watchlist after an add or remove request and reports
success only when it can prove the requested membership. Other writes do not
have a general readback. The CLI does not enforce a confirmation, fee preview,
or single-submission policy. The practices in the previous section remain
recommendations for a person using the write-enabled build.

## Known gaps

- No authenticated request was made for this research, so neither login flow
  is certified live here.
- BankID and TOTP may be account-configuration dependent. The sources do not
  establish a universal preference or fallback order.
- The source projects do not agree on all private Bayeux subscription keys.
- No reliable server-side logout/revocation route was identified.
- No official rate-limit, availability, versioning, or compatibility policy
  exists.
- Response models cover observed examples, not every account type, market,
  instrument, or error state.
- Additional Avanza web-client routes almost certainly exist; this inventory
  is bounded to the cited repositories and the four live public probes.

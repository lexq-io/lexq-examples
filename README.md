# LexQ examples

How to integrate [LexQ](https://lexq.io) into your backend service.

LexQ is called server-side: your service gathers the facts, calls the LexQ
Execution API, and uses the decision it returns.

In Node.js, call it through [`@lexq/sdk`](https://github.com/lexq-io/lexq-sdk-node),
LexQ's client for the Execution API: `npm install @lexq/sdk`. In Java, use
[`io.lexq:lexq-sdk`](https://github.com/lexq-io/lexq-sdk-java) from Maven Central. In
Python, use [`lexq`](https://github.com/lexq-io/lexq-sdk-python) from PyPI:
`python -m pip install lexq`. In Go, use
[`lexq-sdk-go`](https://github.com/lexq-io/lexq-sdk-go):
`go get github.com/lexq-io/lexq-sdk-go`. In .NET, use
[`LexQ`](https://github.com/lexq-io/lexq-sdk-dotnet) from NuGet:
`dotnet add package LexQ`. In Rust, use
[`lexq`](https://github.com/lexq-io/lexq-sdk-rust) from crates.io: `cargo add lexq`.
In PHP, use [`lexq/lexq-php`](https://github.com/lexq-io/lexq-sdk-php) from Packagist:
`composer require lexq/lexq-php`. In other languages, call the API over HTTP as described
below. The SDKs support single-group execution only. For batch or composite execution,
call the API over HTTP as the
[Execution API reference](https://docs.lexq.io/api/execution) describes. SDK support and
examples for both modes are planned.

## The Execution API

- Base URL: `https://api.lexq.io/api/v1/execution`
- Auth: every request sends an `x-api-key` header

Create the key in the Console under **Management → API Keys**. The default
**Execute only** scope is all these examples need, and it is the right one for a
key embedded in your service. **Manage** exists for policy tooling such as the CLI,
and granting it here would hand your application write access it never uses.
See [API key scopes](https://docs.lexq.io/api/authentication#scope).

LexQ has three execution modes. This repo's example uses **Single Group**, the
standard path for evaluating one decision:

| Mode         | Endpoint                       |
| ------------ | ------------------------------ |
| Single Group | `POST /groups/{groupId}`       |
| Batch        | `POST /groups/{groupId}/batch` |
| Composite    | `POST /composite`              |

Full reference: https://docs.lexq.io/api/execution

### Request

    POST /api/v1/execution/groups/{groupId}
    x-api-key: <your-api-key>
    Content-Type: application/json
    Idempotency-Key: <your-order-id>      # optional, prevents duplicate execution

    { "facts": { "paymentAmount": 150000, "customerTier": "VIP" }, "contexts": {} }

`facts` is required. To see which facts a deployed policy needs:
`GET /api/v1/execution/groups/{groupId}/requirements`.

`contexts` is optional request metadata. Values your rules evaluate belong in
`facts`. LexQ uses `contexts` in two ways. While an A/B test is running,
`contexts.trafficKey` decides which version serves the request, and without it the
test version gets no traffic ([Traffic Identity Key](https://docs.lexq.io/guides/ab-testing#traffic-identity-key)).
The whole object is also recorded with the execution, so keep personal data out of it.

`facts` and `contexts` are the only top-level fields. Any other field fails with
`C-001` / `400`, even when its value is `{}` or `null`. That includes `context`, the
old name of `contexts`.

`Idempotency-Key` is capped at **255 characters**. LexQ rejects a longer key with
`I-003` / `400` rather than truncating it, because two different keys must never
collapse into one and replay each other's result. These examples pass the order ID
straight through, so if your IDs can exceed that, hash them first. Like `contexts`,
the key is recorded with the execution, so it must not carry personal data.

### Response

    {
      "result": "SUCCESS",
      "data": {
        "traceId": "2e31f2b8-...",       // the execution's audit handle
        "executedAt": "...",
        "totalProcessingTimeMs": ...,
        "inputFacts": { ... },
        "inputContexts": { ... },        // the contexts the request sent
        "mutatedFacts": { ... },         // facts changed by rule actions
        "generatedVariables": { ... },
        "executionTraces": [ ... ],
        "decisionTraces": [ ... ]
      }
    }

Store `data.traceId` next to your own records. It is how you later look up
exactly which rules produced this decision.

## Worked example

- [`typescript/`](./typescript): a runnable pricing service in Node.js (Express),
  using `@lexq/sdk`
- [`java/`](./java): the same pricing service in Spring Boot, using
  `io.lexq:lexq-sdk`
- [`python/`](./python): the same pricing service in Flask, using `lexq`
- [`go/`](./go): the same pricing service in Go's `net/http`, using `lexq-sdk-go`
- [`dotnet/`](./dotnet): the same pricing service in ASP.NET Core, using `LexQ`
- [`rust/`](./rust): the same pricing service in axum, using the `lexq` crate
- [`php/`](./php): the same pricing service in Laravel, using `lexq/lexq-php`

## Porting Contract

These properties are what the examples teach. In every track, LexQ's SDK sends the
request and reads the response, and the endpoint (`server.ts`,
`PricingController.java`, `app.py`, `main.go`, `Program.cs`, `main.rs` or
`PricingController.php`) builds the facts, passes the idempotency key, takes the price
from `mutatedFacts` or `inputFacts` and picks the status for each failure. The
[LexQ SDK specification](https://github.com/lexq-io/lexq-sdk-java/blob/main/spec/SPEC.md)
describes in more detail how an SDK sends the request, reads the response and
retries. In a language without an SDK, keep these properties when you call the API
yourself:

- **Stop the HTTP client from throwing on error statuses.** LexQ reports failures in
  the response body, for 5xx as well as 4xx, so the client has to return the body for
  every status. Spring's `RestClient` throws by default, and `axios` rejects anything
  outside 2xx. `requests` and `httpx` raise only when you call `raise_for_status()`.
  If the client throws, every LexQ error arrives as a transport failure with no status
  and no code.
- **Treat a body that is not JSON as a failure, and keep its status.** A load
  balancer's 502 page or the 404 from a wrong host is HTML, and a JSON parser throws
  on it.
- **Do not follow redirects, and treat a 3xx as a failure that keeps its status.** A
  client that follows one sends the `x-api-key` header to the host in the `Location`
  header, and on a 307 or 308 the request body as well. `fetch` and Spring Boot's
  auto-configured `RestClient` both follow redirects by default. A 3xx usually means
  the API URL is wrong: `http://api.lexq.io` answers with a 301 to `https`.
- **Handle both envelope branches.** `result` says which one you have. `"SUCCESS"`
  carries `data`. `"ERROR"` carries `errorCode` and `message`, and for some failures
  `data` as well. Every track treats any `result` other than `SUCCESS` as a failure,
  whatever the HTTP status. The key is `errorCode`, not `code`, and reading the wrong
  key fails silently: every error arrives without a code.
- **Branch on `errorCode`, not on the HTTP status.** `I-001` and `I-002` are both 409.
  Retry `I-002` later, because a request with the same key is still running. Never
  retry `I-001` with the same key, because that key already served a different body.
  Every track answers 503 for 429 and `I-002`, 502 when the circuit breaker is open, the
  connection fails, what comes back is not valid HTTP, the call runs out of time or
  LexQ answers with a 5xx, and 500 for any other answer, such as a 3xx or another 4xx,
  or for a request the SDK refuses to send, because the fix belongs in the calling
  service.
- **Read results from `mutatedFacts` and `generatedVariables`, and fall back to the
  input.** `mutatedFacts` holds facts a rule changed. Keys the request did not send,
  such as a `SET_FACT` target or `isBlocked`, arrive in `generatedVariables`. A key in
  neither means no rule changed it, and the value the caller sent stands.
- **Keep decision amounts decimal.** LexQ calculates in decimal, and an amount can
  carry 34 significant digits or more. Python: read with
  `response.json(parse_float=Decimal)`, which works with `httpx` and `requests`, and
  send amounts as JSON numbers. `json.dumps` rejects `Decimal`, and `default=str`
  turns it into a string. For a registered `NUMBER` fact the call then fails with
  `P-060`, and for an unregistered one the rule that reads it does not fire. Go:
  `json.Decoder.UseNumber()`. The SDKs keep the digits LexQ wrote: `io.lexq:lexq-sdk`
  reads every number in the facts as a `BigDecimal`, `lexq` for Python reads it as a
  `Decimal`, `lexq-sdk-go` reads it as a `json.Number`, the `LexQ` package reads it as
  its own `LexqDecimal`, because a .NET `decimal` holds at most 29 digits, and
  `@lexq/sdk`, the `lexq` crate and `lexq/lexq-php` read it as their own `Decimal`,
  because JavaScript, Rust's standard library and PHP 8.3 have no decimal type.
- **Leave out a value you do not have, unless the policy is built for `null`.** When
  a request leaves out a key that an enabled rule reads, the call fails with `P-015`,
  which names the key. A key sent as `null` reaches the rules, but a condition on it
  does not match: a rule with the condition `paymentAmount >= 100000` does not fire
  for `"paymentAmount": null`, and the call returns 200. Every track leaves out a field
  that is missing or `null`, because an order without an amount cannot be priced. In
  Python, drop `None` values before sending, as `app.py` does, or with Pydantic's
  `model_dump(exclude_none=True)`.
  [When an input is null](https://docs.lexq.io/guides/policy-rules#when-an-input-is-null)
  in the docs shows how to build a policy that decides without the value.
- **Keep the API key on the server.** It goes in the `x-api-key` header, not in
  `Authorization`, and only from a backend.
- **Keep the idempotency key and the traceId.** For 24 hours after a call succeeds, a
  retry with the same key and the same body gets that call's decision and traceId
  instead of running again, unless a fault on LexQ's side keeps LexQ from finding that
  decision. LexQ does not bill a retry that gets the stored decision. In that time, the
  same key with a different body fails with `I-001`, so pricing a changed order again
  needs a new key. In an organization that uses
  [Fail-open](https://docs.lexq.io/glossary#billing-and-infrastructure), if the first
  attempt or a retry arrives during an outage that keeps LexQ from checking whether the
  key is already in use, a retry that arrives before LexQ has finished an earlier
  attempt may run the decision again and be billed as a new call. When a single-group
  or composite execution fails and LexQ records it in execution history, such as one
  that got `P-015`, the `ERROR` response carries the record's traceId in
  `data.traceId`. Keep it as you keep a decision's traceId. A `500` with `C-004`
  carries no traceId. Keys are capped at 255 characters and are recorded with the
  execution, so hash long IDs and keep personal data out of them.
- **Put a time limit on every call, retry with the same key, and agree on the
  fallback.** Give every call a deadline that covers its retries, and each attempt a
  timeout of its own. Retry when no complete response arrives, on a 502, 503, 504 or
  429, and on `I-002`. LexQ may have run the decision when an attempt timed out, its
  connection failed, what came back was not valid HTTP, or it got a 502 or 504, so
  these failures share one retry per call. Once that retry is used, the next such
  failure ends the call. After a 429, wait as long as its `Retry-After` asks. After a
  429 without `Retry-After`, and after `I-002`, wait longer than after the other
  failures. The SDKs do this, and their circuit breakers stop calling LexQ for a while
  when calls keep failing. Where each request starts with new objects, as under PHP-FPM
  and Apache's PHP module, the breaker of `lexq/lexq-php` needs the APCu extension to
  count failed calls across requests. The SDKs' READMEs give the default time limits and
  breaker settings:
  [`@lexq/sdk`](https://github.com/lexq-io/lexq-sdk-node#usage),
  [`io.lexq:lexq-sdk`](https://github.com/lexq-io/lexq-sdk-java#usage),
  [`lexq` for Python](https://github.com/lexq-io/lexq-sdk-python#usage),
  [`lexq-sdk-go`](https://github.com/lexq-io/lexq-sdk-go#usage),
  [`LexQ`](https://github.com/lexq-io/lexq-sdk-dotnet#usage),
  [the `lexq` crate](https://github.com/lexq-io/lexq-sdk-rust#usage) and
  [`lexq/lexq-php`](https://github.com/lexq-io/lexq-sdk-php#usage). Every attempt
  sends the same `Idempotency-Key` and the same body, and a call without a key makes
  its own. Agree with whoever owns the flow that calls LexQ on whether it should fail
  when the attempts run out, as the examples do, or continue with a default decision.
  With an SDK, every call passes that decision as its `fallback`.
  [When LexQ Is Slow or Unavailable](https://docs.lexq.io/api/execution#when-lexq-is-slow-or-unavailable)
  in the docs says what to do about each kind of failure.
- **After a timeout or a failed connection, retry on a new connection.** A firewall can
  drop open connections without telling either end, and many HTTP clients then send the
  retry on one of them, where it goes unanswered. The retry can also use a connection
  that has brought an answer since the failed attempt began.
- **Carry over the comments that explain the LexQ contract.** Leave behind the ones
  about the source language, such as the note on `Map.of` in `PricingController.java`.

## Mistakes that still return 200

LexQ does not report these as errors. When a decision looks wrong, read
`decisionTraces` in the response. Each rule's entry says whether it fired and why.

- **Register the facts your rules read.** LexQ checks a value's type only for a fact
  that was registered before the deployed version was published. For any other key, a
  number sent as a string (`"150000"`) does not match, and neither does a list sent as
  a comma-joined string instead of a JSON array. The rule does not fire, and its
  `decisionTraces[].reasonDetail` reads `Evaluation error: FACT_TYPE_MISMATCH`. A
  registered fact sent that way fails the call with `P-060` / `400` instead.
  [Unregistered Facts](https://docs.lexq.io/guides/fact-definitions#unregistered-facts)
  in the docs explains the check.
- **Check `isBlocked`.** A `BLOCK` action neither fails the call nor stops other
  rules. It sets `isBlocked` in `generatedVariables`, and the caller has to enforce it.
- **Use a stable `contexts.trafficKey` when A/B testing.** While a test is running, a
  request without it always gets the current version, so the test version receives no
  traffic. Use one opaque value per customer, such as a hashed customer ID. The order
  ID, or anything else that changes per request, splits one customer across both
  versions. Send `trafficKey` as a string: as JSON numbers, `109` and `109.0` can get
  different versions. Routing reads only `contexts`, so a `trafficKey` in `facts` is
  ignored.

## Maintenance

I'm Sanghyun Park, and I maintain these examples. I write most of the code,
comments, commit messages and pull request descriptions with AI coding tools,
mainly Claude Code. I decide each change, read every commit and diff before it is
pushed, and merge every pull request myself. The sample responses in `dotnet/`, `go/`,
`java/`, `php/`, `python/`, `rust/` and `typescript/` come from runs against a LexQ test
tenant. The rules for changing these examples are in [CONTRIBUTING.md](CONTRIBUTING.md).

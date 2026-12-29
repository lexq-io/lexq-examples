# AGENTS.md: LexQ Examples

These examples show a backend service calling [LexQ](https://lexq.io). The seven
tracks, `dotnet/` (ASP.NET Core), `go/` (`net/http`), `java/` (Spring Boot), `php/`
(Laravel), `python/` (Flask), `rust/` (axum) and `typescript/` (Node.js, Express), build
the same pricing endpoint. It takes an order, sends its values to LexQ as `facts`, and
returns the price LexQ decided.

Read these before you port an example to another language or change this repository:

- [Porting Contract](README.md#porting-contract): what a port must keep
- [Mistakes that still return 200](README.md#mistakes-that-still-return-200): what
  LexQ does not report as an error
- [CONTRIBUTING.md](CONTRIBUTING.md): the rules for changing these examples

## Integrating LexQ into a user's service

1. Get two values from the user: an API key, created in the Console under
   Management → API Keys (the default **Execute only** scope is enough), and the
   policy group ID. Keep both in server-side configuration, next to the API host
   `https://api.lexq.io`. The SDKs append the full path, `/api/v1/execution/...`, to
   that host. Never invent a key or commit one. If nothing is deployed yet, the
   [quickstart](https://docs.lexq.io/quickstart.md) walks through building a policy in
   the Console.
2. Ask LexQ which facts the policy needs:
   `GET /api/v1/execution/groups/{groupId}/requirements` with the same `x-api-key`
   header. `data.requiredFacts` lists each key with its type, and
   `data.exampleRequest` is a body to start from. Map the user's data to those keys.
   The list includes facts that an action changes, such as a running total. LexQ keeps
   no state between calls, so send a starting value like `0`. The list covers what a
   request must carry, not every fact a rule writes, so also ask the user which fact
   holds the decision.
3. Use LexQ's SDK in Node.js, Java, Python, Go, .NET, Rust or PHP: install `@lexq/sdk` with
   `npm install @lexq/sdk` ([README](https://github.com/lexq-io/lexq-sdk-node#readme)),
   add `io.lexq:lexq-sdk` from Maven Central
   ([README](https://github.com/lexq-io/lexq-sdk-java#readme)), install `lexq` with
   `python -m pip install lexq`
   ([README](https://github.com/lexq-io/lexq-sdk-python#readme)), add `lexq-sdk-go`
   with `go get github.com/lexq-io/lexq-sdk-go`
   ([README](https://github.com/lexq-io/lexq-sdk-go#readme)), add `LexQ` with
   `dotnet add package LexQ`
   ([README](https://github.com/lexq-io/lexq-sdk-dotnet#readme)), add the `lexq` crate
   with `cargo add lexq` ([README](https://github.com/lexq-io/lexq-sdk-rust#readme)), or
   add `lexq/lexq-php` with `composer require lexq/lexq-php`
   ([README](https://github.com/lexq-io/lexq-sdk-php#readme)).
   Create one client for the service, as
   [`typescript/src/server.ts`](typescript/src/server.ts),
   [`PricingServiceApplication.java`](java/src/main/java/io/lexq/example/PricingServiceApplication.java),
   [`python/app.py`](python/app.py), [`go/main.go`](go/main.go),
   [`dotnet/Program.cs`](dotnet/Program.cs), [`rust/src/main.rs`](rust/src/main.rs) and
   [`AppServiceProvider.php`](php/app/Providers/AppServiceProvider.php) do. Where each
   request starts with new objects, as under PHP-FPM and Apache's PHP module, the client's
   circuit breaker also needs the APCu extension. `server.ts`,
   [`PricingController.java`](java/src/main/java/io/lexq/example/PricingController.java),
   `app.py`, `main.go`, `Program.cs`, `main.rs` and
   [`PricingController.php`](php/app/Http/Controllers/PricingController.php) build the
   facts and pass a `fallback` that picks an HTTP status for each LexQ failure. In another
   language, call the API over HTTP and keep every property in the
   [Porting Contract](README.md#porting-contract).
4. Call `POST /api/v1/execution/groups/{groupId}` where the decision is needed, with
   `{"facts": {...}}` and an `Idempotency-Key` that identifies this exact request, such
   as the order ID. Store `data.traceId` with the record the decision applies to, such
   as the order. With the Node.js SDK, the call is
   `execute(groupId, { facts, idempotencyKey, fallback })`, and the traceId is
   `result.traceId` when `result.source` is `"lexq"`. With the Java SDK, the call is
   `execute(groupId, request, fallback)` with an `ExecuteRequest`, and the traceId is
   `traceId()` when the result is a `DecisionResult`. With the Python SDK, the call is
   `execute(group_id, facts, idempotency_key=..., fallback=...)`, and the traceId is
   `result.trace_id` when `result.source` is `"lexq"`. With the Go SDK, the call is
   `lexq.Execute(ctx, client, groupID, facts, fallback, lexq.WithIdempotencyKey(key))`,
   and the traceId is `decision.TraceID` when `decision, ok := result.Decision()` sets
   `ok` to `true`. `Execute` also returns an error, without running the `fallback`, when
   `ctx` is canceled or an argument is out of range. With LexQ's .NET SDK, the call is
   `client.ExecuteAsync(groupId, facts, fallback, options, cancellationToken)`, where
   `options` is `new ExecuteOptions { IdempotencyKey = key }`, and the traceId is
   `result.Decision.TraceId` when `result.Decision` is not `null`. `ExecuteAsync` throws,
   without running the `fallback`, when the token is canceled, a required argument is
   `null`, the group ID is empty, or the deadline is out of range. With the Rust SDK, the
   call is `client.execute(group_id, facts, fallback).idempotency_key(key).await`, and the
   traceId is `decision.trace_id()` when the result is
   `Ok(ExecuteResult::Decision(decision))`. The call returns an `Err`, without running the
   `fallback`, when an argument is out of range. Dropping the call before it ends cancels
   it, and the `fallback` does not run then either. With the PHP SDK, the call is
   `$client->execute($groupId, $facts, fallback: $fallback, idempotencyKey: $key)`, and the
   traceId is `$result->decision->traceId` when `$result->decision` is not `null`.
   `execute()` throws an `InvalidArgumentException`, without running the `fallback`, when an
   argument is out of range, such as an empty group ID. In every SDK, the `fallback` returns
   what the service uses when the call fails, so ask the user what that should be.
5. Finish with one real call against the deployed policy, or ask the user to run one.
   It is billed and stays in execution history, so use test values without personal
   data. In the response, `decisionTraces` should mark the rule you expect as
   `SELECTED`.

The API reference is also served as Markdown:
[Execution API](https://docs.lexq.io/api/execution.md),
[error codes](https://docs.lexq.io/api/errors.md),
[page index](https://docs.lexq.io/llms.txt).

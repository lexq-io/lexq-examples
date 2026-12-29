# LexQ integration example: Rust (axum)

A minimal backend service that calls the LexQ Execution API to price an
order. It uses [`lexq`](https://github.com/lexq-io/lexq-sdk-rust), LexQ's Rust
client, which sets the time limits, retries temporary failures and keeps amounts
decimal.

When you port this code, keep the [Porting Contract](../README.md#porting-contract).

## Requirements

- Rust 1.85 or later, the minimum `lexq` supports
- A C compiler, which builds the cryptography library that `lexq` uses for TLS

## Run

1. Set the environment (the key's default **Execute only** scope is enough):

       export LEXQ_API_URL=https://api.lexq.io
       export LEXQ_API_KEY=<your-api-key>
       export LEXQ_GROUP_ID=<the-policy-group-to-evaluate-against>

2. `cargo run`
3. Test it:

       curl -X POST localhost:3000/price \
         -H "Content-Type: application/json" \
         -d '{"orderId": "order-1", "paymentAmount": 150000, "customerTier": "VIP"}'

   The response carries the price LexQ returned and the trace handle for it:

       {"orderId":"order-1","finalPrice":135000,"lexqTraceId":"dfbc0dfc-8446-4ece-9435-bb8039de1180"}

   `finalPrice` is whatever your deployed rules produced. The
   [quickstart](https://docs.lexq.io/quickstart) policy takes 10% off any order of
   100000 or more, so it returns 135000 for 150000. The client reads every number in the
   decision's facts as a `Decimal` with the digits LexQ sent, and `main.rs` writes
   `finalPrice` as a number with every digit. When no rule matches, `mutated_facts`
   comes back empty and the amount you sent is returned at the scale you sent it.

   When the policy needs a fact this service did not send, you get LexQ's error
   code and the trace ID LexQ recorded for the failed execution, instead of a bare
   failure. Send the request again as `order-2`, so the idempotency key is new, and
   leave out `paymentAmount`:

       {"error":"rule evaluation failed","lexqErrorCode":"P-015","lexqTraceId":"de342fa4-e647-422f-a1d8-b9c8d46d7e98"}

## Where to look

- `src/main.rs`: the pricing endpoint. It creates one `Client` for the service, and
  the `fallback` it passes picks the status to answer with when the call fails
- `Cargo.toml`, `Cargo.lock`: the version of `lexq` and of every other crate, and the
  hashes that Cargo checks the downloads against
- The `lexq` [README](https://github.com/lexq-io/lexq-sdk-rust#readme): the
  client's defaults and options

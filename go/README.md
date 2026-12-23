# LexQ integration example: Go (net/http)

A minimal backend service that calls the LexQ Execution API to price an
order. It uses [`lexq-sdk-go`](https://github.com/lexq-io/lexq-sdk-go), LexQ's Go
client, which sets the time limits, retries temporary failures and keeps amounts
decimal.

When you port this code, keep the [Porting Contract](../README.md#porting-contract).

## Requirements

- Go 1.26 or later, the minimum `lexq-sdk-go` supports

## Run

1. Set the environment (the key's default **Execute only** scope is enough):

       export LEXQ_API_URL=https://api.lexq.io
       export LEXQ_API_KEY=<your-api-key>
       export LEXQ_GROUP_ID=<the-policy-group-to-evaluate-against>

2. `go run .`
3. Test it:

       curl -X POST localhost:3000/price \
         -H "Content-Type: application/json" \
         -d '{"orderId": "order-1", "paymentAmount": 150000, "customerTier": "VIP"}'

   The response carries the price LexQ returned and the trace handle for it:

       {"orderId":"order-1","finalPrice":135000,"lexqTraceId":"b31c12a2-f1a1-486b-aaf5-035ed12e69e2"}

   `finalPrice` is whatever your deployed rules produced. The
   [quickstart](https://docs.lexq.io/quickstart) policy takes 10% off any order of
   100000 or more, so it returns 135000 for 150000. The SDK reads every number in the
   decision's facts as a `json.Number` with the digits LexQ sent, and `encoding/json`
   writes it back as a number with every digit. When no rule matches, `MutatedFacts`
   comes back empty and the amount you sent is returned at the scale you sent it.

   When the policy needs a fact this service did not send, you get LexQ's error
   code and the trace ID LexQ recorded for the failed execution, instead of a bare
   failure. Send the request again as `order-2`, so the idempotency key is new, and
   leave out `paymentAmount`:

       {"error":"rule evaluation failed","lexqErrorCode":"P-015","lexqTraceId":"c7a7e17c-b76e-417e-ad9b-26640ff8cc7b"}

## Where to look

- `main.go`: the pricing endpoint. It creates one `lexq.Client` for the service, and
  the `fallback` it passes picks the status to answer with when the call fails
- `go.mod`, `go.sum`: the version of `lexq-sdk-go`, and the hashes that Go checks the
  download against
- The `lexq-sdk-go` [README](https://github.com/lexq-io/lexq-sdk-go#readme): the
  client's defaults and options

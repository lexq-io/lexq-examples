# LexQ integration example: C# (ASP.NET Core)

A minimal backend service that calls the LexQ Execution API to price an
order. It uses [`LexQ`](https://github.com/lexq-io/lexq-sdk-dotnet), LexQ's .NET
client, which sets the time limits, retries temporary failures and keeps amounts
decimal.

When you port this code, keep the [Porting Contract](../README.md#porting-contract).

## Requirements

- The .NET 10 SDK or later, the minimum `LexQ` supports

## Run

1. Set the environment (the key's default **Execute only** scope is enough):

       export LEXQ_API_URL=https://api.lexq.io
       export LEXQ_API_KEY=<your-api-key>
       export LEXQ_GROUP_ID=<the-policy-group-to-evaluate-against>

2. `dotnet run`
3. Test it:

       curl -X POST localhost:3000/price \
         -H "Content-Type: application/json" \
         -d '{"orderId": "order-1", "paymentAmount": 150000, "customerTier": "VIP"}'

   The response carries the price LexQ returned and the trace handle for it:

       {"orderId":"order-1","finalPrice":135000,"lexqTraceId":"66517634-d8a9-46db-9aea-db907cf116fb"}

   `finalPrice` is whatever your deployed rules produced. The
   [quickstart](https://docs.lexq.io/quickstart) policy takes 10% off any order of
   100000 or more, so it returns 135000 for 150000. The client reads every number in the
   decision's facts as a `LexqDecimal`, and `finalPrice` keeps every digit LexQ sent,
   even more than a .NET `decimal` holds. When no rule matches, `MutatedFacts` comes
   back empty and the amount you sent is returned at the scale you sent it.

   When the policy needs a fact this service did not send, you get LexQ's error
   code and the trace ID LexQ recorded for the failed execution, instead of a bare
   failure. Send the request again as `order-2`, so the idempotency key is new, and
   leave out `paymentAmount`:

       {"error":"rule evaluation failed","lexqErrorCode":"P-015","lexqTraceId":"1f65dffc-a35f-4c3a-ab46-ee6cd387da2c"}

## Where to look

- `Program.cs`: the pricing endpoint. It creates one `LexqClient` for the service, and
  the `fallback` it passes picks the status to answer with when the call fails
- `PricingService.csproj`, `packages.lock.json`: the version of `LexQ`, and the hash
  that NuGet checks the download against
- `appsettings.json`: keeps ASP.NET Core's own lines about each request out of the log
- The `LexQ` [README](https://github.com/lexq-io/lexq-sdk-dotnet#readme): the
  client's defaults and options

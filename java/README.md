# LexQ integration example: Java (Spring Boot)

A minimal backend service that calls the LexQ Execution API to price an
order. It uses [`io.lexq:lexq-sdk`](https://github.com/lexq-io/lexq-sdk-java), LexQ's
Java client, which sets the time limits and retries temporary failures.

When you port this code, keep the [Porting Contract](../README.md#porting-contract).

## Requirements

- Java 17 or later

The Maven Wrapper (`./mvnw`) is included, so a separate Maven install is not
needed. The wrapper downloads Maven on first run.

## Run

1. Set the environment (the key's default **Execute only** scope is enough):

       export LEXQ_API_URL=https://api.lexq.io
       export LEXQ_API_KEY=<your-api-key>
       export LEXQ_GROUP_ID=<the-policy-group-to-evaluate-against>

2. `./mvnw spring-boot:run`
3. Test it:

       curl -X POST localhost:3000/price \
         -H "Content-Type: application/json" \
         -d '{"orderId": "order-1", "paymentAmount": 150000, "customerTier": "VIP"}'

   The response carries the price LexQ returned and the trace handle for it:

       {"orderId":"order-1","finalPrice":135000,"lexqTraceId":"92ff4cdd-91ca-49c9-993a-846e4ce09b25"}

   `finalPrice` is whatever your deployed rules produced. The
   [quickstart](https://docs.lexq.io/quickstart) policy takes 10% off any order of
   100000 or more, so it returns 135000 for 150000. The SDK reads every number in the
   decision's facts as a `BigDecimal` with the digits LexQ sent, so `finalPrice` keeps
   every digit the engine computed, even in results too long for a double. When no rule
   matches, `mutatedFacts` comes back empty and the amount you sent is returned at the
   scale you sent it.

   When the policy needs a fact this service did not send, you get LexQ's error
   code and the trace ID LexQ recorded for the failed execution, instead of a bare
   failure. Send the request again as `order-2`, so the idempotency key is new, and
   leave out `paymentAmount`:

       {"error":"rule evaluation failed","lexqErrorCode":"P-015","lexqTraceId":"0b5caa40-85d0-4b5f-bfff-99c97e7d6723"}

## Where to look

- `PricingServiceApplication.java`: creates one `LexqClient` for the service
- `PricingController.java`: the pricing endpoint. The `fallback` it passes picks the
  status to answer with when the call fails
- `LexqProperties.java`: the three environment values, bound at startup
- The `io.lexq:lexq-sdk` [README](https://github.com/lexq-io/lexq-sdk-java#readme): the
  client's defaults and options

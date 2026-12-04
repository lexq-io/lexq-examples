# LexQ integration example: Python (Flask)

A minimal backend service that calls the LexQ Execution API to price an
order. It uses [`lexq`](https://github.com/lexq-io/lexq-sdk-python), LexQ's
Python client, which sets the time limits, retries temporary failures and keeps
amounts decimal.

When you port this code, keep the [Porting Contract](../README.md#porting-contract).

## Requirements

- Python 3.11 or later, the minimum `lexq` supports

## Run

1. Create a virtual environment and install the pinned packages:

       python3 -m venv .venv
       . .venv/bin/activate
       python -m pip install -r requirements.txt

2. Set the environment (the key's default **Execute only** scope is enough):

       export LEXQ_API_URL=https://api.lexq.io
       export LEXQ_API_KEY=<your-api-key>
       export LEXQ_GROUP_ID=<the-policy-group-to-evaluate-against>

3. `flask --app app run --port 3000`
4. Test it:

       curl -X POST localhost:3000/price \
         -H "Content-Type: application/json" \
         -d '{"orderId": "order-1", "paymentAmount": 150000, "customerTier": "VIP"}'

   The response carries the price LexQ returned and the trace handle for it:

       {"orderId":"order-1","finalPrice":135000,"lexqTraceId":"6395ea03-09ec-4a58-8f0a-1e068a314600"}

   `finalPrice` is whatever your deployed rules produced. The
   [quickstart](https://docs.lexq.io/quickstart) policy takes 10% off any order of
   100000 or more, so it returns 135000 for 150000. The SDK reads every number in the
   decision's facts as a `Decimal` with the digits LexQ sent, and the JSON provider in
   `app.py` writes it back as a number with every digit. Flask's own provider would
   write it as a string. When no rule matches, `mutated_facts` comes back empty and the
   amount you sent is returned at the scale you sent it.

   When the policy needs a fact this service did not send, you get LexQ's error
   code and the trace ID LexQ recorded for the failed execution, instead of a bare
   failure. Send the request again as `order-2`, so the idempotency key is new, and
   leave out `paymentAmount`:

       {"error":"rule evaluation failed","lexqErrorCode":"P-015","lexqTraceId":"22fa4e01-ec7a-40ea-87a3-f7905be3009c"}

## Where to look

- `app.py`: the pricing endpoint. It creates one `LexqClient` for the service, and
  the `fallback` it passes picks the status to answer with when the call fails
- `requirements.txt`: Flask, what it needs, and `lexq`, each pinned to one version
  and to the SHA-256 of its wheels
- The `lexq` [README](https://github.com/lexq-io/lexq-sdk-python#readme): the
  client's defaults and options

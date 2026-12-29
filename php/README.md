# LexQ integration example: PHP (Laravel)

A minimal backend service that calls the LexQ Execution API to price an
order. It uses [`lexq/lexq-php`](https://github.com/lexq-io/lexq-sdk-php), LexQ's PHP
client, which sets the time limits, retries temporary failures and keeps amounts
decimal.

When you port this code, keep the [Porting Contract](../README.md#porting-contract).

## Requirements

- A 64-bit build of PHP 8.3 or later, the minimum `lexq/lexq-php` supports, with the curl
  extension
- [Composer](https://getcomposer.org). `composer install` names any other extension or
  library that is required but missing
- On Windows: root certificates for curl. PHP for Windows comes without them, and the
  [`lexq/lexq-php` README](https://github.com/lexq-io/lexq-sdk-php#usage) says how to add
  them
- Optional: the [APCu](https://www.php.net/apcu) extension. `php artisan serve`, PHP-FPM
  and Apache's PHP module start each request with new objects, so without APCu the
  client's circuit breaker never opens in this service

## Run

1. `composer install`
2. `cp .env.example .env` and fill in:
   - `LEXQ_API_URL`: `https://api.lexq.io`
   - `LEXQ_API_KEY`: your API key. The default **Execute only** scope is enough
   - `LEXQ_GROUP_ID`: the policy group to evaluate against
3. `php artisan serve --port=3000`
4. Test it:

       curl -X POST localhost:3000/price \
         -H "Content-Type: application/json" \
         -d '{"orderId": "order-1", "paymentAmount": 150000, "customerTier": "VIP"}'

   The response carries the price LexQ returned and the trace handle for it:

       {"orderId":"order-1","finalPrice":135000,"lexqTraceId":"0a43b8b8-e486-414d-ab53-26ea91a938a6"}

   `finalPrice` is whatever your deployed rules produced. The
   [quickstart](https://docs.lexq.io/quickstart) policy takes 10% off any order of
   100000 or more, so it returns 135000 for 150000. The client reads every number in the
   decision's facts as a `LexQ\Decimal` with the digits LexQ sent, and
   `PricingController.php` writes `finalPrice` as a number with every digit. When no rule
   matches, `mutatedFacts` comes back empty and the amount LexQ received is the final
   price.

   When the policy needs a fact this service did not send, you get LexQ's error
   code and the trace ID LexQ recorded for the failed execution, instead of a bare
   failure. Send the request again as `order-2`, so the idempotency key is new, and
   leave out `paymentAmount`:

       {"error":"rule evaluation failed","lexqErrorCode":"P-015","lexqTraceId":"5055fd62-6255-400d-9953-beb1b798da6c"}

## Where to look

- `app/Http/Controllers/PricingController.php`: the pricing endpoint. The `fallback` it
  passes picks the status to answer with when the call fails
- `app/Providers/AppServiceProvider.php`: creates the `Client`
- `config/services.php`: the three settings from `.env`
- `storage/logs/laravel.log`: the service's log. Laravel creates it with the first entry
- `composer.json`, `composer.lock`: the version of `lexq/lexq-php` and of every other
  package
- The `lexq/lexq-php` [README](https://github.com/lexq-io/lexq-sdk-php#readme): the
  client's defaults and options

<?php

namespace App\Http\Controllers;

use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Arr;
use Illuminate\Support\Facades\Log;
use LexQ\Client;
use LexQ\Decimal;
use LexQ\LexqException;
use LexQ\Reason;

class PricingController
{
    /** A pricing endpoint: asks LexQ to apply discount rules to an order. */
    public function price(Request $request, Client $lexq): JsonResponse
    {
        // Accept only JSON. A browser sends text/plain from a page on any site without a CORS
        // preflight, so such a page could post orders here. $request->isJson() does not stop it,
        // because it also accepts "text/plain; a=/json".
        abort_unless($request->getContentTypeFormat() === 'json', 415, 'Send the order as application/json.');
        // Laravel reads a body that is not valid JSON as an order without any fields.
        abort_unless(json_validate($request->getContent()), 400, 'The body is not valid JSON.');

        // Laravel answers 422 when a field has the wrong type, such as an orderId that is a number.
        // PHP reads an amount with a fraction as a float, which holds about 15 digits. For longer
        // amounts, have the caller send a string, accept it in the validation rule below, and pass
        // it to LexQ as a LexQ\Decimal.
        /** @var array{orderId?: ?string, paymentAmount?: int|float|null, customerTier?: ?string} $order */
        $order = $request->validate([
            'orderId' => 'nullable|string',
            'paymentAmount' => 'nullable|numeric:strict',
            'customerTier' => 'nullable|string',
        ]);
        $orderId = $order['orderId'] ?? null;

        $result = $lexq->execute(
            config()->string('services.lexq.group_id'),
            // Facts your deployed policy expects. See GET /groups/{id}/requirements.
            //
            // When a fact that a rule reads is left out, LexQ answers P-015 with its name. The
            // client sends null as null, and a condition on null does not match: an order sent
            // with "paymentAmount": null would get 200 and a finalPrice of null. So a field that
            // is missing or null is left out.
            Arr::whereNotNull([
                'paymentAmount' => $order['paymentAmount'] ?? null,
                'customerTier' => $order['customerTier'] ?? null,
            ]),
            // What this service does when it cannot get LexQ's decision. It does not price an
            // order without LexQ, so the fallback picks the error status to answer with. A
            // checkout that can go ahead without a discount would return the amount it was sent
            // instead.
            fallback: self::failureStatus(...),
            // Idempotency: when LexQ already priced this order successfully, a retry with the
            // same key and the same facts within 24 hours returns that decision instead of
            // running the rules again, unless a fault on LexQ's side keeps LexQ from finding it.
            // Without a key, the client makes one for this call, which only its own retries
            // share.
            idempotencyKey: $orderId,
        );

        $decision = $result->decision;
        if ($decision === null) {
            /** @var LexqException $error */
            $error = $result->error;
            // The idempotency key is the order ID, or a key the client made for an order without
            // one. The error leaves out an order ID that the client refused, because a line
            // break in it could forge a log line.
            Log::error('rule evaluation failed: '.$error->getMessage(), [
                'idempotencyKey' => $error->idempotencyKey,
                'lexqTraceId' => $error->traceId,
            ]);

            // Surface the code. It is the stable identifier callers and dashboards branch on;
            // the message is not. When LexQ recorded the failed execution, as with a missing
            // fact (P-015), also surface its trace ID, so it can be stored next to the order like
            // a decision's trace ID.
            return response()->json(Arr::whereNotNull([
                'error' => 'rule evaluation failed',
                'lexqErrorCode' => $error->errorCode,
                'lexqTraceId' => $error->traceId,
            ]), $result->value ?? 500);
        }

        // LexQ reports a BLOCK action in the decision, not as an error, so without a check a
        // blocked order gets a price too. If your policy has a rule with that action, refuse the
        // order here when ($decision->generatedVariables['isBlocked'] ?? false) is true, and store
        // $decision->traceId with the refusal.

        // Correlate LexQ's audit trail with your own records: store $decision->traceId next to
        // the order so you can later see exactly which rules priced it.
        Log::info('order priced', ['orderId' => $orderId, 'lexqTraceId' => $decision->traceId]);

        // A fact appears in mutatedFacts only when a rule changed it. With no matching discount,
        // the amount in inputFacts, as LexQ received it, is the final price.
        $finalPrice = $decision->mutatedFacts['paymentAmount'] ?? $decision->inputFacts['paymentAmount'] ?? null;

        // The client reads every number in the facts as a Decimal with the digits LexQ sent.
        // json_encode() would write a Decimal as a string, so sprintf() puts its digits into the
        // answer as a number.
        return JsonResponse::fromJsonString(sprintf(
            '{"orderId":%s,"finalPrice":%s,"lexqTraceId":%s}',
            json_encode($orderId),
            $finalPrice instanceof Decimal ? $finalPrice : json_encode($finalPrice),
            json_encode($decision->traceId),
        ));
    }

    /**
     * Picks the status to answer with. Not every LexQ failure is an upstream outage, so they must
     * not all become 502. LexQ's status classifies the failure and the error code names it. The
     * common codes are listed at https://docs.lexq.io/api/execution#error-handling.
     */
    private static function failureStatus(LexqException $error): int
    {
        return match (true) {
            // The client refused to send what this service passed to it, such as an order ID that
            // a header cannot carry. Nothing reached LexQ, and the fix belongs in this service.
            $error->reason === Reason::InvalidInput => 500,

            // No answer from LexQ: the circuit breaker is open after repeated failures, so this
            // call was not sent (BreakerOpen), the call ran out of time (Deadline, Timeout), or
            // the connection failed or what came back was not valid HTTP (Connection). A genuine
            // upstream problem.
            $error->reason !== Reason::Response => 502,

            // C-007 rate limit, or I-002 same Idempotency-Key still in flight. Transient.
            //
            // Branch on the code, not the status: I-001 and I-002 are both 409 and their correct
            // handling is opposite. I-002 says "try again later". I-001 means the key holds a
            // successful decision made within the last 24 hours for a different request, so
            // retrying with that key returns the same 409 until that decision is 24 hours old. A
            // request identical to the one that made that decision never gets I-001.
            $error->status === 429, $error->errorCode === 'I-002' => 503,

            $error->status >= 500 => 502,

            // LexQ rejected this service's request, for example a missing fact (P-015), a body
            // that fails validation (C-001) or a group with no deployed version (P-019). Retrying
            // it unchanged fails the same way. The fix belongs in this service, so do not report
            // it as an upstream outage.
            default => 500,
        };
    }
}

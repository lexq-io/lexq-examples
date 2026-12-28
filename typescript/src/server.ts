import express from "express";
import { LexqClient, type LexqError } from "@lexq/sdk";

// One client for the whole service. Its circuit breaker counts failed calls across
// requests, so a client created for each request would never open it.
const lexq = new LexqClient({
    // The API key lives on the server only. The client refuses to start in a browser.
    apiKey: process.env.LEXQ_API_KEY!,
    baseUrl: process.env.LEXQ_API_URL,
});
const groupId = process.env.LEXQ_GROUP_ID!;

const app = express();
app.use(express.json());

// A pricing endpoint: asks LexQ to apply discount rules to an order.
app.post("/price", async (req, res) => {
    // Express 5 leaves req.body undefined when the request is not JSON. Fall back to an
    // empty object so the call still reaches LexQ, which names the missing facts (P-015).
    const { orderId, paymentAmount, customerTier } = req.body ?? {};

    const result = await lexq.execute(groupId, {
        // Facts your deployed policy expects. See GET /groups/{id}/requirements.
        //
        // The client leaves out a fact whose value is undefined, and LexQ answers P-015
        // with the name of each missing fact that a rule reads. The client sends null as
        // null, and a condition on null does not match: an order sent with
        // "paymentAmount": null would get 200 and a finalPrice of null. `?? undefined`
        // leaves out a null field too.
        facts: {
            paymentAmount: paymentAmount ?? undefined,
            customerTier: customerTier ?? undefined,
        },
        // Idempotency: when LexQ already priced this order successfully, a retry with
        // the same key and the same facts within 24 hours returns that decision instead
        // of running the rules again, unless a fault on LexQ's side keeps LexQ from
        // finding it. The client accepts only a string key, so an order ID sent as a
        // JSON number is converted first.
        idempotencyKey: orderId == null ? undefined : String(orderId),
        // What this service does when it cannot get LexQ's decision. It does not price an
        // order without LexQ, so the fallback picks the error status to answer with. A
        // checkout that can go ahead without a discount would return the amount it was
        // sent instead.
        fallback: failureStatus,
    });

    if (result.source === "fallback") {
        const { error } = result;
        console.error("rule evaluation failed", error);

        // Surface the code. It is the stable identifier callers and dashboards branch on;
        // the message is not. When LexQ recorded the failed execution, as with a missing
        // fact (P-015), also surface its trace ID, so it can be stored next to the order
        // like a decision's trace ID. JSON.stringify leaves out a field that is undefined.
        res.status(result.value).json({
            error: "rule evaluation failed",
            lexqErrorCode: error.errorCode,
            lexqTraceId: error.traceId,
        });
        return;
    }

    // LexQ reports a BLOCK action in the decision, not as an error, so without a check a
    // blocked order gets a price too. If your policy has a rule with that action, refuse
    // the order here when result.generatedVariables.isBlocked is true, and store
    // result.traceId with the refusal.

    // Correlate LexQ's audit trail with your own records: store result.traceId
    // next to the order so you can later see exactly which rules priced it.
    console.log(`order ${orderId} priced, LexQ traceId ${result.traceId}`);

    res.json({
        orderId,
        // A fact appears in mutatedFacts only when a rule changed it. With no matching
        // discount, the amount in inputFacts, as LexQ received it, is the final price.
        // Both are Decimals, which the response writes with the digits LexQ sent.
        finalPrice: result.mutatedFacts.paymentAmount ?? result.inputFacts.paymentAmount,
        lexqTraceId: result.traceId,
    });
});

// Not every LexQ failure is an upstream outage, so they must not all become 502.
// LexQ's status classifies the failure and the error code names it. The common codes are
// listed at https://docs.lexq.io/api/execution#error-handling.
function failureStatus(error: LexqError): number {
    if (error.reason === "invalid_input") {
        // The client refused to send what this service passed to it, such as an empty
        // order ID or one that a header cannot carry. Nothing reached LexQ, and the fix
        // belongs in this service.
        return 500;
    }
    if (error.reason !== "response") {
        // No answer from LexQ: the circuit breaker is open after repeated failures, so
        // this call was not sent (breaker_open), the call ran out of time (deadline,
        // timeout), or the connection failed or what came back was not valid HTTP
        // (connection). A genuine upstream problem.
        return 502;
    }
    if (error.status === 429 || error.errorCode === "I-002") {
        // C-007 rate limit, or I-002 same Idempotency-Key still in flight. Transient.
        //
        // Branch on the code, not the status: I-001 and I-002 are both 409 and their
        // correct handling is opposite. I-002 says "try again later". I-001 means the
        // key holds a successful decision made within the last 24 hours for a different
        // request, so retrying with that key returns the same 409 until that decision is
        // 24 hours old. A request identical to the one that made that decision never
        // gets I-001.
        return 503;
    }
    if (error.status !== undefined && error.status >= 500) {
        return 502;
    }
    // LexQ rejected this service's request, for example a missing fact (P-015), a body
    // that fails validation (C-001) or a group with no deployed version (P-019).
    // Retrying it unchanged fails the same way. The fix belongs in this service, so do
    // not report it as an upstream outage.
    return 500;
}

// Express 5 hands a listen failure such as EADDRINUSE to this callback instead of
// crashing. A callback that ignores it reports "listening" and the process exits.
app.listen(3000, (error) => {
    if (error) throw error;
    console.log("listening on :3000");
});

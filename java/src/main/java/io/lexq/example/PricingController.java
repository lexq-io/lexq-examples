package io.lexq.example;

import io.lexq.sdk.DecisionResult;
import io.lexq.sdk.ExecuteRequest;
import io.lexq.sdk.ExecuteResult;
import io.lexq.sdk.FallbackResult;
import io.lexq.sdk.LexqClient;
import io.lexq.sdk.LexqException;
import io.lexq.sdk.Reason;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.http.HttpStatus;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RestController;

import java.math.BigDecimal;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * A pricing endpoint: asks LexQ to apply discount rules to an order.
 */
@RestController
public class PricingController {

    private static final Logger log = LoggerFactory.getLogger(PricingController.class);

    private final LexqClient lexq;
    private final String groupId;

    PricingController(LexqClient lexq, LexqProperties props) {
        this.lexq = lexq;
        this.groupId = props.groupId();
    }

    @PostMapping("/price")
    public ResponseEntity<?> price(@RequestBody PriceRequest request) {
        // Facts the deployed policy expects. See GET /groups/{id}/requirements.
        //
        // Built with put, not Map.of: Map.of rejects null values, so one absent request
        // field would throw a NullPointerException here and LexQ would never be called.
        // Omit what is missing and let the engine answer instead. P-015 names exactly
        // which required facts were absent. The client sends null as null, and a
        // condition on null does not match: an order sent with "paymentAmount": null
        // would get 200 and a finalPrice of null. So a null field is left out too.
        Map<String, Object> facts = new LinkedHashMap<>();
        if (request.paymentAmount() != null) facts.put("paymentAmount", request.paymentAmount());
        if (request.customerTier() != null) facts.put("customerTier", request.customerTier());

        ExecuteRequest.Builder call = ExecuteRequest.builder(facts);
        if (request.orderId() != null) {
            // Idempotency: when LexQ already priced this order successfully, a retry
            // with the same key and the same facts within 24 hours returns that decision
            // instead of running the rules again, unless a fault on LexQ's side keeps
            // LexQ from finding it. Without a key, the client makes one for this call,
            // which only its own retries share.
            call.idempotencyKey(request.orderId());
        }

        // What this service does when it cannot get LexQ's decision. It does not price an
        // order without LexQ, so the fallback picks the error status to answer with. A
        // checkout that can go ahead without a discount would return the amount it was
        // sent instead.
        ExecuteResult<HttpStatus> result =
                lexq.execute(groupId, call.build(), PricingController::failureStatus);

        if (result instanceof FallbackResult<HttpStatus> fallback) {
            LexqException error = fallback.error();
            // The idempotency key is the order ID, or a key the client made for an order
            // without one. The error leaves out an order ID that the client refused, because
            // a line break in it could forge a log line.
            log.error("rule evaluation failed, Idempotency-Key {}, LexQ traceId {}",
                    error.idempotencyKey().orElse("none"), error.traceId().orElse("none"), error);

            // Surface the code. It is the stable identifier callers and dashboards branch
            // on; the message is not. When LexQ recorded the failed execution, as with a
            // missing fact (P-015), also surface its trace ID, so it can be stored next to
            // the order like a decision's trace ID.
            Map<String, String> body = new LinkedHashMap<>();
            body.put("error", "rule evaluation failed");
            error.errorCode().ifPresent(code -> body.put("lexqErrorCode", code));
            error.traceId().ifPresent(traceId -> body.put("lexqTraceId", traceId));
            return ResponseEntity.status(fallback.value()).body(body);
        }
        DecisionResult<HttpStatus> decision = (DecisionResult<HttpStatus>) result;

        // LexQ reports a BLOCK action in the decision, not as an error, so without a check
        // a blocked order gets a price too. If your policy has a rule with that action,
        // refuse the order here when decision.generatedVariables().get("isBlocked") is
        // true, and store decision.traceId() with the refusal.

        // Correlate LexQ's audit trail with the order: store traceId next to the
        // record so the exact rules that priced it can be looked up later.
        log.info("order {} priced, LexQ traceId {}", request.orderId(), decision.traceId());

        // A fact appears in mutatedFacts only when a rule changed it. With no matching
        // discount, the amount in inputFacts, as LexQ received it, is the final price.
        // The client reads every number in the facts as a BigDecimal with the digits
        // LexQ sent.
        BigDecimal finalPrice = (BigDecimal) decision.mutatedFacts().getOrDefault(
                "paymentAmount", decision.inputFacts().get("paymentAmount"));

        return ResponseEntity.ok(new PriceResponse(request.orderId(), finalPrice, decision.traceId()));
    }

    /**
     * Not every LexQ failure is an upstream outage, so they must not all become 502.
     * LexQ's status classifies the failure and the error code names it. The common codes
     * are listed at https://docs.lexq.io/api/execution#error-handling.
     */
    private static HttpStatus failureStatus(LexqException error) {
        if (error.reason() == Reason.INVALID_INPUT) {
            // The client refused to send what this service passed to it, such as an empty
            // order ID or one that a header cannot carry. Nothing reached LexQ, and the fix
            // belongs in this service.
            return HttpStatus.INTERNAL_SERVER_ERROR;
        }
        if (error.reason() != Reason.RESPONSE) {
            // No answer from LexQ: the circuit breaker is open after repeated failures, so
            // this call was not sent (BREAKER_OPEN), the call ran out of time (DEADLINE,
            // TIMEOUT), or the connection failed or what came back was not valid HTTP
            // (CONNECTION). A genuine upstream problem.
            return HttpStatus.BAD_GATEWAY;
        }
        // LexQ answered, so the answer's status is there.
        int status = error.status().orElseThrow();
        if (status == 429 || error.errorCode().filter("I-002"::equals).isPresent()) {
            // C-007 rate limit, or I-002 same Idempotency-Key still in flight. Transient.
            //
            // Branch on the code, not the status: I-001 and I-002 are both 409 and their
            // correct handling is opposite. I-002 says "try again later". I-001 means the
            // key holds a successful decision made within the last 24 hours for a
            // different request, so retrying with that key returns the same 409 until
            // that decision is 24 hours old. A request identical to the one that made
            // that decision never gets I-001.
            return HttpStatus.SERVICE_UNAVAILABLE;
        }
        if (status >= 500) {
            return HttpStatus.BAD_GATEWAY;
        }
        // LexQ rejected this service's request, for example a missing fact (P-015), a body
        // that fails validation (C-001) or a group with no deployed version (P-019).
        // Retrying it unchanged fails the same way. The fix belongs in this service, so do
        // not report it as an upstream outage.
        return HttpStatus.INTERNAL_SERVER_ERROR;
    }

    public record PriceRequest(String orderId, BigDecimal paymentAmount, String customerTier) {}

    public record PriceResponse(String orderId, BigDecimal finalPrice, String lexqTraceId) {}
}

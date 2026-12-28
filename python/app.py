"""A pricing service: asks LexQ to apply discount rules to an order."""

import json
import logging
import os
from decimal import Decimal
from typing import Any, NoReturn

import lexq
from flask import Flask, request
from flask.json.provider import DefaultJSONProvider


def not_json(name: str) -> NoReturn:
    # The json module reads NaN, Infinity and -Infinity, though JSON has no such numbers.
    raise ValueError(f"{name} is not a JSON number")


class DecimalJSONProvider(DefaultJSONProvider):
    """Reads a JSON number with a fraction or an exponent as a Decimal, and writes a Decimal
    as a JSON number with every digit it holds.

    Flask's default provider reads such a number as a float, which can lose digits, and
    writes a Decimal as a string. LexQ calculates in decimal, so an amount keeps the digits
    the caller sent on its way to LexQ, and the digits LexQ sent on its way back.
    """

    def loads(self, s: str | bytes, **kwargs: Any) -> Any:
        return json.loads(s, parse_float=Decimal, parse_constant=not_json, **kwargs)

    def dumps(self, obj: Any, **kwargs: Any) -> str:
        if isinstance(obj, Decimal):
            # str() writes the digits and the exponent, as JSON allows.
            return str(obj)
        if isinstance(obj, dict):
            return "{" + ",".join(f"{json.dumps(key)}:{self.dumps(value)}" for key, value in obj.items()) + "}"
        if isinstance(obj, list):
            return "[" + ",".join(self.dumps(value) for value in obj) + "]"
        return json.dumps(obj)


logging.basicConfig(level=logging.INFO)
log = logging.getLogger(__name__)

# One client for the whole service. Its circuit breaker counts failed calls across
# requests, so a client created for each request would never open it.
client = lexq.LexqClient(
    # The API key lives on the server only.
    os.environ["LEXQ_API_KEY"],
    base_url=os.environ.get("LEXQ_API_URL", "https://api.lexq.io"),
)
group_id = os.environ["LEXQ_GROUP_ID"]

app = Flask(__name__)
app.json = DecimalJSONProvider(app)
# An order is well under 1 KB. Flask reads a body of any size unless this is set, and
# with it answers 413 to a larger one. The TypeScript track's parser, express.json(),
# stops at the same 100 KB.
app.config["MAX_CONTENT_LENGTH"] = 100 * 1024


# Not every LexQ failure is an upstream outage, so they must not all become 502.
# LexQ's status classifies the failure and the error code names it. The common codes are
# listed at https://docs.lexq.io/api/execution#error-handling.
def failure_status(error: lexq.LexqError) -> int:
    if error.reason == "invalid_input":
        # The client refused to send what this service passed to it, such as an empty
        # order ID or one that a header cannot carry. Nothing reached LexQ, and the fix
        # belongs in this service.
        return 500
    if error.reason != "response":
        # No answer from LexQ: the circuit breaker is open after repeated failures, so
        # this call was not sent (breaker_open), the call ran out of time (deadline,
        # timeout), or the connection failed or what came back was not valid HTTP
        # (connection). A genuine upstream problem.
        return 502
    if error.status == 429 or error.error_code == "I-002":
        # C-007 rate limit, or I-002 same Idempotency-Key still in flight. Transient.
        #
        # Branch on the code, not the status: I-001 and I-002 are both 409 and their
        # correct handling is opposite. I-002 says "try again later". I-001 means the
        # key holds a successful decision made within the last 24 hours for a different
        # request, so retrying with that key returns the same 409 until that decision is
        # 24 hours old. A request identical to the one that made that decision never
        # gets I-001.
        return 503
    if error.status is not None and error.status >= 500:
        return 502
    # LexQ rejected this service's request, for example a missing fact (P-015), a body
    # that fails validation (C-001) or a group with no deployed version (P-019). Retrying
    # it unchanged fails the same way. The fix belongs in this service, so do not report
    # it as an upstream outage.
    return 500


# A pricing endpoint: asks LexQ to apply discount rules to an order.
@app.post("/price")
def price() -> tuple[dict[str, Any], int]:
    # Flask answers 415 when the Content-Type is not JSON and 400 when the body is not
    # valid JSON. A JSON value that is not an object counts as an empty order, so the
    # call still reaches LexQ, which names the missing facts (P-015).
    body = request.get_json()
    order: dict[str, Any] = body if isinstance(body, dict) else {}
    order_id = order.get("orderId")

    result = client.execute(
        group_id,
        # Facts your deployed policy expects. See GET /groups/{id}/requirements.
        #
        # When a fact that a rule reads is left out, LexQ answers P-015 with its name. The
        # client sends None as null, and a condition on null does not match: an order sent
        # with "paymentAmount": null would get 200 and a finalPrice of null. So a field
        # that is missing or null is left out.
        {name: order[name] for name in ("paymentAmount", "customerTier") if order.get(name) is not None},
        # Idempotency: when LexQ already priced this order successfully, a retry with the
        # same key and the same facts within 24 hours returns that decision instead of
        # running the rules again, unless a fault on LexQ's side keeps LexQ from finding
        # it. The client accepts only a str key, so an order ID sent as a JSON number is
        # converted first.
        idempotency_key=None if order_id is None else str(order_id),
        # What this service does when it cannot get LexQ's decision. It does not price an
        # order without LexQ, so the fallback picks the error status to answer with. A
        # checkout that can go ahead without a discount would return the amount it was
        # sent instead.
        fallback=failure_status,
    )

    if result.source == "fallback":
        error = result.error
        # The idempotency key is the order ID, or a key the client made for an order without
        # one. The error leaves out an order ID that the client refused, because a line break
        # in it could forge a log line.
        log.error(
            "rule evaluation failed, Idempotency-Key %s, LexQ traceId %s: %s",
            error.idempotency_key or "none",
            error.trace_id or "none",
            error,
        )

        # Surface the code. It is the stable identifier callers and dashboards branch on;
        # the message is not. When LexQ recorded the failed execution, as with a missing
        # fact (P-015), also surface its trace ID, so it can be stored next to the order
        # like a decision's trace ID.
        answer: dict[str, Any] = {"error": "rule evaluation failed"}
        if error.error_code is not None:
            answer["lexqErrorCode"] = error.error_code
        if error.trace_id is not None:
            answer["lexqTraceId"] = error.trace_id
        return answer, result.value

    # LexQ reports a BLOCK action in the decision, not as an error, so without a check a
    # blocked order gets a price too. If your policy has a rule with that action, refuse
    # the order here when result.generated_variables.get("isBlocked") is True, and store
    # result.trace_id with the refusal.

    # Correlate LexQ's audit trail with your own records: store result.trace_id next to
    # the order so you can later see exactly which rules priced it.
    log.info("order %s priced, LexQ traceId %s", order_id, result.trace_id)

    return {
        "orderId": order_id,
        # A fact appears in mutated_facts only when a rule changed it. With no matching
        # discount, the amount in input_facts, as LexQ received it, is the final price.
        # The client reads every number in the facts as a Decimal with the digits LexQ
        # sent.
        "finalPrice": result.mutated_facts.get("paymentAmount", result.input_facts.get("paymentAmount")),
        "lexqTraceId": result.trace_id,
    }, 200

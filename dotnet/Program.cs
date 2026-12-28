// A pricing service: asks LexQ to apply discount rules to an order.
using System.Text.Json.Serialization;
using LexQ;
using Microsoft.AspNetCore.Mvc;

var builder = WebApplication.CreateBuilder(args);

// Leaves out a field that is null, such as lexqErrorCode when LexQ sent no error code.
builder.Services.ConfigureHttpJsonOptions(options =>
    options.SerializerOptions.DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull);

// One client for the whole service. Its circuit breaker counts failed calls across requests, so
// a client created for each request would never open it.
builder.Services.AddSingleton(new LexqClient(
    // The API key lives on the server only. It never ships to a browser.
    Setting("LEXQ_API_KEY"),
    new LexqClientOptions { BaseUrl = builder.Configuration["LEXQ_API_URL"] ?? "https://api.lexq.io" }));
string groupId = Setting("LEXQ_GROUP_ID");

var app = builder.Build();

// A pricing endpoint: asks LexQ to apply discount rules to an order. ASP.NET Core answers 415
// when the Content-Type is not JSON, and 400 when the body is not an Order, such as one whose
// orderId is a number. An order is well under 1 KB, and ASP.NET Core reads a body of up to 30 MB
// unless RequestSizeLimit sets another limit. It answers 413 to a body over that limit.
app.MapPost("/price", [RequestSizeLimit(100 * 1024)] async (
    Order order, LexqClient lexq, CancellationToken cancellationToken) =>
{
    // Facts your deployed policy expects. See GET /groups/{id}/requirements.
    //
    // When a fact that a rule reads is left out, LexQ answers P-015 with its name. The client
    // sends null as null, and a condition on null does not match: an order sent with
    // "paymentAmount": null would get 200 and no finalPrice. So a field that is missing or null
    // is left out.
    var facts = new Dictionary<string, object?>();
    if (order.PaymentAmount is { } amount) facts["paymentAmount"] = amount;
    if (order.CustomerTier is { } tier) facts["customerTier"] = tier;

    var options = new ExecuteOptions
    {
        // Idempotency: when LexQ already priced this order successfully, a retry with the same
        // key and the same facts within 24 hours returns that decision instead of running the
        // rules again, unless a fault on LexQ's side keeps LexQ from finding it. Without a key,
        // the client makes one for this call, which only its own retries share.
        IdempotencyKey = order.OrderId,
    };

    // FailureStatus is the fallback: what this service does when it cannot get LexQ's decision.
    // The service does not price an order without LexQ, so the fallback picks the error status
    // to answer with. A checkout that can go ahead without a discount would return the amount
    // it was sent instead.
    //
    // When the caller hangs up, ASP.NET Core cancels the token. That stops the LexQ call, and
    // ExecuteAsync throws without running the fallback. LexQ may still finish the decision. If it
    // succeeds and the order has an ID, the same order sent again within 24 hours gets that
    // decision, unless a fault on LexQ's side keeps LexQ from finding it.
    var result = await lexq.ExecuteAsync(groupId, facts, FailureStatus, options, cancellationToken);

    if (result.Decision is not { } decision)
    {
        LexqException error = result.Error!;
        // The idempotency key is the order ID, or a key the client made for an order without one.
        // The error leaves out an order ID that the client refused, because a line break in it
        // could forge a log line.
        app.Logger.LogError(
            error,
            "rule evaluation failed, Idempotency-Key {IdempotencyKey}, LexQ traceId {LexqTraceId}",
            error.IdempotencyKey ?? "none",
            error.TraceId ?? "none");

        // Surface the code. It is the stable identifier callers and dashboards branch on; the
        // message is not. When LexQ recorded the failed execution, as with a missing fact
        // (P-015), also surface its trace ID, so it can be stored next to the order like a
        // decision's trace ID.
        return Results.Json(
            new { error = "rule evaluation failed", lexqErrorCode = error.ErrorCode, lexqTraceId = error.TraceId },
            statusCode: result.Value);
    }

    // LexQ reports a BLOCK action in the decision, not as an error, so without a check a blocked
    // order gets a price too. If your policy has a rule with that action, refuse the order here
    // when decision.GeneratedVariables.GetValueOrDefault("isBlocked") is true, and store
    // decision.TraceId with the refusal.

    // Correlate LexQ's audit trail with your own records: store decision.TraceId next to the
    // order so you can later see exactly which rules priced it.
    app.Logger.LogInformation("order {OrderId} priced, LexQ traceId {LexqTraceId}", order.OrderId, decision.TraceId);

    return Results.Json(new
    {
        orderId = order.OrderId,
        // A fact appears in MutatedFacts only when a rule changed it. With no matching discount,
        // the amount in InputFacts, as LexQ received it, is the final price. The client reads
        // every number in the facts as a LexqDecimal, which the response writes with the digits
        // LexQ sent.
        finalPrice = decision.MutatedFacts.GetValueOrDefault("paymentAmount")
            ?? decision.InputFacts.GetValueOrDefault("paymentAmount"),
        lexqTraceId = decision.TraceId,
    });
});

app.Run("http://localhost:3000");

// Stops the service at startup when a setting is missing or empty.
string Setting(string name) =>
    builder.Configuration[name] is { Length: > 0 } value
        ? value
        : throw new InvalidOperationException($"{name} is not set");

// Picks the status to answer with. Not every LexQ failure is an upstream outage, so they must
// not all become 502. LexQ's status classifies the failure and the error code names it. The
// common codes are listed at https://docs.lexq.io/api/execution#error-handling.
static int FailureStatus(LexqException error) => error switch
{
    // The client refused to send what this service passed to it, such as an empty order ID or
    // one that a header cannot carry. Nothing reached LexQ, and the fix belongs in this service.
    { Reason: Reason.InvalidInput } => StatusCodes.Status500InternalServerError,

    // No answer from LexQ: the circuit breaker is open after repeated failures, so this call was
    // not sent (BreakerOpen), the call ran out of time (Deadline, Timeout), or the connection
    // failed or what came back was not valid HTTP (Connection). A genuine upstream problem.
    { Reason: not Reason.Response } => StatusCodes.Status502BadGateway,

    // C-007 rate limit, or I-002 same Idempotency-Key still in flight. Transient.
    //
    // Branch on the code, not the status: I-001 and I-002 are both 409 and their correct
    // handling is opposite. I-002 says "try again later". I-001 means the key holds a
    // successful decision made within the last 24 hours for a different request, so retrying
    // with that key returns the same 409 until that decision is 24 hours old. A request
    // identical to the one that made that decision never gets I-001.
    { Status: StatusCodes.Status429TooManyRequests } or { ErrorCode: "I-002" }
        => StatusCodes.Status503ServiceUnavailable,

    { Status: >= 500 } => StatusCodes.Status502BadGateway,

    // LexQ rejected this service's request, for example a missing fact (P-015), a body that
    // fails validation (C-001) or a group with no deployed version (P-019). Retrying it
    // unchanged fails the same way. The fix belongs in this service, so do not report it as an
    // upstream outage.
    _ => StatusCodes.Status500InternalServerError,
};

// LexqDecimal, the client's number type, keeps every digit the caller sent. A decimal holds at
// most 29, and ASP.NET Core rounds a longer fraction to fit without an error.
record Order(string? OrderId, LexqDecimal? PaymentAmount, string? CustomerTier);

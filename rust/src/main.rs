//! A pricing service: asks LexQ to apply discount rules to an order.

use std::env;
use std::error::Error;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use lexq::{Client, Decimal, ExecuteResult, Reason, Value, facts};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tracing::{error, info};

struct PricingService {
    client: Client,
    group_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Order {
    order_id: Option<String>,
    #[serde(default, with = "json_number")]
    payment_amount: Option<Decimal>,
    customer_tier: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PriceResponse {
    order_id: Option<String>,
    #[serde(with = "json_number")]
    final_price: Option<Decimal>,
    lexq_trace_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorResponse {
    error: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    lexq_error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lexq_trace_id: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt::init();

    // One client for the whole service. Its circuit breaker counts failed calls across requests,
    // so a client created for each request would never open it.
    let client = Client::builder(
        // The API key lives on the server only. It never ships to a browser.
        setting("LEXQ_API_KEY")?,
    )
    .base_url(env::var("LEXQ_API_URL").unwrap_or_else(|_| "https://api.lexq.io".into()))
    .build()?;
    let group_id = setting("LEXQ_GROUP_ID")?;

    let app = Router::new()
        .route("/price", post(price))
        // An order is well under 1 KB, and axum reads a body of up to 2 MB unless DefaultBodyLimit
        // sets another limit. It answers 413 to a body over that limit.
        .layer(DefaultBodyLimit::max(100 * 1024))
        .with_state(Arc::new(PricingService { client, group_id }));

    let listener = TcpListener::bind("127.0.0.1:3000").await?;
    info!("listening on {}", listener.local_addr()?);
    // axum::serve sets no limit on how long a caller can take to send its request. A proxy in front
    // of the service can set one.
    axum::serve(listener, app).await?;
    Ok(())
}

/// A pricing endpoint: asks LexQ to apply discount rules to an order. axum answers 415 when the
/// Content-Type is not JSON, 400 when the body is not JSON, and 422 when the JSON is not an
/// `Order`, such as one whose orderId is a number.
async fn price(State(service): State<Arc<PricingService>>, Json(order): Json<Order>) -> Response {
    // Facts your deployed policy expects. See GET /groups/{id}/requirements.
    let mut facts = facts! {
        "paymentAmount": order.payment_amount,
        "customerTier": order.customer_tier,
    };
    // When a fact that a rule reads is left out, LexQ answers P-015 with its name. The client sends
    // None as null, and a condition on null does not match: an order sent with
    // "paymentAmount": null would get 200 and a finalPrice of null. So a field that is missing or
    // null is left out.
    facts.retain(|_, fact| !fact.is_null());

    // failure_status is the fallback: what this service does when it cannot get LexQ's decision.
    // The service does not price an order without LexQ, so the fallback picks the error status to
    // answer with. A checkout that can go ahead without a discount would return the amount it was
    // sent instead.
    let mut call = service
        .client
        .execute(&service.group_id, facts, failure_status);
    if let Some(order_id) = &order.order_id {
        // Idempotency: when LexQ already priced this order successfully, a retry with the same key
        // and the same facts within 24 hours returns that decision instead of running the rules
        // again, unless a fault on LexQ's side keeps LexQ from finding it.
        call = call.idempotency_key(order_id);
    }

    // When the caller hangs up, axum drops this handler. That cancels the LexQ call, and the
    // fallback does not run. LexQ may still finish the decision. If it succeeds and the order has
    // an ID, the same order sent again within 24 hours gets that decision, unless a fault on LexQ's
    // side keeps LexQ from finding it.
    let decision = match call.await {
        Ok(ExecuteResult::Decision(decision)) => decision,
        Ok(ExecuteResult::Fallback { value, error }) => {
            error!(
                order_id = order.order_id,
                lexq_trace_id = error.trace_id(),
                %error,
                "rule evaluation failed"
            );

            // Surface the code. It is the stable identifier callers and dashboards branch on; the
            // message is not. When LexQ recorded the failed execution, as with a missing fact
            // (P-015), also surface its trace ID, so it can be stored next to the order like a
            // decision's trace ID.
            let body = ErrorResponse {
                error: "rule evaluation failed",
                lexq_error_code: error.error_code().map(str::to_owned),
                lexq_trace_id: error.trace_id().map(str::to_owned),
            };
            return (value, Json(body)).into_response();
        }
        Err(error) => {
            // An argument is out of range, such as a group ID of "..". The client sent nothing, and
            // the fallback did not run.
            error!(order_id = order.order_id, %error, "rule evaluation stopped");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };

    // LexQ reports a BLOCK action in the decision, not as an error, so without a check a blocked
    // order gets a price too. If your policy has a rule with that action, refuse the order here
    // when decision.generated_variables().get("isBlocked") is Some(&Value::Bool(true)), and store
    // decision.trace_id() with the refusal.

    // Correlate LexQ's audit trail with your own records: store decision.trace_id() next to the
    // order so you can later see exactly which rules priced it.
    info!(
        order_id = order.order_id,
        lexq_trace_id = decision.trace_id(),
        "order priced"
    );

    // A fact appears in mutated_facts only when a rule changed it. With no matching discount, the
    // amount in input_facts, as LexQ received it, is the final price. The client reads every number
    // in the facts as a Decimal with the digits LexQ sent.
    let changed = decision.mutated_facts().get("paymentAmount");
    let amount = changed.or(decision.input_facts().get("paymentAmount"));

    Json(PriceResponse {
        order_id: order.order_id,
        final_price: amount.and_then(Value::as_number).cloned(),
        lexq_trace_id: decision.trace_id().to_owned(),
    })
    .into_response()
}

/// Picks the status to answer with. Not every LexQ failure is an upstream outage, so they must not
/// all become 502. LexQ's status classifies the failure and the error code names it. The common
/// codes are listed at <https://docs.lexq.io/api/execution#error-handling>.
fn failure_status(error: &lexq::Error) -> StatusCode {
    match error.reason() {
        // The client refused to send what this service passed to it, such as an empty order ID or
        // one that a header cannot carry. Nothing reached LexQ, and the fix belongs in this
        // service.
        Reason::InvalidInput => StatusCode::INTERNAL_SERVER_ERROR,

        // An answer came back, but it is not a decision.
        Reason::Response => match (error.status(), error.error_code()) {
            // C-007 rate limit, or I-002 same Idempotency-Key still in flight. Transient.
            //
            // Branch on the code, not the status: I-001 and I-002 are both 409 and their correct
            // handling is opposite. I-002 says "try again later". I-001 means the key holds a
            // successful decision made within the last 24 hours for a different request, so
            // retrying with that key returns the same 409 until that decision is 24 hours old. A
            // request identical to the one that made that decision never gets I-001.
            (Some(429), _) | (_, Some("I-002")) => StatusCode::SERVICE_UNAVAILABLE,

            (Some(500..), _) => StatusCode::BAD_GATEWAY,

            // LexQ rejected this service's request, for example a missing fact (P-015), a body that
            // fails validation (C-001) or a group with no deployed version (P-019). Retrying it
            // unchanged fails the same way. The fix belongs in this service, so do not report it as
            // an upstream outage.
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        },

        // No answer from LexQ: the circuit breaker is open after repeated failures, so this call
        // was not sent (BreakerOpen), the call ran out of time (Deadline, Timeout), or the
        // connection failed or what came back was not valid HTTP (Connection). A genuine upstream
        // problem.
        _ => StatusCode::BAD_GATEWAY,
    }
}

/// Stops the service at startup when a setting is missing or empty.
fn setting(name: &str) -> Result<String, String> {
    match env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(format!("{name} is not set")),
    }
}

/// Reads and writes an amount as a JSON number with every digit. serde_json reads a number with a
/// fraction as an `f64`, which can lose digits, so this takes the text of the number instead.
mod json_number {
    use lexq::Decimal;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};
    use serde_json::value::RawValue;

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Decimal>, D::Error> {
        let text = Option::<Box<RawValue>>::deserialize(from)?;
        let amount = text.map(|text| text.get().parse());
        amount.transpose().map_err(de::Error::custom)
    }

    pub fn serialize<S: Serializer>(amount: &Option<Decimal>, to: S) -> Result<S::Ok, S::Error> {
        let text = amount.as_ref().map(Decimal::to_string);
        let number = text.map(RawValue::from_string).transpose();
        number.map_err(ser::Error::custom)?.serialize(to)
    }
}

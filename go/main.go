// A pricing service: asks LexQ to apply discount rules to an order.
package main

import (
	"bytes"
	"cmp"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"log/slog"
	"mime"
	"net/http"
	"os"
	"time"

	lexq "github.com/lexq-io/lexq-sdk-go"
)

type pricingService struct {
	client  *lexq.Client
	groupID string
}

type priceResponse struct {
	OrderID     any    `json:"orderId"`
	FinalPrice  any    `json:"finalPrice"`
	LexqTraceID string `json:"lexqTraceId"`
}

type errorResponse struct {
	Error         string `json:"error"`
	LexqErrorCode string `json:"lexqErrorCode,omitempty"`
	LexqTraceID   string `json:"lexqTraceId,omitempty"`
}

func main() {
	// One client for the whole service. Its circuit breaker counts failed calls across
	// requests, so a client created for each request would never open it.
	client, err := lexq.NewClient(
		// The API key lives on the server only. It never ships to a browser.
		os.Getenv("LEXQ_API_KEY"),
		lexq.WithBaseURL(cmp.Or(os.Getenv("LEXQ_API_URL"), "https://api.lexq.io")),
	)
	if err != nil {
		log.Fatal(err)
	}
	service := &pricingService{client: client, groupID: os.Getenv("LEXQ_GROUP_ID")}

	mux := http.NewServeMux()
	mux.HandleFunc("POST /price", service.price)
	server := &http.Server{
		Addr:    "localhost:3000",
		Handler: mux,
		// How long a caller can take to send its request. Go sets no limit by default.
		ReadTimeout: 10 * time.Second,
	}
	slog.Info("starting", "address", server.Addr)
	log.Fatal(server.ListenAndServe())
}

// price is a pricing endpoint: it asks LexQ to apply discount rules to an order.
func (s *pricingService) price(w http.ResponseWriter, r *http.Request) {
	// Accept only JSON. A browser sends text/plain from a page on any site without a CORS
	// preflight, so such a page could post orders here.
	mediaType, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type"))
	if mediaType != "application/json" {
		http.Error(w, "send the order as application/json", http.StatusUnsupportedMediaType)
		return
	}

	// An order is well under 1 KB, and Go reads a body of any size unless it is limited.
	// The whole body is read before the LexQ call, because only then does Go start to watch
	// for the caller hanging up.
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 100<<10))
	if err != nil {
		status := http.StatusBadRequest
		if _, tooLarge := errors.AsType[*http.MaxBytesError](err); tooLarge {
			status = http.StatusRequestEntityTooLarge
		}
		http.Error(w, http.StatusText(status), status)
		return
	}

	decoder := json.NewDecoder(bytes.NewReader(body))
	// Reads each number as a json.Number, which keeps the digits the caller sent. The
	// default, a float64, can lose digits of an amount or of an order ID.
	decoder.UseNumber()
	// A map, because a struct field of type json.Number would also accept an amount in
	// quotes, and LexQ would get a number where the caller sent a string.
	var order map[string]any
	// Decode stops at the end of the object, and json.Valid also checks what follows it.
	if err := decoder.Decode(&order); err != nil || !json.Valid(body) {
		http.Error(w, "send one JSON object", http.StatusBadRequest)
		return
	}

	// Facts your deployed policy expects. See GET /groups/{id}/requirements.
	//
	// When a fact that a rule reads is left out, LexQ answers P-015 with its name. The
	// client sends nil as null, and a condition on null does not match: an order sent with
	// "paymentAmount": null would get 200 and a finalPrice of null. So a field that is
	// missing or null is left out.
	facts := map[string]any{}
	for _, name := range []string{"paymentAmount", "customerTier"} {
		if order[name] != nil {
			facts[name] = order[name]
		}
	}

	var options []lexq.CallOption
	orderID := order["orderId"]
	if orderID != nil {
		// Idempotency: when LexQ already priced this order successfully, a retry with the
		// same key and the same facts within 24 hours returns that decision instead of
		// running the rules again, unless a fault on LexQ's side keeps LexQ from finding
		// it. A key is a string, so an order ID sent as a JSON number is converted first.
		options = append(options, lexq.WithIdempotencyKey(fmt.Sprint(orderID)))
	}

	// failureStatus is the fallback: what this service does when it cannot get LexQ's
	// decision. The service does not price an order without LexQ, so the fallback picks the
	// error status to answer with. A checkout that can go ahead without a discount would
	// return the amount it was sent instead.
	result, err := lexq.Execute(r.Context(), s.client, s.groupID, facts, failureStatus, options...)
	if err != nil {
		// The fallback did not run. Either the caller hung up, which cancels r.Context()
		// and with it the LexQ call, or an argument is out of range, such as an empty group
		// ID. LexQ may still finish a canceled call. If it succeeds and the order has an
		// ID, the same order sent again within 24 hours gets that decision, unless a fault
		// on LexQ's side keeps LexQ from finding it.
		slog.Error("rule evaluation stopped", "orderId", orderID, "error", err)
		http.Error(w, http.StatusText(http.StatusInternalServerError), http.StatusInternalServerError)
		return
	}

	decision, ok := result.Decision()
	if !ok {
		failed, _ := errors.AsType[*lexq.Error](result.Err)
		slog.Error("rule evaluation failed", "orderId", orderID, "lexqTraceId", failed.TraceID, "error", failed)

		// Surface the code. It is the stable identifier callers and dashboards branch on;
		// the message is not. When LexQ recorded the failed execution, as with a missing
		// fact (P-015), also surface its trace ID, so it can be stored next to the order
		// like a decision's trace ID.
		respond(w, result.Value, errorResponse{
			Error:         "rule evaluation failed",
			LexqErrorCode: failed.ErrorCode,
			LexqTraceID:   failed.TraceID,
		})
		return
	}

	// LexQ reports a BLOCK action in the decision, not as an error, so without a check a
	// blocked order gets a price too. If your policy has a rule with that action, refuse
	// the order here when decision.GeneratedVariables["isBlocked"] is true, and store
	// decision.TraceID with the refusal.

	// Correlate LexQ's audit trail with your own records: store decision.TraceID next to
	// the order so you can later see exactly which rules priced it.
	slog.Info("order priced", "orderId", orderID, "lexqTraceId", decision.TraceID)

	respond(w, http.StatusOK, priceResponse{
		OrderID: orderID,
		// A fact appears in MutatedFacts only when a rule changed it. With no matching
		// discount, the amount in InputFacts, as LexQ received it, is the final price. The
		// client reads every number in the facts as a json.Number, which the response
		// writes with the digits LexQ sent.
		FinalPrice:  cmp.Or(decision.MutatedFacts["paymentAmount"], decision.InputFacts["paymentAmount"]),
		LexqTraceID: decision.TraceID,
	})
}

// failureStatus picks the status to answer with. Not every LexQ failure is an upstream
// outage, so they must not all become 502. LexQ's status classifies the failure and the
// error code names it. The common codes are listed at
// https://docs.lexq.io/api/execution#error-handling.
func failureStatus(failed *lexq.Error) (int, error) {
	switch {
	case failed.Reason == lexq.ReasonInvalidInput:
		// The client refused to send what this service passed to it, such as an empty order
		// ID or one that a header cannot carry. Nothing reached LexQ, and the fix belongs in
		// this service.
		return http.StatusInternalServerError, nil
	case failed.Reason != lexq.ReasonResponse:
		// No answer from LexQ: the circuit breaker is open after repeated failures, so this
		// call was not sent (ReasonBreakerOpen), the call ran out of time (ReasonDeadline,
		// ReasonTimeout), or the connection failed or what came back was not valid HTTP
		// (ReasonConnection). A genuine upstream problem.
		return http.StatusBadGateway, nil
	case failed.Status == http.StatusTooManyRequests || failed.ErrorCode == "I-002":
		// C-007 rate limit, or I-002 same Idempotency-Key still in flight. Transient.
		//
		// Branch on the code, not the status: I-001 and I-002 are both 409 and their correct
		// handling is opposite. I-002 says "try again later". I-001 means the key holds a
		// successful decision made within the last 24 hours for a different request, so
		// retrying with that key returns the same 409 until that decision is 24 hours old. A
		// request identical to the one that made that decision never gets I-001.
		return http.StatusServiceUnavailable, nil
	case failed.Status >= 500:
		return http.StatusBadGateway, nil
	default:
		// LexQ rejected this service's request, for example a missing fact (P-015), a body
		// that fails validation (C-001) or a group with no deployed version (P-019). Retrying
		// it unchanged fails the same way. The fix belongs in this service, so do not report
		// it as an upstream outage.
		return http.StatusInternalServerError, nil
	}
}

func respond(w http.ResponseWriter, status int, body any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	if err := json.NewEncoder(w).Encode(body); err != nil {
		slog.Error("could not write the response", "error", err)
	}
}

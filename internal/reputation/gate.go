package reputation

import "context"

// GateAction represents the action the reputation gate should take.
type GateAction string

const (
	// GateAccept means the sender has sufficient reputation.
	GateAccept GateAction = "accept"

	// GateChallenge means the sender must prove intent (e.g. payment).
	GateChallenge GateAction = "challenge"

	// GateReject means the sender's reputation is too low; reject outright.
	GateReject GateAction = "reject"
)

// EvaluateGate resolves the reputation for the given EHLO hostname and sender
// domain, then returns the gate action and the effective score.
//
// Decision logic:
//   - score >= GateThreshold  -> Accept
//   - score <  RejectFloor    -> Reject
//   - otherwise               -> Challenge
//
// On error the gate fails open: it returns GateAccept with Neutral score.
func (e *Engine) EvaluateGate(ctx context.Context, ehloHostname, senderDomain string) (GateAction, float64, error) {
	key := e.resolver.ResolvePreData(ehloHostname, senderDomain)

	score, err := e.ResolveScore(ctx, key)
	if err != nil {
		// Fail open: accept with neutral score.
		return GateAccept, Neutral, nil
	}

	switch {
	case score >= e.config.GateThreshold:
		return GateAccept, score, nil
	case score < e.config.RejectFloor:
		return GateReject, score, nil
	default:
		return GateChallenge, score, nil
	}
}

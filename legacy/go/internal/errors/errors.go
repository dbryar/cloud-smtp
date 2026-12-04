// Package errors provides domain error types for the OpenCALL API.
package errors

import (
	"errors"
	"fmt"
)

// Code represents an OpenCALL error code.
type Code string

const (
	NotFound         Code = "MAILBOX_NOT_FOUND"
	Unauthorized     Code = "UNAUTHORIZED"
	Forbidden        Code = "FORBIDDEN"
	UnknownOperation Code = "UNKNOWN_OPERATION"
	RateLimited      Code = "RATE_LIMITED"
	InvalidArgs      Code = "INVALID_ARGS"
	Conflict         Code = "CONFLICT"
	Internal         Code = "INTERNAL"
	Unavailable      Code = "UNAVAILABLE"
)

// Sentinel errors for errors.Is matching.
var (
	ErrNotFound         = &DomainError{Code: NotFound}
	ErrUnauthorized     = &DomainError{Code: Unauthorized}
	ErrForbidden        = &DomainError{Code: Forbidden}
	ErrUnknownOperation = &DomainError{Code: UnknownOperation}
	ErrRateLimited      = &DomainError{Code: RateLimited}
	ErrInvalidArgs      = &DomainError{Code: InvalidArgs}
	ErrConflict         = &DomainError{Code: Conflict}
	ErrInternal         = &DomainError{Code: Internal}
)

// DomainError is an error with an OpenCALL error code.
type DomainError struct {
	Code    Code
	Message string
	Cause   error
}

func (e *DomainError) Error() string {
	if e.Message == "" {
		return string(e.Code)
	}
	return fmt.Sprintf("%s: %s", e.Code, e.Message)
}

func (e *DomainError) Unwrap() error {
	return e.Cause
}

func (e *DomainError) Is(target error) bool {
	t, ok := target.(*DomainError)
	if !ok {
		return false
	}
	return e.Code == t.Code
}

// New creates a DomainError with the given code and message.
func New(code Code, message string) *DomainError {
	return &DomainError{Code: code, Message: message}
}

// Wrap creates a DomainError wrapping a cause.
func Wrap(code Code, message string, cause error) *DomainError {
	return &DomainError{Code: code, Message: message, Cause: cause}
}

// As is a convenience re-export of errors.As.
func As(err error, target any) bool {
	return errors.As(err, target)
}

// Is is a convenience re-export of errors.Is.
func Is(err, target error) bool {
	return errors.Is(err, target)
}

// CallError is the error block in an OpenCALL response envelope.
type CallError struct {
	Code    string `json:"code"`
	Message string `json:"message"`
	Cause   any    `json:"cause,omitempty"`
}

// ToCallError converts any error to a CallError for the response envelope.
func ToCallError(err error) *CallError {
	var domErr *DomainError
	if errors.As(err, &domErr) {
		return &CallError{
			Code:    string(domErr.Code),
			Message: domErr.Message,
		}
	}
	return &CallError{
		Code:    string(Internal),
		Message: err.Error(),
	}
}

// HTTPStatus returns the HTTP status code for an error.
// Per OpenCALL: domain errors return 200, protocol errors return 4xx/5xx.
func HTTPStatus(err error) int {
	var domErr *DomainError
	if !errors.As(err, &domErr) {
		return 500
	}
	switch domErr.Code {
	case Unauthorized:
		return 401
	case Forbidden:
		return 403
	case RateLimited:
		return 429
	case InvalidArgs, UnknownOperation:
		return 400
	case Internal:
		return 500
	case Unavailable:
		return 503
	default:
		// Domain errors (NotFound, Conflict, etc.) return HTTP 200
		// with state=error in the response envelope
		return 200
	}
}

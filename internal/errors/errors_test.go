package errors

import (
	"errors"
	"testing"
)

func TestDomainError_Error(t *testing.T) {
	err := New(NotFound, "mailbox not found")
	if err.Error() != "MAILBOX_NOT_FOUND: mailbox not found" {
		t.Fatalf("unexpected error message: %s", err.Error())
	}
}

func TestDomainError_Is(t *testing.T) {
	err := New(NotFound, "mailbox not found")
	if !errors.Is(err, ErrNotFound) {
		t.Fatal("expected errors.Is to match ErrNotFound")
	}
}

func TestDomainError_As(t *testing.T) {
	err := Wrap(NotFound, "not found", nil)
	var domErr *DomainError
	if !errors.As(err, &domErr) {
		t.Fatal("expected errors.As to extract DomainError")
	}
	if domErr.Code != NotFound {
		t.Fatalf("expected code %s, got %s", NotFound, domErr.Code)
	}
}

func TestDomainError_WithCause(t *testing.T) {
	cause := errors.New("database connection failed")
	err := Wrap(Internal, "store failed", cause)
	if !errors.Is(err, cause) {
		t.Fatal("expected cause to be unwrappable")
	}
}

func TestToCallError(t *testing.T) {
	err := New(NotFound, "mailbox admin@example.com not found")
	ce := ToCallError(err)
	if ce.Code != string(NotFound) {
		t.Fatalf("expected code %s, got %s", NotFound, ce.Code)
	}
	if ce.Message != "mailbox admin@example.com not found" {
		t.Fatalf("unexpected message: %s", ce.Message)
	}
}

func TestToCallError_NonDomainError(t *testing.T) {
	err := errors.New("something broke")
	ce := ToCallError(err)
	if ce.Code != string(Internal) {
		t.Fatalf("expected code %s, got %s", Internal, ce.Code)
	}
}

func TestHTTPStatus(t *testing.T) {
	tests := []struct {
		code     Code
		expected int
	}{
		{NotFound, 200},
		{Unauthorized, 401},
		{Forbidden, 403},
		{RateLimited, 429},
		{InvalidArgs, 400},
		{UnknownOperation, 400},
		{Internal, 500},
	}
	for _, tt := range tests {
		got := HTTPStatus(New(tt.code, "test"))
		if got != tt.expected {
			t.Errorf("HTTPStatus(%s) = %d, want %d", tt.code, got, tt.expected)
		}
	}
}

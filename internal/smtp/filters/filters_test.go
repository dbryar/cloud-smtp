package filters

import (
	"testing"
	"time"
)

func TestIPRateLimiter_Allow(t *testing.T) {
	rl := NewIPRateLimiter(3, time.Minute)

	for i := 0; i < 3; i++ {
		if !rl.Allow("192.168.1.1") {
			t.Fatalf("request %d should be allowed", i+1)
		}
	}

	if rl.Allow("192.168.1.1") {
		t.Fatal("4th request should be denied")
	}
}

func TestIPRateLimiter_DifferentIPs(t *testing.T) {
	rl := NewIPRateLimiter(1, time.Minute)

	if !rl.Allow("1.1.1.1") {
		t.Fatal("first IP should be allowed")
	}
	if !rl.Allow("2.2.2.2") {
		t.Fatal("second IP should be allowed")
	}
}

func TestIPRateLimiter_WindowReset(t *testing.T) {
	rl := NewIPRateLimiter(1, 10*time.Millisecond)

	if !rl.Allow("1.1.1.1") {
		t.Fatal("first should be allowed")
	}
	if rl.Allow("1.1.1.1") {
		t.Fatal("second should be denied")
	}

	time.Sleep(15 * time.Millisecond)

	if !rl.Allow("1.1.1.1") {
		t.Fatal("should be allowed after window reset")
	}
}

func TestGreylister_FirstAttempt(t *testing.T) {
	gl := NewGreylister(100*time.Millisecond, time.Minute)

	err := gl.Check("1.1.1.1", "sender@a.com", "rcpt@b.com")
	if err == nil {
		t.Fatal("first attempt should be greylisted")
	}
}

func TestGreylister_AfterDelay(t *testing.T) {
	gl := NewGreylister(10*time.Millisecond, time.Minute)

	gl.Check("1.1.1.1", "sender@a.com", "rcpt@b.com")
	time.Sleep(15 * time.Millisecond)

	err := gl.Check("1.1.1.1", "sender@a.com", "rcpt@b.com")
	if err != nil {
		t.Fatalf("should be accepted after delay: %v", err)
	}
}

func TestGreylister_BeforeDelay(t *testing.T) {
	gl := NewGreylister(time.Second, time.Minute)

	gl.Check("1.1.1.1", "sender@a.com", "rcpt@b.com")
	err := gl.Check("1.1.1.1", "sender@a.com", "rcpt@b.com")
	if err == nil {
		t.Fatal("should still be greylisted before delay")
	}
}

func TestGreylister_Cleanup(t *testing.T) {
	gl := NewGreylister(time.Millisecond, 10*time.Millisecond)

	gl.Check("1.1.1.1", "sender@a.com", "rcpt@b.com")
	time.Sleep(15 * time.Millisecond)

	gl.Cleanup()

	if len(gl.entries) != 0 {
		t.Fatalf("entries = %d after cleanup, want 0", len(gl.entries))
	}
}

func TestSPFResult_Constants(t *testing.T) {
	if SPFPass != "pass" {
		t.Error("SPFPass should be 'pass'")
	}
	if SPFFail != "fail" {
		t.Error("SPFFail should be 'fail'")
	}
	if SPFNone != "none" {
		t.Error("SPFNone should be 'none'")
	}
}

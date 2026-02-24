package dkim

import (
	"crypto/x509"
	"encoding/pem"
	"strings"
	"testing"
)

func TestGenerateKeyPair(t *testing.T) {
	kp, err := GenerateKeyPair("default")
	if err != nil {
		t.Fatalf("GenerateKeyPair returned error: %v", err)
	}

	if kp.Selector != "default" {
		t.Errorf("Selector = %q, want %q", kp.Selector, "default")
	}

	// Verify private key is valid PEM.
	privBlock, _ := pem.Decode([]byte(kp.PrivatePEM))
	if privBlock == nil {
		t.Fatal("PrivatePEM is not valid PEM")
	}
	if privBlock.Type != "RSA PRIVATE KEY" {
		t.Errorf("PrivatePEM block type = %q, want %q", privBlock.Type, "RSA PRIVATE KEY")
	}

	// Verify public key is valid PEM.
	pubBlock, _ := pem.Decode([]byte(kp.PublicPEM))
	if pubBlock == nil {
		t.Fatal("PublicPEM is not valid PEM")
	}
	if pubBlock.Type != "PUBLIC KEY" {
		t.Errorf("PublicPEM block type = %q, want %q", pubBlock.Type, "PUBLIC KEY")
	}
}

func TestGenerateKeyPairDNSRecord(t *testing.T) {
	kp, err := GenerateKeyPair("mail2024")
	if err != nil {
		t.Fatalf("GenerateKeyPair returned error: %v", err)
	}

	prefix := "v=DKIM1; k=rsa; p="
	if !strings.HasPrefix(kp.DNSRecord, prefix) {
		t.Errorf("DNSRecord does not start with %q: %s", prefix, kp.DNSRecord)
	}

	// Ensure the base64 portion has no line breaks.
	b64Part := strings.TrimPrefix(kp.DNSRecord, prefix)
	if strings.ContainsAny(b64Part, "\r\n") {
		t.Error("DNSRecord base64 portion contains line breaks")
	}
}

func TestGenerateKeyPairDNSHost(t *testing.T) {
	kp, err := GenerateKeyPair("selector1")
	if err != nil {
		t.Fatalf("GenerateKeyPair returned error: %v", err)
	}

	expected := "selector1._domainkey"
	if kp.DNSHost != expected {
		t.Errorf("DNSHost = %q, want %q", kp.DNSHost, expected)
	}
}

func TestPrivateKeyParsesBack(t *testing.T) {
	kp, err := GenerateKeyPair("test")
	if err != nil {
		t.Fatalf("GenerateKeyPair returned error: %v", err)
	}

	block, _ := pem.Decode([]byte(kp.PrivatePEM))
	if block == nil {
		t.Fatal("failed to decode private PEM")
	}

	privKey, err := x509.ParsePKCS1PrivateKey(block.Bytes)
	if err != nil {
		t.Fatalf("failed to parse private key: %v", err)
	}

	if err := privKey.Validate(); err != nil {
		t.Fatalf("private key validation failed: %v", err)
	}

	if privKey.N.BitLen() != 2048 {
		t.Errorf("key size = %d bits, want 2048", privKey.N.BitLen())
	}
}

func TestDifferentSelectors(t *testing.T) {
	selectors := []string{"default", "mail2024", "s1", "dkim-key"}

	for _, sel := range selectors {
		t.Run(sel, func(t *testing.T) {
			kp, err := GenerateKeyPair(sel)
			if err != nil {
				t.Fatalf("GenerateKeyPair(%q) returned error: %v", sel, err)
			}

			if kp.Selector != sel {
				t.Errorf("Selector = %q, want %q", kp.Selector, sel)
			}

			expectedHost := sel + "._domainkey"
			if kp.DNSHost != expectedHost {
				t.Errorf("DNSHost = %q, want %q", kp.DNSHost, expectedHost)
			}

			if !strings.HasPrefix(kp.DNSRecord, "v=DKIM1; k=rsa; p=") {
				t.Errorf("DNSRecord has wrong prefix: %s", kp.DNSRecord)
			}
		})
	}
}

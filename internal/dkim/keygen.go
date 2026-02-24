package dkim

import (
	"crypto/rand"
	"crypto/rsa"
	"crypto/x509"
	"encoding/base64"
	"encoding/pem"
	"fmt"
)

// KeyPair holds the generated DKIM key material and DNS record information.
type KeyPair struct {
	Selector   string
	PrivatePEM string
	PublicPEM  string
	DNSRecord  string
	DNSHost    string
}

// GenerateKeyPair generates a 2048-bit RSA key pair for DKIM signing
// and returns the key material along with the DNS TXT record value.
func GenerateKeyPair(selector string) (*KeyPair, error) {
	privateKey, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		return nil, fmt.Errorf("generating RSA key: %w", err)
	}

	// Encode private key to PEM.
	privDER := x509.MarshalPKCS1PrivateKey(privateKey)
	privPEM := pem.EncodeToMemory(&pem.Block{
		Type:  "RSA PRIVATE KEY",
		Bytes: privDER,
	})

	// Encode public key to PEM (PKIX format).
	pubDER, err := x509.MarshalPKIXPublicKey(&privateKey.PublicKey)
	if err != nil {
		return nil, fmt.Errorf("marshalling public key: %w", err)
	}
	pubPEM := pem.EncodeToMemory(&pem.Block{
		Type:  "PUBLIC KEY",
		Bytes: pubDER,
	})

	// Build DNS TXT record value with base64-encoded DER public key.
	pubB64 := base64.StdEncoding.EncodeToString(pubDER)
	dnsRecord := fmt.Sprintf("v=DKIM1; k=rsa; p=%s", pubB64)

	return &KeyPair{
		Selector:   selector,
		PrivatePEM: string(privPEM),
		PublicPEM:  string(pubPEM),
		DNSRecord:  dnsRecord,
		DNSHost:    fmt.Sprintf("%s._domainkey", selector),
	}, nil
}

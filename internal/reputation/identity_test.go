package reputation

import (
	"testing"
)

func TestCompositeKey_String(t *testing.T) {
	tests := []struct {
		name string
		key  CompositeKey
		want string
	}{
		{
			name: "dkim fingerprint present uses dkim prefix",
			key: CompositeKey{
				MTAOrgDomain:    "bigcorp.com",
				SenderDomain:    "bigcorp.com",
				DKIMFingerprint: "abc123def456",
			},
			want: "dkim:abc123def456:bigcorp.com",
		},
		{
			name: "mta+sender when no dkim",
			key: CompositeKey{
				MTAOrgDomain: "mailgun.org",
				SenderDomain: "bigcorp.com",
			},
			want: "mta+sender:mailgun.org:bigcorp.com",
		},
		{
			name: "mta only when no sender domain",
			key: CompositeKey{
				MTAOrgDomain: "mailgun.org",
			},
			want: "mta:mailgun.org",
		},
		{
			name: "unknown when all fields empty",
			key:  CompositeKey{},
			want: "unknown",
		},
		{
			name: "dkim takes priority over mta+sender",
			key: CompositeKey{
				MTAOrgDomain:    "relay.com",
				SenderDomain:    "sender.com",
				DKIMFingerprint: "fingerprint",
			},
			want: "dkim:fingerprint:sender.com",
		},
		{
			name: "dkim with empty sender domain",
			key: CompositeKey{
				MTAOrgDomain:    "relay.com",
				DKIMFingerprint: "fp",
			},
			want: "dkim:fp:",
		},
		{
			name: "sender domain with empty mta org domain",
			key: CompositeKey{
				SenderDomain: "example.com",
			},
			want: "mta+sender::example.com",
		},
		{
			name: "special characters in fingerprint",
			key: CompositeKey{
				DKIMFingerprint: "sha256:abc/def+ghi=",
				SenderDomain:    "example.com",
			},
			want: "dkim:sha256:abc/def+ghi=:example.com",
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := tt.key.String()
			if got != tt.want {
				t.Errorf("CompositeKey.String() = %q, want %q", got, tt.want)
			}
		})
	}
}

func TestCompositeKey_Stage(t *testing.T) {
	tests := []struct {
		name string
		key  CompositeKey
		want string
	}{
		{
			name: "post-data when dkim present",
			key: CompositeKey{
				MTAOrgDomain:    "bigcorp.com",
				SenderDomain:    "bigcorp.com",
				DKIMFingerprint: "abc123",
			},
			want: "post-data",
		},
		{
			name: "rcpt-to when sender domain present",
			key: CompositeKey{
				MTAOrgDomain: "mailgun.org",
				SenderDomain: "bigcorp.com",
			},
			want: "rcpt-to",
		},
		{
			name: "connect when only mta org domain",
			key: CompositeKey{
				MTAOrgDomain: "mailgun.org",
			},
			want: "connect",
		},
		{
			name: "unknown when all empty",
			key:  CompositeKey{},
			want: "unknown",
		},
		{
			name: "dkim takes priority for stage",
			key: CompositeKey{
				MTAOrgDomain:    "relay.com",
				SenderDomain:    "sender.com",
				DKIMFingerprint: "fp",
			},
			want: "post-data",
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := tt.key.Stage()
			if got != tt.want {
				t.Errorf("CompositeKey.Stage() = %q, want %q", got, tt.want)
			}
		})
	}
}

func TestIdentityResolver_ResolvePreData(t *testing.T) {
	resolver := &IdentityResolver{}

	tests := []struct {
		name           string
		ehloHostname   string
		senderDomain   string
		wantMTAOrg     string
		wantSender     string
		wantDKIM       string
		wantStage      string
	}{
		{
			name:         "normal hostname and domain",
			ehloHostname: "mail4.bigcorp.com",
			senderDomain: "bigcorp.com",
			wantMTAOrg:   "bigcorp.com",
			wantSender:   "bigcorp.com",
			wantStage:    "rcpt-to",
		},
		{
			name:         "relay hostname differs from sender",
			ehloHostname: "o1.ptr1234.mailgun.org",
			senderDomain: "clientdomain.com",
			wantMTAOrg:   "mailgun.org",
			wantSender:   "clientdomain.com",
			wantStage:    "rcpt-to",
		},
		{
			name:         "empty hostname",
			ehloHostname: "",
			senderDomain: "example.com",
			wantMTAOrg:   "",
			wantSender:   "example.com",
			wantStage:    "rcpt-to",
		},
		{
			name:         "empty sender domain",
			ehloHostname: "mail.example.com",
			senderDomain: "",
			wantMTAOrg:   "example.com",
			wantSender:   "",
			wantStage:    "connect",
		},
		{
			name:         "both empty",
			ehloHostname: "",
			senderDomain: "",
			wantMTAOrg:   "",
			wantSender:   "",
			wantStage:    "unknown",
		},
		{
			name:         "IP literal hostname",
			ehloHostname: "[10.0.0.1]",
			senderDomain: "example.com",
			wantMTAOrg:   "10.0.0.1",
			wantSender:   "example.com",
			wantStage:    "rcpt-to",
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			key := resolver.ResolvePreData(tt.ehloHostname, tt.senderDomain)
			if key.MTAOrgDomain != tt.wantMTAOrg {
				t.Errorf("MTAOrgDomain = %q, want %q", key.MTAOrgDomain, tt.wantMTAOrg)
			}
			if key.SenderDomain != tt.wantSender {
				t.Errorf("SenderDomain = %q, want %q", key.SenderDomain, tt.wantSender)
			}
			if key.DKIMFingerprint != "" {
				t.Errorf("DKIMFingerprint = %q, want empty", key.DKIMFingerprint)
			}
			if key.Stage() != tt.wantStage {
				t.Errorf("Stage() = %q, want %q", key.Stage(), tt.wantStage)
			}
		})
	}
}

func TestIdentityResolver_ResolvePostData(t *testing.T) {
	resolver := &IdentityResolver{}

	tests := []struct {
		name            string
		ehloHostname    string
		senderDomain    string
		dkimFingerprint string
		wantMTAOrg      string
		wantSender      string
		wantDKIM        string
		wantStage       string
		wantString      string
	}{
		{
			name:            "full identity with dkim",
			ehloHostname:    "mail4.bigcorp.com",
			senderDomain:    "bigcorp.com",
			dkimFingerprint: "sha256:abcdef123456",
			wantMTAOrg:      "bigcorp.com",
			wantSender:      "bigcorp.com",
			wantDKIM:        "sha256:abcdef123456",
			wantStage:       "post-data",
			wantString:      "dkim:sha256:abcdef123456:bigcorp.com",
		},
		{
			name:            "relay with dkim",
			ehloHostname:    "o1.ptr1234.mailgun.org",
			senderDomain:    "clientdomain.com",
			dkimFingerprint: "fp-abc",
			wantMTAOrg:      "mailgun.org",
			wantSender:      "clientdomain.com",
			wantDKIM:        "fp-abc",
			wantStage:       "post-data",
			wantString:      "dkim:fp-abc:clientdomain.com",
		},
		{
			name:            "empty dkim falls back to mta+sender",
			ehloHostname:    "mail.example.com",
			senderDomain:    "example.com",
			dkimFingerprint: "",
			wantMTAOrg:      "example.com",
			wantSender:      "example.com",
			wantDKIM:        "",
			wantStage:       "rcpt-to",
			wantString:      "mta+sender:example.com:example.com",
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			key := resolver.ResolvePostData(tt.ehloHostname, tt.senderDomain, tt.dkimFingerprint)
			if key.MTAOrgDomain != tt.wantMTAOrg {
				t.Errorf("MTAOrgDomain = %q, want %q", key.MTAOrgDomain, tt.wantMTAOrg)
			}
			if key.SenderDomain != tt.wantSender {
				t.Errorf("SenderDomain = %q, want %q", key.SenderDomain, tt.wantSender)
			}
			if key.DKIMFingerprint != tt.wantDKIM {
				t.Errorf("DKIMFingerprint = %q, want %q", key.DKIMFingerprint, tt.wantDKIM)
			}
			if key.Stage() != tt.wantStage {
				t.Errorf("Stage() = %q, want %q", key.Stage(), tt.wantStage)
			}
			if key.String() != tt.wantString {
				t.Errorf("String() = %q, want %q", key.String(), tt.wantString)
			}
		})
	}
}

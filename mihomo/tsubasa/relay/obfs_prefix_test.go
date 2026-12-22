package relay

import (
	"testing"

	"github.com/AFK-in-RL/tsubasa/crypto"
	"github.com/AFK-in-RL/tsubasa/internal/obfs"
	"github.com/AFK-in-RL/tsubasa/sizing"
)

func TestConfigValidateAndObfsModePrefixes(t *testing.T) {
	cases := map[string]obfs.Mode{
		"":     obfs.ModePlain,
		"none": obfs.ModePlain,
		"tls":  obfs.ModeTLS,
		"quic": obfs.ModeQUIC,
		"dtls": obfs.ModeDTLS,
	}
	psk := crypto.DerivePSK("test")
	for prefix, want := range cases {
		cfg := Config{
			PSK:        psk,
			MaxWire:    1452,
			Policy:     sizing.Auto,
			Obfs:       true,
			ObfsPrefix: prefix,
		}
		if err := cfg.Validate(); err != nil {
			t.Fatalf("obfs prefix %q rejected: %v", prefix, err)
		}
		if got := cfg.obfsMode(); got != want {
			t.Fatalf("ObfsPrefix %q mapped to %v, want %v", prefix, got, want)
		}
	}
}

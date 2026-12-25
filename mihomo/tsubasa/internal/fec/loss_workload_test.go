// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package fec

import (
	"bytes"
	"fmt"
	"math/rand"
	"testing"
	"time"
)

// The loss workload borrows its budget shape from Yamabiko's fixed verification
// harness: many fixed-size datagrams, a fixed loss share, and repair count sized
// for the generation. It is seeded, so every run fails or passes identically.
const (
	lossWorkloadPackets = 25000
	lossWorkloadPayload = 1200
	lossWorkloadEvery   = 10 // lose every tenth source: exactly 10%
	lossWorkloadGenSize = 16
	lossWorkloadRepairs = 3
	lossWorkloadMaxHeld = 4 << 20
	lossWorkloadSeed    = 1
)

type lossWorkloadResult struct {
	packets       int
	bytes         int
	lost          int
	delivered     int
	reconstructed int
	peakEncoder   int
	peakDecoder   int
	elapsed       time.Duration
}

func decoderHeldBytes(d *Decoder) int {
	n := 0
	for _, gs := range d.gens {
		if gs == nil {
			continue
		}
		for _, p := range gs.have {
			n += len(p)
		}
		for _, r := range gs.repairs {
			n += len(r.coded)
		}
	}
	return n
}

func runFECLossWorkload() lossWorkloadResult {
	base := make([]byte, lossWorkloadPackets*lossWorkloadPayload)
	rng := rand.New(rand.NewSource(lossWorkloadSeed))
	rng.Read(base)
	payloads := make([][]byte, lossWorkloadPackets)
	for i := range payloads {
		payloads[i] = base[i*lossWorkloadPayload : (i+1)*lossWorkloadPayload]
	}

	enc := NewEncoder()
	enc.SetRetention(256, 2<<20, 800*time.Millisecond)
	dec := NewDecoder(256)
	dec.SetRetention(256, 400*time.Millisecond)

	delivered := make([]bool, lossWorkloadPackets)
	res := lossWorkloadResult{packets: lossWorkloadPackets, bytes: len(base)}
	start := time.Now()
	for gStart := 0; gStart < lossWorkloadPackets; gStart += lossWorkloadGenSize {
		gEnd := gStart + lossWorkloadGenSize
		if gEnd > lossWorkloadPackets {
			gEnd = lossWorkloadPackets
		}
		for i := gStart; i < gEnd; i++ {
			enc.AddSource(payloads[i])
		}
		metas, coded := enc.Seal(lossWorkloadRepairs)
		if len(metas) == 0 {
			panic("empty generation sealed")
		}
		gen := metas[0].Gen
		take := func(recs []Recovered) {
			for _, r := range recs {
				global := int(r.Gen)*lossWorkloadGenSize + r.Idx
				if global < 0 || global >= lossWorkloadPackets {
					panic(fmt.Sprintf("decoder emitted out-of-range index %d: %d", r.Gen, r.Idx))
				}
				if !bytes.Equal(r.Payload, payloads[global]) {
					panic(fmt.Sprintf("payload for %d does not match", global))
				}
				if delivered[global] {
					panic(fmt.Sprintf("source %d delivered twice", global))
				}
				delivered[global] = true
				res.delivered++
				if r.Reconstructed {
					res.reconstructed++
				}
			}
		}
		for i := gStart; i < gEnd; i++ {
			if i%lossWorkloadEvery == lossWorkloadEvery-1 {
				res.lost++
				continue
			}
			take(dec.AddSource(gen, i-gStart, payloads[i]))
		}
		if h := decoderHeldBytes(dec); h > res.peakDecoder {
			res.peakDecoder = h
		}
		for i := range metas {
			take(dec.AddRepair(metas[i], coded[i]))
		}
		if h := decoderHeldBytes(dec); h > res.peakDecoder {
			res.peakDecoder = h
		}
		if k := enc.KeptBytes(); k > res.peakEncoder {
			res.peakEncoder = k
		}
	}
	res.elapsed = time.Since(start)
	return res
}

// TestFECLossWorkload pins deliverability, reconstruction count and memory for
// a seeded 25,000 x 1,200 B workload at 10% source loss with 3 repairs per
// 16-source generation. It mirrors the budget-style verification used by the
// Yamabiko FEC harness without copying its code. Run with -v for the numbers.
func TestFECLossWorkload(t *testing.T) {
	res := runFECLossWorkload()
	if res.lost != lossWorkloadPackets/lossWorkloadEvery {
		t.Fatalf("lost %d sources, want %d", res.lost, lossWorkloadPackets/lossWorkloadEvery)
	}
	if res.delivered != res.packets {
		t.Fatalf("delivered %d of %d sources", res.delivered, res.packets)
	}
	if res.reconstructed != res.lost {
		t.Fatalf("reconstructed %d, want %d", res.reconstructed, res.lost)
	}
	if res.peakDecoder > lossWorkloadMaxHeld+65536 {
		t.Fatalf("decoder held %d B, over budget %d B", res.peakDecoder, lossWorkloadMaxHeld+65536)
	}
	if res.peakEncoder > 2<<20 {
		t.Fatalf("encoder retained %d B, over retention budget %d B", res.peakEncoder, 2<<20)
	}
	if res.elapsed > 3*time.Second {
		t.Fatalf("workload took %s, want at most 3s", res.elapsed)
	}
	mbps := float64(res.bytes*8) / res.elapsed.Seconds() / 1e6
	t.Logf("packets=%d payload=%d lost=%d delivered=%d reconstructed=%d peakDecoder=%d peakEncoder=%d elapsed=%s throughput=%.1f Mbps",
		res.packets, lossWorkloadPayload, res.lost, res.delivered, res.reconstructed, res.peakDecoder, res.peakEncoder, res.elapsed, mbps)
}

// BenchmarkFECLossWorkload measures the same deterministic encode + loss +
// recover path end to end; MB/s is payload bytes over the reported ns/op.
func BenchmarkFECLossWorkload(b *testing.B) {
	b.SetBytes(lossWorkloadPackets * lossWorkloadPayload)
	b.ReportAllocs()
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		res := runFECLossWorkload()
		if res.delivered != res.packets || res.reconstructed != res.lost {
			b.Fatalf("delivered %d/%d reconstructed %d/%d", res.delivered, res.packets, res.reconstructed, res.lost)
		}
		b.ReportMetric(float64(res.reconstructed), "reconstructed/op")
	}
}

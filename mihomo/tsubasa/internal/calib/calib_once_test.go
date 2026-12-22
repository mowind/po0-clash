package calib

import (
	"context"
	"testing"
	"time"

	"github.com/AFK-in-RL/tsubasa/internal/frame"
	"github.com/AFK-in-RL/tsubasa/sizing"
)

func TestCalibratorOnceRecalibratesOnTrigger(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	results := make(chan int, 4)
	var cal *Calibrator
	cal = New(Settings{
		RoundTimeout: 50 * time.Millisecond,
		Interval:     time.Hour,
		MinWire:      64,
		MaxWire:      1400,
		Once:         true,
	}, func(gen uint32, specs []frame.ProbeSpec) error {
		for _, sp := range specs {
			for range int(sp.Count) {
				cal.OnProbe(gen, int(sp.Size))
			}
		}
		return nil
	}, func(_ sizing.Window, maxWire int) {
		results <- maxWire
	})

	done := make(chan struct{})
	go func() {
		cal.Run(ctx)
		close(done)
	}()

	select {
	case <-results:
	case <-time.After(2 * time.Second):
		t.Fatal("initial calibration did not complete")
	}

	cal.Trigger()
	select {
	case <-results:
	case <-time.After(2 * time.Second):
		t.Fatal("recalibration after Trigger did not run")
	}

	cancel()
	select {
	case <-done:
	case <-time.After(time.Second):
		t.Fatal("Calibrator.Run did not exit on cancel")
	}
}

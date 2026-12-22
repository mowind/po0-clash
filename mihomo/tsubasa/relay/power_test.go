package relay

import (
	"context"
	"testing"
	"time"
)

func TestSuspendSignalWaitsAndResumes(t *testing.T) {
	var s suspendSignal
	if s.is() {
		t.Fatal("expected unsuspended initially")
	}
	s.set(true)
	if !s.is() {
		t.Fatal("expected suspended")
	}
	done := make(chan bool, 1)
	go func() {
		done <- s.wait(context.Background())
	}()
	select {
	case <-done:
		t.Fatal("wait returned while still suspended")
	case <-time.After(30 * time.Millisecond):
	}
	s.set(false)
	select {
	case ok := <-done:
		if !ok {
			t.Fatal("expected wait to return true on resume")
		}
	case <-time.After(time.Second):
		t.Fatal("wait did not wake on resume")
	}
}

func TestActivitySignalBroadcastsToAllWaiters(t *testing.T) {
	var a activitySignal
	a.init()
	ch1 := a.waitChan()
	ch2 := a.waitChan()
	a.note()
	for i, ch := range []<-chan struct{}{ch1, ch2} {
		select {
		case <-ch:
		case <-time.After(time.Second):
			t.Fatalf("waiter %d did not wake", i)
		}
	}
}

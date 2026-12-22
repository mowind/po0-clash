package relay

import (
	"bytes"
	"context"
	"net"
	"testing"
	"time"

	"github.com/AFK-in-RL/tsubasa/crypto"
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

func TestConfigActiveWindowDoesNotOverflowSentinelFailover(t *testing.T) {
	cfg := Config{Failover: time.Duration(1 << 62)}
	if w := cfg.activeWindow(); w <= 0 {
		t.Fatalf("activeWindow overflowed: %v", w)
	}
	if w := (Config{Failover: 7 * time.Second}).activeWindow(); w != 14*time.Second {
		t.Fatalf("expected 14s, got %v", w)
	}
}

func TestFannedMultiWireSetReadDeadlineWakesRead(t *testing.T) {
	c1 := udpListen(t)
	defer c1.Close()
	c2 := udpListen(t)
	defer c2.Close()

	mw := newMultiWire(plainWire{c: c1}, []wireConn{plainWire{c: c2}})
	defer mw.Close()

	_ = mw.SetReadDeadline(time.Time{})

	done := make(chan error, 1)
	go func() {
		buf := make([]byte, maxDatagram)
		_, err := mw.Read(buf)
		done <- err
	}()

	time.Sleep(20 * time.Millisecond)
	_ = mw.SetReadDeadline(time.Now())

	select {
	case err := <-done:
		if !isTimeout(err) {
			t.Fatalf("expected timeout error, got %v", err)
		}
	case <-time.After(500 * time.Millisecond):
		t.Fatal("fanned multiWire.Read did not wake after SetReadDeadline")
	}
}

func TestIdlePowerSaveSwitchToSilentOldNetRecovers(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	cfg := Config{
		PSK:                   crypto.DerivePSK("idle-power-save-switch-key"),
		MaxWire:               1452,
		Idle:                  30 * time.Second,
		Failover:              time.Duration(1 << 62),
		Paths:                 2,
		IdlePowerSave:         true,
		TrafficGatedKeepalive: true,
		DisableWayOutPoll:     true,
	}

	upstream := startEcho(ctx, t)
	srv1Ctx, srv1Cancel := context.WithCancel(ctx)
	defer srv1Cancel()
	srv1Conn := udpListen(t)
	defer srv1Conn.Close()
	go NewServer(srv1Conn, upstream, cfg).Run(srv1Ctx)
	srv1Addr := srv1Conn.LocalAddr().(*net.UDPAddr)

	srv2Conn := udpListen(t)
	defer srv2Conn.Close()
	go NewServer(srv2Conn, upstream, cfg).Run(ctx)
	srv2Addr := srv2Conn.LocalAddr().(*net.UDPAddr)

	localConn := udpListen(t)
	defer localConn.Close()

	cli := NewMultiClient(localConn, []*net.UDPAddr{srv1Addr, srv2Addr}, cfg, 200*time.Millisecond)
	if err := cli.Start(ctx); err != nil {
		t.Fatalf("client start: %v", err)
	}
	defer func() {
		cancel()
		cli.Wait()
	}()

	app, err := net.DialUDP("udp", nil, localConn.LocalAddr().(*net.UDPAddr))
	if err != nil {
		t.Fatal(err)
	}
	defer app.Close()

	echo := func(tag string, msg []byte) {
		t.Helper()
		if _, err := app.Write(msg); err != nil {
			t.Fatalf("%s write: %v", tag, err)
		}
		_ = app.SetReadDeadline(time.Now().Add(2 * time.Second))
		got := make([]byte, maxDatagram)
		n, err := app.Read(got)
		if err != nil {
			t.Fatalf("%s read: %v", tag, err)
		}
		if !bytes.Equal(got[:n], msg) {
			t.Fatalf("%s mismatch", tag)
		}
	}

	echo("before-switch", []byte("hello-1"))

	// Verify active keepalive is answered despite sentinel Failover + TrafficGatedKeepalive.
	deadline := time.Now().Add(time.Second)
	for time.Now().Before(deadline) {
		cli.mu.Lock()
		heard := cli.kaHeard == cli.link && cli.link != nil
		cli.mu.Unlock()
		if heard {
			break
		}
		time.Sleep(20 * time.Millisecond)
	}
	cli.mu.Lock()
	heard := cli.kaHeard == cli.link && cli.link != nil
	cli.mu.Unlock()
	if !heard {
		t.Fatal("expected keepalive while active with sentinel Failover")
	}

	srv1Cancel()
	time.Sleep(50 * time.Millisecond)

	if err := cli.SwitchTo(1); err != nil {
		t.Fatalf("SwitchTo(1): %v", err)
	}

	echo("after-switch", []byte("hello-2"))
}

type closedApp struct{}

func (closedApp) ReadPacket() ([]byte, error) { return nil, net.ErrClosed }
func (closedApp) WritePacket([]byte) error    { return nil }
func (closedApp) Close() error                { return nil }

func TestPumpLocalExitsOnClosedApp(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	c := &Client{app: closedApp{}}
	done := make(chan struct{})
	go func() {
		c.pumpLocal(ctx)
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(time.Second):
		t.Fatal("pumpLocal did not exit on net.ErrClosed")
	}
}

func TestAckLoopSleepsAfterReceivingWhenIdlePowerSave(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	cfg := Config{
		PSK:           crypto.DerivePSK("ack-loop-idle-sleep-key"),
		MaxWire:       1452,
		Idle:          30 * time.Second,
		Measure:       true,
		IdlePowerSave: true,
	}
	upstream := startEcho(ctx, t)
	srvConn := udpListen(t)
	defer srvConn.Close()
	go NewServer(srvConn, upstream, cfg).Run(ctx)
	srvAddr := srvConn.LocalAddr().(*net.UDPAddr)

	localConn := udpListen(t)
	defer localConn.Close()
	cli := NewClient(localConn, srvAddr, cfg, 0)
	if err := cli.Start(ctx); err != nil {
		t.Fatalf("client start: %v", err)
	}
	defer func() {
		cancel()
		cli.Wait()
	}()

	app, err := net.DialUDP("udp", nil, localConn.LocalAddr().(*net.UDPAddr))
	if err != nil {
		t.Fatal(err)
	}
	defer app.Close()
	if _, err := app.Write([]byte("ping")); err != nil {
		t.Fatal(err)
	}
	_ = app.SetReadDeadline(time.Now().Add(2 * time.Second))
	buf := make([]byte, maxDatagram)
	if _, err := app.Read(buf); err != nil {
		t.Fatal(err)
	}

	// Simulate >2s idle and verify ackLoop clears AckPending and enters waitChan.
	cli.activity.lastNS.Store(time.Now().Add(-3 * time.Second).UnixNano())
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		cli.mu.Lock()
		l := cli.link
		cli.mu.Unlock()
		if l != nil && l.Received() && !l.AckPending() && cli.activity.waiting.Load() {
			return
		}
		time.Sleep(20 * time.Millisecond)
	}
	t.Fatal("ackLoop did not enter idle wait after receiving packets")
}

func TestFailoverLoopSentinelSleepsOnUnansweredKeepalive(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	cfg := Config{
		PSK:                   crypto.DerivePSK("failover-sentinel-idle-key"),
		MaxWire:               1452,
		Idle:                  30 * time.Second,
		Failover:              time.Duration(1 << 62),
		IdlePowerSave:         true,
		TrafficGatedKeepalive: true,
		DisableWayOutPoll:     true,
	}
	srvConn := udpListen(t)
	defer srvConn.Close()
	srvCtx, srvCancel := context.WithCancel(ctx)
	srvDone := make(chan struct{})
	go func() {
		defer close(srvDone)
		_ = NewServer(srvConn, startEcho(ctx, t), cfg).Run(srvCtx)
	}()
	srvAddr := srvConn.LocalAddr().(*net.UDPAddr)

	localConn := udpListen(t)
	defer localConn.Close()
	cli := NewClient(localConn, srvAddr, cfg, 0)
	if err := cli.Start(ctx); err != nil {
		t.Fatalf("client start: %v", err)
	}
	defer func() {
		cancel()
		cli.Wait()
	}()

	srvCancel()
	<-srvDone
	time.Sleep(50 * time.Millisecond)
	cli.mu.Lock()
	cli.kaHeard = cli.link
	cli.kaSent = time.Now().Add(-20 * time.Second)
	cli.kaAt = cli.heard
	cli.lastTX = time.Now().Add(-20 * time.Second)
	cli.mu.Unlock()
	cli.noteActivity()

	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		cli.mu.Lock()
		cleared := cli.kaSent.IsZero()
		cli.mu.Unlock()
		if cleared && cli.activity.waiting.Load() {
			return
		}
		time.Sleep(25 * time.Millisecond)
	}
	cli.mu.Lock()
	kaSent, heard, kaAt, lastTX := cli.kaSent, cli.heard, cli.kaAt, cli.lastTX
	cli.mu.Unlock()
	t.Fatalf("failoverLoop did not clear stale kaSent and sleep under sentinel Failover (kaSentZero=%v waiting=%v heard=%d kaAt=%d sinceTX=%v)",
		kaSent.IsZero(), cli.activity.waiting.Load(), heard, kaAt, time.Since(lastTX))
}

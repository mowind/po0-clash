// Command interopserver runs loopback tsubasa peers for interoperability
// tests. Its first stdout line is a JSON object with the ports it picked.
package main

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"log"
	"math/big"
	mathrand "math/rand/v2"
	"net"
	"net/http"
	"os"
	"os/signal"
	"reflect"
	"sync"
	"syscall"
	"time"
	"unsafe"

	"github.com/AFK-in-RL/tsubasa/crypto"
	"github.com/AFK-in-RL/tsubasa/internal/sitestack"
	"github.com/AFK-in-RL/tsubasa/relay"
	"github.com/AFK-in-RL/tsubasa/sizing"
)

type announcement struct {
	UDPPort            int    `json:"udp_port"`
	FECPort            int    `json:"fec_port"`
	LossyPort          int    `json:"lossy_port"`
	Lossy14BidirPort   int    `json:"lossy14_bidir_port"`
	Lossy30Port        int    `json:"lossy30_port"`
	NoStreamPort       int    `json:"no_stream_port"`
	NoPQPort           int    `json:"no_pq_port"`
	TLSPort            int    `json:"tls_port"`
	HTTPPort           int    `json:"http_port"`
	ProtocolVersion    int    `json:"protocol_version"`
	MinProtocolVersion int    `json:"min_protocol_version"`
	Password           string `json:"password"`
	SNI                string `json:"sni"`
}

type lossyConn struct {
	*net.UDPConn
	drop int
}

type packetConn interface {
	ReadFromUDP(b []byte) (int, *net.UDPAddr, error)
	WriteToUDP(b []byte, addr *net.UDPAddr) (int, error)
	SetReadDeadline(t time.Time) error
	LocalAddr() net.Addr
	Close() error
}

func (c *lossyConn) ReadFromUDP(b []byte) (int, *net.UDPAddr, error) {
	for {
		n, addr, err := c.UDPConn.ReadFromUDP(b)
		if err != nil {
			return n, addr, err
		}
		if mathrand.IntN(100) < c.drop {
			continue
		}
		return n, addr, nil
	}
}

func (c *lossyConn) WriteToUDP(b []byte, addr *net.UDPAddr) (int, error) {
	if mathrand.IntN(100) < c.drop {
		return len(b), nil
	}
	return c.UDPConn.WriteToUDP(b, addr)
}

func listenUDP() *net.UDPConn {
	c, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1), Port: 0})
	if err != nil {
		log.Fatal(err)
	}
	return c
}

func baseConfig(password string) relay.Config {
	return relay.Config{
		PSK:     crypto.DerivePSK(password),
		MaxWire: 1452,
		Policy:  sizing.Auto,
		Streams: true,
		Dial: func(ctx context.Context, network, addr string) (net.Conn, error) {
			return (&net.Dialer{}).DialContext(ctx, network, addr)
		},
	}
}

func startUDPEcho(ctx context.Context) *net.UDPAddr {
	c := listenUDP()
	go func() {
		<-ctx.Done()
		_ = c.Close()
	}()
	go func() {
		buf := make([]byte, 65535)
		for {
			n, addr, err := c.ReadFromUDP(buf)
			if err != nil {
				return
			}
			reply := buf[:n]
			if bytes.HasPrefix(reply, []byte("GET ")) || bytes.HasPrefix(reply, []byte("HEAD ")) {
				reply = []byte("HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
			}
			_, _ = c.WriteToUDP(reply, addr)
		}
	}()
	return c.LocalAddr().(*net.UDPAddr)
}

// startSiteStack puts a gVisor TCP stack behind a UDP socket so the L3
// (transport=tcp) path can reach a real HTTP server exactly as a kernel would.
func startSiteStack(ctx context.Context, site string) *net.UDPAddr {
	c := listenUDP()
	var mu sync.Mutex
	var peer *net.UDPAddr
	st, err := sitestack.New(site, func(pkt []byte) error {
		mu.Lock()
		to := peer
		mu.Unlock()
		if to == nil {
			return nil
		}
		_, err := c.WriteToUDP(pkt, to)
		return err
	})
	if err != nil {
		log.Fatal(err)
	}
	go func() {
		buf := make([]byte, 65535)
		for {
			n, from, err := c.ReadFromUDP(buf)
			if err != nil {
				return
			}
			mu.Lock()
			peer = from
			mu.Unlock()
			st.Inject(buf[:n])
		}
	}()
	go func() {
		<-ctx.Done()
		st.Close()
		_ = c.Close()
	}()
	return c.LocalAddr().(*net.UDPAddr)
}

func startServer(ctx context.Context, cfg relay.Config, upstream *net.UDPAddr, conn packetConn) {
	go func() {
		if err := relay.NewServer(conn, upstream, cfg).Run(ctx); err != nil && !errors.Is(err, context.Canceled) {
			log.Printf("interopserver: %v", err)
		}
	}()
	go func() {
		<-ctx.Done()
		_ = conn.Close()
	}()
}

// disablePQ sets relay.Config's unexported test switch so this test-only server
// advertises no post-quantum capability and the client exercises its fallback.
func disablePQ(cfg relay.Config) relay.Config {
	field := reflect.ValueOf(&cfg).Elem().FieldByName("noPQ")
	if !field.IsValid() || field.Kind() != reflect.Bool || !field.CanAddr() {
		log.Fatal("interopserver: relay.Config has no noPQ field")
	}
	reflect.NewAt(field.Type(), unsafe.Pointer(field.UnsafeAddr())).Elem().SetBool(true)
	return cfg
}

func startTLS(ctx context.Context, cfg relay.Config, upstream *net.UDPAddr, sni string) (int, error) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return 0, err
	}
	tpl := &x509.Certificate{
		SerialNumber: big.NewInt(1),
		Subject:      pkix.Name{CommonName: sni},
		NotBefore:    time.Now().Add(-time.Hour),
		NotAfter:     time.Now().Add(time.Hour),
		DNSNames:     []string{sni},
	}
	der, err := x509.CreateCertificate(rand.Reader, tpl, tpl, &key.PublicKey, key)
	if err != nil {
		return 0, err
	}
	tlsCfg := &tls.Config{
		Certificates: []tls.Certificate{{Certificate: [][]byte{der}, PrivateKey: key}},
		MinVersion:   tls.VersionTLS12,
	}
	ln, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		return 0, err
	}
	ln = tls.NewListener(ln, tlsCfg)
	go func() {
		if err := relay.NewStreamServer(ln, upstream, cfg).Run(ctx); err != nil && !errors.Is(err, context.Canceled) {
			log.Printf("interopserver: tls: %v", err)
		}
	}()
	go func() {
		<-ctx.Done()
		_ = ln.Close()
	}()
	return ln.Addr().(*net.TCPAddr).Port, nil
}

func startHTTP(ctx context.Context) int {
	ln, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		log.Fatal(err)
	}
	srv := &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/echo" {
			body, err := io.ReadAll(r.Body)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadRequest)
				return
			}
			w.Header().Set("Content-Type", "application/octet-stream")
			w.Header().Set("Content-Length", fmt.Sprintf("%d", len(body)))
			w.WriteHeader(http.StatusOK)
			_, _ = w.Write(body)
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})}
	go func() {
		<-ctx.Done()
		_ = srv.Close()
	}()
	go func() {
		if err := srv.Serve(ln); err != nil && !errors.Is(err, http.ErrServerClosed) {
			log.Printf("interopserver: http: %v", err)
		}
	}()
	return ln.Addr().(*net.TCPAddr).Port
}

func main() {
	password := flag.String("password", "interop-shared-pass", "PSK shared by every listener")
	sni := flag.String("sni", "interop.test", "TLS SNI for tls_port")
	flag.Parse()

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	upstream := startUDPEcho(ctx)
	var out announcement
	out.Password = *password
	out.SNI = *sni
	out.ProtocolVersion = int(crypto.Version)
	out.MinProtocolVersion = int(crypto.MinVersion)

	udpConn := listenUDP()
	udpCfg := baseConfig(*password)
	startServer(ctx, udpCfg, upstream, udpConn)
	out.UDPPort = udpConn.LocalAddr().(*net.UDPAddr).Port

	fecConn := listenUDP()
	fecCfg := baseConfig(*password)
	fecCfg.FEC = relay.FECConfig{Enabled: true, MaxGen: 16, MinRedundancy: 1, HARQ: true}
	startServer(ctx, fecCfg, upstream, fecConn)
	out.FECPort = fecConn.LocalAddr().(*net.UDPAddr).Port

	l14Conn := &lossyConn{UDPConn: listenUDP(), drop: 14}
	startServer(ctx, baseConfig(*password), upstream, l14Conn)
	out.Lossy14BidirPort = l14Conn.LocalAddr().(*net.UDPAddr).Port
	out.LossyPort = out.Lossy14BidirPort

	l30Conn := &lossyConn{UDPConn: listenUDP(), drop: 30}
	startServer(ctx, baseConfig(*password), upstream, l30Conn)
	out.Lossy30Port = l30Conn.LocalAddr().(*net.UDPAddr).Port

	noStreamConn := listenUDP()
	noStreamCfg := baseConfig(*password)
	noStreamCfg.Streams = false
	startServer(ctx, noStreamCfg, upstream, noStreamConn)
	out.NoStreamPort = noStreamConn.LocalAddr().(*net.UDPAddr).Port

	noPQConn := listenUDP()
	noPQCfg := disablePQ(baseConfig(*password))
	startServer(ctx, noPQCfg, upstream, noPQConn)
	out.NoPQPort = noPQConn.LocalAddr().(*net.UDPAddr).Port

	out.HTTPPort = startHTTP(ctx)
	tlsPort, err := startTLS(ctx, baseConfig(*password), startSiteStack(ctx, fmt.Sprintf("127.0.0.1:%d", out.HTTPPort)), *sni)
	if err != nil {
		log.Fatal(err)
	}
	out.TLSPort = tlsPort

	line, err := json.Marshal(out)
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(string(line))
	<-ctx.Done()
}

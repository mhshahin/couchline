// Command couchline-server hosts Couchline rooms: it hands out room invites
// and LiveKit tokens, terminates HTTPS, and runs LiveKit for voice and sync.
package main

import (
	"context"
	"crypto/tls"
	"errors"
	"flag"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"os/signal"
	"path/filepath"
	"syscall"
	"time"

	"golang.org/x/crypto/acme/autocert"
)

var version = "dev"

type config struct {
	Domain      string
	PublicHost  string
	Listen      string
	DataDir     string
	Name        string
	MaxRoomSize int
	MaxRooms    int
	RoomExpiry  time.Duration
	LiveKitBin  string
	LiveKitURL  string
	Ports       livekitPorts
	TrustProxy  bool
	ACMEEmail   string
	AdminPort   int
}

func parseFlags(args []string) (config, error) {
	var c config
	fs := flag.NewFlagSet("couchline-server", flag.ContinueOnError)
	fs.StringVar(&c.Domain, "domain", "", "domain name; enables Let's Encrypt certificates (needs ports 80 and 443)")
	fs.StringVar(&c.PublicHost, "public-host", "", "public IP or name clients use when there is no -domain")
	fs.StringVar(&c.Listen, "listen", "", "HTTPS listen address (default :443 with -domain, :47443 without)")
	fs.StringVar(&c.DataDir, "data", "/var/lib/couchline", "directory for keys, certificates and rooms")
	fs.StringVar(&c.Name, "name", "", "server name shown in the app")
	fs.IntVar(&c.MaxRoomSize, "max-room-size", 8, "people per room")
	fs.IntVar(&c.MaxRooms, "max-rooms", 20000, "rooms kept at once")
	days := fs.Int("room-expiry-days", 30, "delete rooms unused for this many days")
	fs.StringVar(&c.LiveKitBin, "livekit-bin", "livekit-server", "livekit-server binary to run; empty with -livekit-url")
	fs.StringVar(&c.LiveKitURL, "livekit-url", "", "use an already running LiveKit at this http:// URL")
	fs.IntVar(&c.Ports.Signal, "livekit-port", 7880, "local LiveKit signal port")
	fs.IntVar(&c.Ports.ICETCP, "ice-tcp-port", 7881, "ICE over TCP port")
	fs.IntVar(&c.Ports.UDPStart, "udp-start", 50000, "first UDP media port")
	fs.IntVar(&c.Ports.UDPEnd, "udp-end", 60000, "last UDP media port")
	fs.IntVar(&c.Ports.TURNUDP, "turn-udp-port", 3478, "TURN/UDP port, 0 to disable (443 gets through most firewalls)")
	fs.BoolVar(&c.TrustProxy, "trust-proxy", false, "take client IPs from X-Forwarded-For")
	fs.StringVar(&c.ACMEEmail, "acme-email", "", "email for Let's Encrypt expiry notices")
	fs.IntVar(&c.AdminPort, "admin-port", 0, "admin panel port on 127.0.0.1; 0 disables it")
	showVersion := fs.Bool("version", false, "print the version and exit")
	if err := fs.Parse(args); err != nil {
		return c, err
	}
	if *showVersion {
		fmt.Println(version)
		os.Exit(0)
	}
	c.RoomExpiry = time.Duration(*days) * 24 * time.Hour
	switch {
	case c.Domain != "":
		c.PublicHost = c.Domain
		if c.Listen == "" {
			c.Listen = ":443"
		}
	case c.PublicHost == "":
		return c, errors.New("set -domain, or -public-host to the server's public IP")
	case c.Listen == "":
		c.Listen = ":47443"
	}
	if c.MaxRoomSize < 2 || c.MaxRoomSize > 50 {
		return c, errors.New("-max-room-size must be between 2 and 50")
	}
	if c.AdminPort < 0 || c.AdminPort > 65535 {
		return c, errors.New("-admin-port must be between 0 and 65535")
	}
	// Clients connect to PublicHost, so it carries the port when it is not 443.
	if _, port, err := net.SplitHostPort(c.Listen); err == nil && port != "443" {
		c.PublicHost = net.JoinHostPort(c.PublicHost, port)
	}
	return c, nil
}

func main() {
	slog.SetDefault(slog.New(slog.NewTextHandler(os.Stderr, nil)))
	cfg, err := parseFlags(os.Args[1:])
	if errors.Is(err, flag.ErrHelp) {
		return
	}
	if err != nil {
		slog.Error("bad configuration", "error", err)
		os.Exit(2)
	}
	if err := run(cfg); err != nil {
		slog.Error("server stopped", "error", err)
		os.Exit(1)
	}
}

func run(cfg config) error {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if err := os.MkdirAll(cfg.DataDir, 0o700); err != nil {
		return err
	}
	keys, err := loadKeys(filepath.Join(cfg.DataDir, "livekit-keys.json"))
	if err != nil {
		return err
	}
	rooms, err := openRoomStore(filepath.Join(cfg.DataDir, "rooms.json"), cfg.MaxRooms, cfg.RoomExpiry)
	if err != nil {
		return err
	}
	livekitURL := cfg.LiveKitURL
	if livekitURL == "" {
		livekitURL = fmt.Sprintf("http://127.0.0.1:%d", cfg.Ports.Signal)
	}
	target, err := url.Parse(livekitURL)
	if err != nil {
		return err
	}
	rtc := httputil.NewSingleHostReverseProxy(target)
	rtc.FlushInterval = -1

	srv := &server{cfg: cfg, rooms: rooms, apiKey: keys.Key, apiSecret: keys.Secret, now: time.Now,
		createRate: newLimiter(20, 5), joinRate: newLimiter(240, 30)}
	httpServer := &http.Server{
		Addr: cfg.Listen, Handler: srv.routes(rtc),
		ReadHeaderTimeout: 10 * time.Second, IdleTimeout: 2 * time.Minute,
	}

	var redirect *http.Server
	if cfg.Domain != "" {
		manager := &autocert.Manager{
			Prompt: autocert.AcceptTOS, Email: cfg.ACMEEmail,
			HostPolicy: autocert.HostWhitelist(cfg.Domain),
			Cache:      autocert.DirCache(filepath.Join(cfg.DataDir, "acme")),
		}
		httpServer.TLSConfig = manager.TLSConfig()
		redirect = &http.Server{Addr: ":80", Handler: manager.HTTPHandler(nil), ReadHeaderTimeout: 10 * time.Second}
	} else {
		var tlsConfig *tls.Config
		tlsConfig, srv.fingerprint, err = selfSignedTLS(filepath.Join(cfg.DataDir, "tls"), hostOnly(cfg.PublicHost))
		if err != nil {
			return err
		}
		httpServer.TLSConfig = tlsConfig
	}

	var admin *http.Server
	if cfg.AdminPort != 0 {
		admin, err = srv.startAdmin(target)
		if err != nil {
			return fmt.Errorf("start admin panel: %w", err)
		}
		defer admin.Close()
	}
	if redirect != nil {
		go func() {
			if err := redirect.ListenAndServe(); err != nil && !errors.Is(err, http.ErrServerClosed) {
				slog.Error("port 80 is needed for Let's Encrypt", "error", err)
			}
		}()
	}
	if cfg.LiveKitURL == "" {
		go superviseLiveKit(ctx, cfg.LiveKitBin, cfg.DataDir, livekitConfig(keys, cfg.Ports, cfg.MaxRoomSize))
	}
	saveStop, saved := make(chan struct{}), make(chan struct{})
	go func() { rooms.saveLoop(saveStop); close(saved) }()
	defer func() { close(saveStop); <-saved }()

	slog.Info("couchline-server started", "version", version, "listen", cfg.Listen, "rooms", rooms.count())
	link := srv.serverLink()
	slog.Info("share this server link", "link", link)
	// Also kept on disk so admins can fetch it later: cat <data>/server-link.txt
	// The link is public by design (it only lets people create rooms).
	if err := os.WriteFile(filepath.Join(cfg.DataDir, "server-link.txt"), []byte(link+"\n"), 0o644); err != nil {
		slog.Warn("could not save the server link", "error", err)
	}
	served := make(chan error, 1)
	go func() { served <- httpServer.ListenAndServeTLS("", "") }()
	var serveErr error
	select {
	case serveErr = <-served:
	case <-ctx.Done():
	}
	shutdown, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	httpServer.Shutdown(shutdown)
	if redirect != nil {
		redirect.Shutdown(shutdown)
	}
	if admin != nil {
		admin.Shutdown(shutdown)
	}
	return serveErr
}

func hostOnly(hostPort string) string {
	if host, _, err := net.SplitHostPort(hostPort); err == nil {
		return host
	}
	return hostPort
}

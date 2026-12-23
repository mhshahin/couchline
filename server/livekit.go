package main

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

type livekitKeys struct {
	Key    string `json:"key"`
	Secret string `json:"secret"`
}

// loadKeys reads the LiveKit API key pair, creating one on first start.
// LIVEKIT_API_KEY and LIVEKIT_API_SECRET override it for an external LiveKit.
func loadKeys(path string) (livekitKeys, error) {
	if key, secret := os.Getenv("LIVEKIT_API_KEY"), os.Getenv("LIVEKIT_API_SECRET"); key != "" && secret != "" {
		return livekitKeys{key, secret}, nil
	}
	var keys livekitKeys
	data, err := os.ReadFile(path)
	if err == nil {
		if err := json.Unmarshal(data, &keys); err != nil || keys.Key == "" || len(keys.Secret) < 32 {
			return keys, fmt.Errorf("%s is damaged; delete it to create new keys", path)
		}
		return keys, nil
	}
	if !errors.Is(err, os.ErrNotExist) {
		return keys, err
	}
	secret := make([]byte, 32)
	if _, err := rand.Read(secret); err != nil {
		return keys, err
	}
	keys = livekitKeys{Key: "couchline", Secret: base64.RawURLEncoding.EncodeToString(secret)}
	data, _ = json.Marshal(keys)
	return keys, os.WriteFile(path, data, 0o600)
}

type livekitPorts struct {
	Signal   int // local only; clients reach it through /rtc on the HTTPS port
	ICETCP   int
	UDPStart int
	UDPEnd   int
	TURNUDP  int // 0 disables the embedded TURN server
}

func livekitConfig(keys livekitKeys, ports livekitPorts, maxRoomSize int) string {
	var b strings.Builder
	fmt.Fprintf(&b, "port: %d\nbind_addresses: [\"127.0.0.1\"]\n", ports.Signal)
	fmt.Fprintf(&b, "rtc:\n  tcp_port: %d\n  port_range_start: %d\n  port_range_end: %d\n  use_external_ip: true\n",
		ports.ICETCP, ports.UDPStart, ports.UDPEnd)
	fmt.Fprintf(&b, "room:\n  auto_create: true\n  max_participants: %d\n  empty_timeout: 300\n", maxRoomSize)
	fmt.Fprintf(&b, "keys:\n  %q: %q\n", keys.Key, keys.Secret)
	if ports.TURNUDP > 0 {
		fmt.Fprintf(&b, "turn:\n  enabled: true\n  udp_port: %d\n", ports.TURNUDP)
	}
	b.WriteString("logging:\n  level: info\n")
	return b.String()
}

// superviseLiveKit runs livekit-server and restarts it if it exits, until ctx ends.
func superviseLiveKit(ctx context.Context, binary, dataDir, config string) error {
	path := filepath.Join(dataDir, "livekit.yaml")
	if err := os.WriteFile(path, []byte(config), 0o600); err != nil {
		return err
	}
	backoff := time.Second
	for {
		started := time.Now()
		cmd := exec.CommandContext(ctx, binary, "--config", path)
		cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
		cmd.Cancel = func() error { return cmd.Process.Signal(os.Interrupt) }
		cmd.WaitDelay = 10 * time.Second
		err := cmd.Run()
		if ctx.Err() != nil {
			return nil
		}
		if time.Since(started) > time.Minute {
			backoff = time.Second
		}
		slog.Error("livekit-server exited; restarting", "error", err, "in", backoff)
		select {
		case <-ctx.Done():
			return nil
		case <-time.After(backoff):
		}
		backoff = min(backoff*2, 30*time.Second)
	}
}

package main

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func newTestServer(t *testing.T) (*server, http.Handler) {
	t.Helper()
	rooms, err := openRoomStore(filepath.Join(t.TempDir(), "rooms.json"), 3, 24*time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	s := &server{
		cfg:   config{PublicHost: "203.0.113.5:47443", Name: "Test", MaxRoomSize: 8},
		rooms: rooms, apiKey: "key", apiSecret: strings.Repeat("s", 32), fingerprint: "ab12",
		createRate: newLimiter(20, 2), joinRate: newLimiter(240, 30), now: time.Now,
	}
	rtc := http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { w.WriteHeader(http.StatusTeapot) })
	return s, s.routes(rtc)
}

func call(t *testing.T, h http.Handler, method, path, body string) (int, map[string]any) {
	t.Helper()
	r := httptest.NewRequest(method, path, strings.NewReader(body))
	r.RemoteAddr = "198.51.100.7:5000"
	w := httptest.NewRecorder()
	h.ServeHTTP(w, r)
	var out map[string]any
	json.Unmarshal(w.Body.Bytes(), &out)
	return w.Code, out
}

func TestCreateAndJoinRoom(t *testing.T) {
	_, h := newTestServer(t)
	code, created := call(t, h, "POST", "/api/rooms", "")
	if code != http.StatusCreated {
		t.Fatalf("create: %d %v", code, created)
	}
	room := created["room"].(string)
	if !validRoomID(room) {
		t.Fatalf("bad room id %q", room)
	}
	invite := created["invite"].(string)
	if !strings.HasPrefix(invite, "couchline://join?") || !strings.Contains(invite, "fp=ab12") ||
		!strings.Contains(invite, "room="+room) {
		t.Fatalf("bad invite %q", invite)
	}
	code, joined := call(t, h, "POST", "/api/join", `{"room":"`+room+`","name":"  Sam \n "}`)
	if code != http.StatusOK || joined["token"] == "" {
		t.Fatalf("join: %d %v", code, joined)
	}
	claims := verifyToken(t, joined["token"].(string), strings.Repeat("s", 32))
	if claims.Name != "Sam" || claims.Video.Room != room || !claims.Video.RoomJoin ||
		len(claims.Video.CanPublishSources) != 1 || claims.Video.CanPublishSources[0] != "microphone" {
		t.Fatalf("bad claims %+v", claims)
	}
}

func TestJoinUnknownRoom(t *testing.T) {
	_, h := newTestServer(t)
	for _, room := range []string{newRoomID(), "short", ""} {
		if code, _ := call(t, h, "POST", "/api/join", `{"room":"`+room+`"}`); code != http.StatusNotFound {
			t.Errorf("room %q: got %d", room, code)
		}
	}
}

func TestRoomCreationIsRateLimitedAndCapped(t *testing.T) {
	_, h := newTestServer(t)
	call(t, h, "POST", "/api/rooms", "")
	call(t, h, "POST", "/api/rooms", "")
	if code, _ := call(t, h, "POST", "/api/rooms", ""); code != http.StatusTooManyRequests {
		t.Fatalf("third create from one IP: got %d", code)
	}

	s, _ := newTestServer(t)
	for range 3 {
		if _, err := s.rooms.create(); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := s.rooms.create(); err != errTooManyRooms {
		t.Fatalf("want errTooManyRooms, got %v", err)
	}
}

func TestRoomsPersistAndExpire(t *testing.T) {
	path := filepath.Join(t.TempDir(), "rooms.json")
	store, _ := openRoomStore(path, 10, 24*time.Hour)
	id, _ := store.create()
	if err := store.save(); err != nil {
		t.Fatal(err)
	}
	reopened, err := openRoomStore(path, 10, 24*time.Hour)
	if err != nil || !reopened.touch(id) {
		t.Fatalf("room did not survive a restart: %v", err)
	}
	reopened.now = func() time.Time { return time.Now().Add(48 * time.Hour) }
	reopened.mu.Lock()
	reopened.prune()
	reopened.mu.Unlock()
	if reopened.touch(id) {
		t.Fatal("unused room did not expire")
	}
}

func TestLandingPageShowsServerLink(t *testing.T) {
	_, h := newTestServer(t)
	r := httptest.NewRequest("GET", "/", nil)
	w := httptest.NewRecorder()
	h.ServeHTTP(w, r)
	if w.Code != http.StatusOK || !strings.Contains(w.Body.String(), "couchline://server?") {
		t.Fatalf("landing: %d %s", w.Code, w.Body.String())
	}
	if code, _ := call(t, h, "GET", "/rtc/validate", ""); code != http.StatusTeapot {
		t.Fatalf("/rtc not proxied: %d", code)
	}
}

func TestParseFlags(t *testing.T) {
	c, err := parseFlags([]string{"-public-host", "203.0.113.5"})
	if err != nil || c.PublicHost != "203.0.113.5:47443" || c.Listen != ":47443" {
		t.Fatalf("self-signed defaults: %+v %v", c, err)
	}
	c, err = parseFlags([]string{"-domain", "watch.example.com"})
	if err != nil || c.PublicHost != "watch.example.com" || c.Listen != ":443" {
		t.Fatalf("domain defaults: %+v %v", c, err)
	}
	if _, err := parseFlags(nil); err == nil {
		t.Fatal("missing host accepted")
	}
}

func TestLimiterRefills(t *testing.T) {
	l := newLimiter(3600, 1) // one per second
	now := time.Now()
	l.now = func() time.Time { return now }
	if !l.allow("a") || l.allow("a") {
		t.Fatal("burst of one not enforced")
	}
	now = now.Add(1100 * time.Millisecond)
	if !l.allow("a") {
		t.Fatal("bucket did not refill")
	}
}

func verifyToken(t *testing.T, token, secret string) tokenClaims {
	t.Helper()
	parts := strings.Split(token, ".")
	if len(parts) != 3 {
		t.Fatalf("not a JWT: %q", token)
	}
	mac := hmac.New(sha256.New, []byte(secret))
	mac.Write([]byte(parts[0] + "." + parts[1]))
	if base64.RawURLEncoding.EncodeToString(mac.Sum(nil)) != parts[2] {
		t.Fatal("bad signature")
	}
	payload, _ := base64.RawURLEncoding.DecodeString(parts[1])
	var claims tokenClaims
	if err := json.Unmarshal(payload, &claims); err != nil {
		t.Fatal(err)
	}
	return claims
}

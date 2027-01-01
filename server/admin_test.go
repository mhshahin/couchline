package main

import (
	"crypto/sha256"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestAdminPanel(t *testing.T) {
	s, public := newTestServer(t)
	room, err := s.rooms.create()
	if err != nil {
		t.Fatal(err)
	}
	secondRoom, err := s.rooms.create()
	if err != nil {
		t.Fatal(err)
	}
	tokens := make(chan string, 1)
	upstream := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != "POST" || r.URL.Path != "/twirp/livekit.RoomService/ListRooms" {
			t.Error("unexpected LiveKit request")
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		token, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
		if !ok {
			t.Error("missing LiveKit authorization")
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		select {
		case tokens <- token:
		default:
		}
		fmt.Fprintf(w, `{"rooms":[{"name":%q,"num_participants":2},{"name":%q,"numParticipants":1},{"name":"other-service","num_participants":8}]}`, room, secondRoom)
	}))
	t.Cleanup(upstream.Close)
	target, err := url.Parse(upstream.URL)
	if err != nil {
		t.Fatal(err)
	}
	const password = "test-admin-password"
	panel := (&adminPanel{server: s, passwordHash: sha256.Sum256([]byte(password)),
		liveKit: target, client: upstream.Client()}).routes()
	login := func(password string) *httptest.ResponseRecorder {
		req := httptest.NewRequest("POST", "http://127.0.0.1:47481/login",
			strings.NewReader(url.Values{"username": {"admin"}, "password": {password}}.Encode()))
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		w := httptest.NewRecorder()
		panel.ServeHTTP(w, req)
		return w
	}
	if w := login("incorrect"); w.Code != http.StatusUnauthorized || len(w.Result().Cookies()) != 0 {
		t.Fatal("invalid password was accepted")
	}
	signed := login(password)
	cookies := signed.Result().Cookies()
	if signed.Code != http.StatusSeeOther || len(cookies) != 1 || !cookies[0].HttpOnly ||
		!cookies[0].Secure || cookies[0].SameSite != http.SameSiteStrictMode {
		t.Fatal("sign-in did not set a private session cookie")
	}

	for _, tc := range []struct {
		name, host, method, path, origin string
		signIn, confirm                  bool
		want                             int
		contains                         string
	}{
		{name: "unauthenticated", host: "127.0.0.1:47481", method: "GET", path: "/", want: 303},
		{name: "sign-in page", host: "127.0.0.1:47481", method: "GET", path: "/login", want: 200, contains: "Server sign-in"},
		{name: "invalid host", host: "external.example:47481", method: "GET", path: "/", signIn: true, want: 400},
		{name: "cross origin", host: "127.0.0.1:47481", method: "POST", path: "/delete-room", origin: "http://external.example", signIn: true, confirm: true, want: 403},
		{name: "stylesheet", host: "127.0.0.1:47481", method: "GET", path: "/style.css", want: 200},
		{name: "dashboard", host: "127.0.0.1:47481", method: "GET", path: "/", signIn: true, want: 200, contains: "Delete room"},
		{name: "confirm deletion", host: "127.0.0.1:47481", method: "POST", path: "/delete-room", signIn: true, want: 200, contains: "The invite will stop working."},
		{name: "delete", host: "127.0.0.1:47481", method: "POST", path: "/delete-room", origin: "http://127.0.0.1:47481", signIn: true, confirm: true, want: 303},
		{name: "sign out", host: "127.0.0.1:47481", method: "POST", path: "/logout", signIn: true, want: 303},
		{name: "old session rejected", host: "127.0.0.1:47481", method: "GET", path: "/", signIn: true, want: 303},
	} {
		t.Run(tc.name, func(t *testing.T) {
			form := url.Values{"room": {room}}
			if tc.confirm {
				form.Set("confirm", "1")
			}
			req := httptest.NewRequest(tc.method, "http://"+tc.host+tc.path, strings.NewReader(form.Encode()))
			req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
			if tc.origin != "" {
				req.Header.Set("Origin", tc.origin)
			}
			if tc.signIn {
				req.AddCookie(cookies[0])
			}
			w := httptest.NewRecorder()
			panel.ServeHTTP(w, req)
			if w.Code != tc.want {
				t.Fatalf("status %d, want %d", w.Code, tc.want)
			}
			body := w.Body.String()
			if !strings.Contains(body, tc.contains) {
				t.Errorf("missing expected page text %q", tc.contains)
			}
			if tc.name == "confirm deletion" && s.rooms.count() != 2 {
				t.Error("opening the confirmation deleted the room")
			}
			if tc.path == "/" && tc.want == 200 {
				if !strings.Contains(body, "2 connected") || !strings.Contains(body, "1 connected") ||
					!strings.Contains(body, "couchline://join?") ||
					strings.Contains(body, "other-service") || w.Header().Get("Cache-Control") != "no-store" {
					t.Error("dashboard did not present activity and the invite privately")
				}
			}
		})
	}
	select {
	case token := <-tokens:
		claims := verifyToken(t, token, s.apiSecret)
		if claims.Issuer != s.apiKey || !claims.Video.RoomList || claims.Video.RoomJoin {
			t.Error("unexpected LiveKit permissions")
		}
	default:
		t.Fatal("dashboard did not request LiveKit activity")
	}
	w := httptest.NewRecorder()
	public.ServeHTTP(w, httptest.NewRequest("GET", "/admin", nil))
	if w.Code != http.StatusNotFound {
		t.Fatal("admin panel exposed on public router")
	}
	if status, _ := call(t, public, "POST", "/api/join", fmt.Sprintf(`{"room":%q}`, room)); status != http.StatusNotFound {
		t.Fatalf("revoked room join returned %d", status)
	}
	reopened, err := openRoomStore(s.rooms.path, s.rooms.max, s.rooms.expiry)
	if err != nil {
		t.Fatal(err)
	}
	if reopened.touch(room) || !reopened.touch(secondRoom) {
		t.Fatal("revoked room survived a restart")
	}
}

func TestAdminRoomRevocationRollsBackOnWriteFailure(t *testing.T) {
	s, _ := newTestServer(t)
	room, err := s.rooms.create()
	if err != nil {
		t.Fatal(err)
	}
	s.rooms.path = filepath.Join(t.TempDir(), "missing-directory", "rooms.json")
	if err := s.rooms.revoke(room); err == nil || !s.rooms.touch(room) {
		t.Fatal("failed revocation did not preserve the room")
	}
}

func TestAdminPasswordPersists(t *testing.T) {
	path := filepath.Join(t.TempDir(), "admin-password.txt")
	initial, err := adminPassword(path)
	if err != nil {
		t.Fatal(err)
	}
	file, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	if file.Mode().Perm() != 0o600 || len(initial) != 43 {
		t.Fatal("admin password was not generated as a private credential")
	}
	reopened, err := adminPassword(path)
	if err != nil {
		t.Fatal(err)
	}
	if reopened != initial {
		t.Fatal("admin password changed across starts")
	}
}

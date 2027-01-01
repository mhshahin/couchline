package main

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"embed"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"html/template"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
)

const adminPageSize = 25

//go:embed admin/*.html admin/style.css
var adminFiles embed.FS

var adminPages = template.Must(template.ParseFS(adminFiles, "admin/*.html"))

const adminCookie = "couchline_admin"
const adminSessionLifetime = 12 * time.Hour

type adminPanel struct {
	server       *server
	liveKit      *url.URL
	client       *http.Client
	passwordHash [sha256.Size]byte
	loginRate    *limiter
	mu           sync.Mutex
	sessions     map[string]time.Time
}

func (s *server) startAdmin(liveKit *url.URL) (*http.Server, error) {
	address := fmt.Sprintf("127.0.0.1:%d", s.cfg.AdminPort)
	listener, err := net.Listen("tcp4", address)
	if err != nil {
		return nil, err
	}
	password, err := adminPassword(filepath.Join(s.cfg.DataDir, "admin-password.txt"))
	if err != nil {
		listener.Close()
		return nil, err
	}
	panel := adminPanel{server: s, liveKit: liveKit, passwordHash: sha256.Sum256([]byte(password)),
		client: &http.Client{Timeout: 2 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		}},
	}
	admin := &http.Server{Handler: panel.routes(), ReadHeaderTimeout: 5 * time.Second,
		ReadTimeout: 10 * time.Second, WriteTimeout: 10 * time.Second, IdleTimeout: 30 * time.Second}
	go func() {
		if err := admin.Serve(listener); err != nil && !errors.Is(err, http.ErrServerClosed) {
			slog.Error("admin panel stopped", "error", err)
		}
	}()
	slog.Info("admin panel started", "listen", address)
	return admin, nil
}

func adminPassword(path string) (string, error) {
	data, err := os.ReadFile(path)
	if err == nil {
		password := strings.TrimSpace(string(data))
		decoded, decodeErr := base64.RawURLEncoding.DecodeString(password)
		if decodeErr != nil || len(decoded) != 32 {
			return "", errors.New("invalid admin-password.txt")
		}
		if err := os.Chmod(path, 0o600); err != nil {
			return "", err
		}
		return password, nil
	}
	if !errors.Is(err, os.ErrNotExist) {
		return "", err
	}
	var secret [32]byte
	rand.Read(secret[:])
	password := base64.RawURLEncoding.EncodeToString(secret[:])
	if err := os.WriteFile(path, []byte(password+"\n"), 0o600); err != nil {
		return "", err
	}
	return password, nil
}

func (a *adminPanel) routes() http.Handler {
	a.loginRate = newLimiter(30, 10)
	a.sessions = make(map[string]time.Time)
	mux := http.NewServeMux()
	mux.HandleFunc("GET /{$}", a.requireLogin(a.dashboard))
	mux.HandleFunc("GET /login", a.loginPage)
	mux.HandleFunc("POST /login", a.login)
	mux.HandleFunc("POST /logout", a.requireLogin(a.logout))
	mux.HandleFunc("POST /delete-room", a.requireLogin(a.deleteRoom))
	mux.HandleFunc("GET /style.css", func(w http.ResponseWriter, r *http.Request) {
		http.ServeFileFS(w, r, adminFiles, "admin/style.css")
	})
	return securityHeaders(http.NewCrossOriginProtection().Handler(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'")
		host, _, err := net.SplitHostPort(r.Host)
		if err != nil || host != "127.0.0.1" {
			http.Error(w, "Open the panel using 127.0.0.1.", http.StatusBadRequest)
			return
		}
		mux.ServeHTTP(w, r)
	})))
}

func (a *adminPanel) requireLogin(next http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if !a.signedIn(r) {
			http.Redirect(w, r, "/login", http.StatusSeeOther)
			return
		}
		next(w, r)
	}
}

func (a *adminPanel) signedIn(r *http.Request) bool {
	cookie, err := r.Cookie(adminCookie)
	if err != nil {
		return false
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.sessions[cookie.Value].After(a.server.now())
}

func (a *adminPanel) loginPage(w http.ResponseWriter, r *http.Request) {
	if a.signedIn(r) {
		http.Redirect(w, r, "/", http.StatusSeeOther)
		return
	}
	renderAdmin(w, "login.html", http.StatusOK, "")
}

func (a *adminPanel) login(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, 2048)
	if err := r.ParseForm(); err != nil {
		renderAdmin(w, "login.html", http.StatusBadRequest, "Enter your username and password.")
		return
	}
	if !a.loginRate.allow("admin") {
		renderAdmin(w, "login.html", http.StatusTooManyRequests, "Too many sign-in attempts. Try again in a few minutes.")
		return
	}
	password := sha256.Sum256([]byte(r.PostForm.Get("password")))
	if subtle.ConstantTimeCompare(password[:], a.passwordHash[:]) != 1 || r.PostForm.Get("username") != "admin" {
		renderAdmin(w, "login.html", http.StatusUnauthorized, "The username or password is incorrect.")
		return
	}

	now := a.server.now()
	session := rand.Text()
	a.mu.Lock()
	for key, expires := range a.sessions {
		if !expires.After(now) {
			delete(a.sessions, key)
		}
	}
	if old, err := r.Cookie(adminCookie); err == nil {
		delete(a.sessions, old.Value)
	}
	a.sessions[session] = now.Add(adminSessionLifetime)
	a.mu.Unlock()
	setAdminCookie(w, session, int(adminSessionLifetime/time.Second))
	http.Redirect(w, r, "/", http.StatusSeeOther)
}

func (a *adminPanel) logout(w http.ResponseWriter, r *http.Request) {
	if cookie, err := r.Cookie(adminCookie); err == nil {
		a.mu.Lock()
		delete(a.sessions, cookie.Value)
		a.mu.Unlock()
	}
	setAdminCookie(w, "", -1)
	http.Redirect(w, r, "/login", http.StatusSeeOther)
}

func setAdminCookie(w http.ResponseWriter, value string, maxAge int) {
	http.SetCookie(w, &http.Cookie{Name: adminCookie, Value: value, Path: "/", MaxAge: maxAge,
		HttpOnly: true, Secure: true, SameSite: http.SameSiteStrictMode})
}

func renderAdmin(w http.ResponseWriter, name string, status int, data any) {
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.WriteHeader(status)
	if err := adminPages.ExecuteTemplate(w, name, data); err != nil {
		slog.Warn("could not render admin panel")
	}
}

type adminRoom struct {
	ID           string
	Invite       string
	LastUsed     string
	Participants uint32
}

type adminView struct {
	Name                                          string
	Host                                          string
	Version                                       string
	ServerLink                                    string
	RoomCount, MaxRooms, MaxRoomSize, ActiveRooms int
	Participants                                  uint64
	LiveKitOK, Deleted                            bool
	Rooms                                         []adminRoom
	Page, Pages, Previous, Next                   int
}

func (a *adminPanel) dashboard(w http.ResponseWriter, r *http.Request) {
	s := a.server
	activity := a.liveRooms(r.Context())
	rooms := s.rooms.snapshot()
	view := adminView{Name: s.cfg.Name, Host: s.cfg.PublicHost, Version: version, ServerLink: s.serverLink(),
		RoomCount: len(rooms), MaxRooms: s.rooms.max, MaxRoomSize: s.cfg.MaxRoomSize,
		LiveKitOK: activity != nil, Deleted: r.URL.Query().Get("deleted") == "1"}
	if view.Name == "" {
		view.Name = "Couchline server"
	}
	ids := make([]string, 0, len(rooms))
	for id := range rooms {
		ids = append(ids, id)
		if count := activity[id]; count > 0 {
			view.ActiveRooms++
			view.Participants += uint64(count)
		}
	}
	sort.Slice(ids, func(i, j int) bool {
		left, right := ids[i], ids[j]
		if (activity[left] > 0) != (activity[right] > 0) {
			return activity[left] > 0
		}
		if !rooms[left].LastUsed.Equal(rooms[right].LastUsed) {
			return rooms[left].LastUsed.After(rooms[right].LastUsed)
		}
		return left < right
	})
	page, _ := strconv.Atoi(r.URL.Query().Get("page"))
	view.Pages = max(1, (len(ids)+adminPageSize-1)/adminPageSize)
	view.Page = min(max(1, page), view.Pages)
	if view.Page > 1 {
		view.Previous = view.Page - 1
	}
	if view.Page < view.Pages {
		view.Next = view.Page + 1
	}
	start := (view.Page - 1) * adminPageSize
	for _, id := range ids[start:min(start+adminPageSize, len(ids))] {
		view.Rooms = append(view.Rooms, adminRoom{ID: id,
			Invite: s.inviteLink(id), LastUsed: rooms[id].LastUsed.UTC().Format("2 Jan 2006, 15:04"),
			Participants: activity[id]})
	}
	renderAdmin(w, "page.html", http.StatusOK, view)
}

func (room adminRoom) Label() string {
	return "Room " + room.ID[max(0, len(room.ID)-6):]
}

func (a *adminPanel) deleteRoom(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, 1024)
	if err := r.ParseForm(); err != nil || !validRoomID(r.PostForm.Get("room")) {
		http.Error(w, "Invalid room.", http.StatusBadRequest)
		return
	}
	room := adminRoom{ID: r.PostForm.Get("room")}
	page, _ := strconv.Atoi(r.PostForm.Get("page"))
	page = max(1, page)
	if r.PostForm.Get("confirm") != "1" {
		renderAdmin(w, "delete.html", http.StatusOK, struct {
			Room adminRoom
			Page int
		}{Room: room, Page: page})
		return
	}
	if err := a.server.rooms.revoke(room.ID); err != nil {
		slog.Error("could not delete room", "error", err)
		http.Error(w, "The room could not be deleted. Try again.", http.StatusInternalServerError)
		return
	}
	http.Redirect(w, r, fmt.Sprintf("/?page=%d&deleted=1", page), http.StatusSeeOther)
}

func (a *adminPanel) liveRooms(ctx context.Context) map[string]uint32 {
	s := a.server
	now := s.now()
	token, err := signClaims(s.apiSecret, tokenClaims{
		Issuer: s.apiKey, NotBefore: now.Add(-time.Minute).Unix(), Expires: now.Add(time.Minute).Unix(),
		Video: videoGrant{RoomList: true},
	})
	if err != nil {
		return nil
	}
	endpoint := a.liveKit.JoinPath("twirp/livekit.RoomService/ListRooms")
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint.String(), strings.NewReader("{}"))
	if err != nil {
		return nil
	}
	request.Header.Set("Content-Type", "application/json")
	request.Header.Set("Authorization", "Bearer "+token)
	response, err := a.client.Do(request)
	if err != nil {
		return nil
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return nil
	}
	var result struct {
		Rooms []struct {
			Name              string `json:"name"`
			Participants      uint32 `json:"num_participants"`
			ParticipantsCamel uint32 `json:"numParticipants"`
		} `json:"rooms"`
	}
	if err := json.NewDecoder(io.LimitReader(response.Body, 16<<20)).Decode(&result); err != nil {
		return nil
	}
	activity := make(map[string]uint32, len(result.Rooms))
	for _, room := range result.Rooms {
		activity[room.Name] = max(room.Participants, room.ParticipantsCamel)
	}
	return activity
}

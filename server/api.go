package main

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"html/template"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"strings"
	"time"
	"unicode/utf8"
)

const protocolVersion = 2

type server struct {
	cfg        config
	rooms      *roomStore
	createRate *limiter
	joinRate   *limiter
	apiKey     string
	apiSecret  string
	// fingerprint is the SHA-256 of the self-signed certificate, empty with a domain.
	fingerprint string
	now         func() time.Time
}

func (s *server) routes(rtc http.Handler) http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /{$}", s.landing)
	mux.HandleFunc("GET /api/info", s.info)
	mux.HandleFunc("POST /api/rooms", s.createRoom)
	mux.HandleFunc("POST /api/join", s.join)
	mux.Handle("/rtc", rtc)
	mux.Handle("/rtc/", rtc)
	return securityHeaders(mux)
}

func securityHeaders(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		h := w.Header()
		h.Set("X-Content-Type-Options", "nosniff")
		h.Set("Referrer-Policy", "no-referrer")
		h.Set("X-Frame-Options", "DENY")
		next.ServeHTTP(w, r)
	})
}

func (s *server) clientIP(r *http.Request) string {
	if s.cfg.TrustProxy {
		if forwarded := r.Header.Get("X-Forwarded-For"); forwarded != "" {
			return strings.TrimSpace(strings.Split(forwarded, ",")[0])
		}
	}
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		return r.RemoteAddr
	}
	return host
}

func writeJSON(w http.ResponseWriter, status int, value any) {
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	encoder := json.NewEncoder(w)
	encoder.SetEscapeHTML(false) // links contain '&'; this is JSON, not HTML
	encoder.Encode(value)
}

func writeError(w http.ResponseWriter, status int, message string) {
	writeJSON(w, status, map[string]string{"error": message})
}

func (s *server) info(w http.ResponseWriter, _ *http.Request) {
	writeJSON(w, http.StatusOK, map[string]any{
		"service": "couchline", "protocol": protocolVersion,
		"name": s.cfg.Name, "max_room_size": s.cfg.MaxRoomSize,
	})
}

func (s *server) createRoom(w http.ResponseWriter, r *http.Request) {
	if !s.createRate.allow(s.clientIP(r)) {
		writeError(w, http.StatusTooManyRequests, "Too many new rooms from your network. Try again later.")
		return
	}
	id, err := s.rooms.create()
	if errors.Is(err, errTooManyRooms) {
		writeError(w, http.StatusServiceUnavailable, "This server is full. Try again later.")
		return
	}
	if err != nil {
		writeError(w, http.StatusInternalServerError, "Could not create the room.")
		return
	}
	slog.Info("room created", "rooms", s.rooms.count())
	writeJSON(w, http.StatusCreated, map[string]any{"room": id, "invite": s.inviteLink(id)})
}

type joinRequest struct {
	Room string `json:"room"`
	Name string `json:"name"`
}

func (s *server) join(w http.ResponseWriter, r *http.Request) {
	if !s.joinRate.allow(s.clientIP(r)) {
		writeError(w, http.StatusTooManyRequests, "Too many joins from your network. Try again in a minute.")
		return
	}
	var request joinRequest
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 2048)).Decode(&request); err != nil {
		writeError(w, http.StatusBadRequest, "Bad request.")
		return
	}
	name := cleanName(request.Name)
	if !validRoomID(request.Room) || !s.rooms.touch(request.Room) {
		writeError(w, http.StatusNotFound, "This room does not exist or has expired. Ask for a new invite.")
		return
	}
	identity := make([]byte, 8)
	rand.Read(identity)
	token, err := signToken(s.apiKey, s.apiSecret, request.Room, hex.EncodeToString(identity), name,
		s.now(), 12*time.Hour)
	if err != nil {
		writeError(w, http.StatusInternalServerError, "Could not join the room.")
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"token": token, "max_room_size": s.cfg.MaxRoomSize})
}

func cleanName(name string) string {
	name = strings.Join(strings.Fields(name), " ")
	if !utf8.ValidString(name) {
		name = strings.ToValidUTF8(name, "")
	}
	if runes := []rune(name); len(runes) > 48 {
		name = string(runes[:48])
	}
	if name == "" {
		name = "Guest"
	}
	return name
}

func (s *server) linkQuery() url.Values {
	query := url.Values{"host": {s.cfg.PublicHost}}
	if s.fingerprint != "" {
		query.Set("fp", s.fingerprint)
	}
	return query
}

func (s *server) serverLink() string {
	query := s.linkQuery()
	if s.cfg.Name != "" {
		query.Set("name", s.cfg.Name)
	}
	return "couchline://server?" + query.Encode()
}

func (s *server) inviteLink(room string) string {
	query := s.linkQuery()
	query.Set("room", room)
	return "couchline://join?" + query.Encode()
}

var landingPage = template.Must(template.New("landing").Parse(`<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{{.Name}} · Couchline server</title>
<style>
body{font:16px/1.5 system-ui,sans-serif;background:#12171b;color:#e8edf0;display:grid;place-items:center;min-height:100vh;margin:0}
main{max-width:560px;padding:32px}h1{font-size:26px;margin:0 0 8px}p{color:#aebbc5}
a.button{display:inline-block;background:#f0a83c;color:#12171b;padding:12px 20px;border-radius:10px;font-weight:600;text-decoration:none;margin:12px 0}
code{display:block;background:#1d252b;padding:12px;border-radius:8px;word-break:break-all;color:#e8edf0;user-select:all}
</style></head><body><main>
<h1>{{.Name}}</h1>
<p>This is a Couchline server. Install the Couchline app, then add this server to it.</p>
<a class="button" href="{{.Link}}">Open in Couchline</a>
<p>If the button does nothing, copy this link and choose <b>Add server</b> in the app:</p>
<code>{{.Link}}</code>
</main></body></html>`))

func (s *server) landing(w http.ResponseWriter, _ *http.Request) {
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'")
	name := s.cfg.Name
	if name == "" {
		name = "Couchline server"
	}
	landingPage.Execute(w, map[string]any{"Name": name, "Link": template.URL(s.serverLink())})
}

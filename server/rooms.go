package main

import (
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"sync"
	"time"
)

// Room IDs are 128 random bits. Knowing the ID is what lets someone join, so
// it doubles as the room's secret: the invite link is the only way in.
const roomIDBytes = 16

var errTooManyRooms = errors.New("this server has reached its room limit")

type roomRecord struct {
	Created  time.Time `json:"created"`
	LastUsed time.Time `json:"last_used"`
}

type roomStore struct {
	mu      sync.Mutex
	path    string
	rooms   map[string]*roomRecord
	max     int
	expiry  time.Duration
	dirty   bool
	now     func() time.Time
	persist chan struct{}
}

func openRoomStore(path string, max int, expiry time.Duration) (*roomStore, error) {
	s := &roomStore{path: path, rooms: map[string]*roomRecord{}, max: max, expiry: expiry,
		now: time.Now, persist: make(chan struct{}, 1)}
	data, err := os.ReadFile(path)
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return nil, err
	}
	if len(data) > 0 {
		if err := json.Unmarshal(data, &s.rooms); err != nil {
			return nil, err
		}
	}
	s.prune()
	return s, nil
}

func newRoomID() string {
	b := make([]byte, roomIDBytes)
	if _, err := rand.Read(b); err != nil {
		panic(err)
	}
	return base64.RawURLEncoding.EncodeToString(b)
}

func validRoomID(id string) bool {
	b, err := base64.RawURLEncoding.DecodeString(id)
	return err == nil && len(b) == roomIDBytes
}

func (s *roomStore) create() (string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.prune()
	if len(s.rooms) >= s.max {
		return "", errTooManyRooms
	}
	id := newRoomID()
	now := s.now()
	s.rooms[id] = &roomRecord{Created: now, LastUsed: now}
	s.markDirty()
	return id, nil
}

// touch reports whether the room exists and records that it was used.
func (s *roomStore) touch(id string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	room, ok := s.rooms[id]
	if !ok {
		return false
	}
	if now := s.now(); now.Sub(room.LastUsed) > time.Hour {
		room.LastUsed = now
		s.markDirty()
	}
	return true
}

func (s *roomStore) count() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.rooms)
}

func (s *roomStore) prune() {
	cutoff := s.now().Add(-s.expiry)
	for id, room := range s.rooms {
		if room.LastUsed.Before(cutoff) {
			delete(s.rooms, id)
			s.dirty = true
		}
	}
}

func (s *roomStore) markDirty() {
	s.dirty = true
	select {
	case s.persist <- struct{}{}:
	default:
	}
}

// saveLoop writes the room list at most every few seconds, atomically.
func (s *roomStore) saveLoop(stop <-chan struct{}) {
	ticker := time.NewTicker(time.Hour)
	defer ticker.Stop()
	for {
		select {
		case <-stop:
			s.save()
			return
		case <-ticker.C:
			s.mu.Lock()
			s.prune()
			s.mu.Unlock()
		case <-s.persist:
			time.Sleep(3 * time.Second)
		}
		s.save()
	}
}

func (s *roomStore) save() error {
	s.mu.Lock()
	if !s.dirty {
		s.mu.Unlock()
		return nil
	}
	data, err := json.Marshal(s.rooms)
	s.dirty = false
	s.mu.Unlock()
	if err != nil {
		return err
	}
	tmp, err := os.CreateTemp(filepath.Dir(s.path), ".rooms-*.json")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmp.Name(), s.path)
}

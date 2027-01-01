package main

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"time"
)

// LiveKit access tokens are HS256 JWTs signed with the API secret. See
// https://docs.livekit.io/home/get-started/authentication/ for the claims.
type videoGrant struct {
	Room           string `json:"room"`
	RoomJoin       bool   `json:"roomJoin"`
	CanPublish     bool   `json:"canPublish"`
	CanSubscribe   bool   `json:"canSubscribe"`
	CanPublishData bool   `json:"canPublishData"`
	// Only microphone audio; no camera or screen share in Couchline rooms.
	CanPublishSources []string `json:"canPublishSources"`
	RoomList          bool     `json:"roomList,omitempty"`
}

type tokenClaims struct {
	Issuer    string     `json:"iss"`
	Subject   string     `json:"sub"`
	Name      string     `json:"name"`
	NotBefore int64      `json:"nbf"`
	Expires   int64      `json:"exp"`
	Video     videoGrant `json:"video"`
}

func signToken(apiKey, apiSecret, room, identity, name string, now time.Time, ttl time.Duration) (string, error) {
	return signClaims(apiSecret, tokenClaims{
		Issuer: apiKey, Subject: identity, Name: name,
		NotBefore: now.Add(-time.Minute).Unix(), Expires: now.Add(ttl).Unix(),
		Video: videoGrant{Room: room, RoomJoin: true, CanPublish: true, CanSubscribe: true,
			CanPublishData: true, CanPublishSources: []string{"microphone"}},
	})
}

func signClaims(apiSecret string, claims tokenClaims) (string, error) {
	header := base64.RawURLEncoding.EncodeToString([]byte(`{"alg":"HS256","typ":"JWT"}`))
	payload, err := json.Marshal(claims)
	if err != nil {
		return "", err
	}
	unsigned := header + "." + base64.RawURLEncoding.EncodeToString(payload)
	mac := hmac.New(sha256.New, []byte(apiSecret))
	mac.Write([]byte(unsigned))
	return unsigned + "." + base64.RawURLEncoding.EncodeToString(mac.Sum(nil)), nil
}

# Couchline browser extension: privacy policy

Last updated: 24 December 2026

The Couchline extension keeps a YouTube tab in sync with the Couchline desktop app. It runs only on `www.youtube.com` and `m.youtube.com`.

## What it reads

While a YouTube tab is open, the extension reads the video player's:

- state (playing, paused, showing an ad, or idle)
- position and length
- playback speed

It also checks whether the tab is in focus, to pick which tab to sync. It checks the page address to see whether a video is open. Neither leaves the browser.

## Where it goes

The extension sends the player information to one place: the Couchline app on the same computer, at `http://127.0.0.1:47480`. It contacts no other server, has no analytics or ads, and stores nothing.

When you are in a Couchline room, the app shares play, pause, jump and speed changes, with the playback position, with the people in that room. They travel through the Couchline server that hosts the room. The developers of Couchline do not receive them, unless they run that server.

## What it never does

It does not read your YouTube account, watch history, comments, cookies or passwords, and it does not sell data or share it with anyone else.

## Stopping it

Remove or turn off the extension in your browser at any time.

## Questions

Open an issue at <https://github.com/mhshahin/couchline/issues>.

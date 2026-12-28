# Playback navigation and panel settings

## Rapid Previous and Next

Two presses of Previous on D could both select C while the decoder was
opening. Once C started, going back again discarded it. Next then jumped
from B to D or to an unrelated queue addition. A second dock click could
also reach the engine after the first switch but before the next panel frame.

- Count steps from the pending history position. Next unwinds pending
  steps. Failure leaves the previous entries and the playing song intact.
- On a successful switch, move the crossed songs into the personal queue
  in playback order. Replay entries have fresh IDs and no payment decisions.
  Keep the original queued request and its listening credit if it was still
  playing. A request that reached its end during the switch settles once.
- Keep viewer requests ahead of personal music. If a manual addition is
  waiting, put the interrupted playlist song before it. Otherwise resume
  the playlist at the interrupted song. Starting a specific playlist row
  clears automatic replays and leaves explicit queue additions alone.
- Both player controls send clicks in order. Within a one-second burst
  they can follow the exact entry acknowledged by the preceding command.
  A different track or player instance still rejects the stale operation.

The tests in `src/engine/navigation.rs` run both immediate and buffered
switches, a pending restart, cancellation, a decoder error, a viewer
request finishing mid-switch and a manual addition. The web tests check
the two controls against a delayed panel update and verify the replay label.

## Invalid settings and stale OBS edits

Malformed output names and a non-string proxy could reset routes. Browsers
omit the default port from HTTP origins, so the panel could also reject
itself on port 80. A password edited in one dock could overwrite a later
OBS connection change in another dock.

Check route types before mutation. Accept implicit HTTP ports only for
the existing local hosts when the configured port is 80. Compare the OBS
port shown by the password editor under the settings lock before saving.
The server tests exercise malformed routes, default port matching and
stale or mixed credentials. The store test
`every_player_preference_survives_a_restart` changes every default key,
plus interaction settings and request bans, writes a file and reloads it.

## Incomplete interaction settings

Saved chat commands without a roulette section could prevent the editor
from opening. An invalid follower duration or vote minimum could still
block saving after switching the control off. Fill missing sections from
defaults, keep saved commands and clear invalid hidden values. Web fixtures
exercise the old profile format and the resulting save request.

## Old results and hidden controls

Deleting the open playlist from another panel left search controls for
the old ID. Switching during a pending text lookup could also disable the
new list's add button. Reset the editor, cancel only its text lookup and
ignore a late response. A pending Jam start similarly checks that its
original dialog still owns the button.

The expansion slider could jump to the last saved value during a second
drag. Release only the current gesture. The Pulse Glass preview now
follows the drawing state and paused cards take queue changes immediately.
Opening broadcast history skips hidden order rows until the user returns.
The [browser checks](audit-integrated-playback.md) cover stale responses,
timing, both queue positions and the number of hidden history reads.

# Personal overlay for Windows

The desktop overlay is off on a new profile. In the Luma tray menu choose
**Show overlay**. The first card opens in edit mode. It displays the
selected live widget above regular windows. The edit toolbar sits below
the widget. Locking it removes the toolbar and keeps the animation.

- Under **Overlay settings → My widget** choose one of the 21 designs.
  The first selection starts from the OBS design. Subsequent choices are
  independent. Turning off the OBS source has no effect on the desktop.
- **Layout** offers Cover, Mini and a timed switch from Cover to Mini
  after eight seconds. Title, artist and time placement follow the theme.
  The glass designs show their CSS material and highlights. Scene
  refraction belongs to the OBS filter.
- Drag the cover or a blank area to move the card. Drag its lower right
  corner to resize it. Edges snap within 12 scaled pixels.
- Use Previous, Pause or Play, and Next on the unlocked card. A click
  belongs to the displayed queue entry. A later entry cannot inherit it.
- Select the padlock to pass clicks through to the window underneath.
  Use **Edit overlay** in the tray to unlock. The close button hides the
  overlay and keeps the player running.
- **Overlay settings** controls scale (75–180%), opacity (40–100%),
  local headphone volume, automatic hiding on pause when locked and
  the show/hide shortcut. **Reset on this screen** restores the default
  size and places an unlocked card near the upper right of the work area
  on the monitor containing the pointer.
- The initial shortcut is **Ctrl+Alt+O**. A new profile registers no
  shortcut until the first activation or an explicit shortcut choice.
  If another application owns the keys, the tray remains available.
  Choose another listed combination or disable the shortcut.
- Capture exclusion is optional and off by default. Windows 10 version
  2004 and newer can honor this [capture request](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity).
  A failed request hides the card and retains the request on every
  retry. Turn it off explicitly in the tray to allow unprotected display.
  Check the actual capture method and scene before broadcasting.
  This option cannot guarantee privacy.

## Implementation and boundaries

The Windows tray thread owns a [layered tool window](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features).
It uses a per-monitor DPI context, clamps
position to available work areas and saves settings under
`personal_overlay` in the same `player.json` as the player. Volume uses
the existing `volume_self` setting. The stream slider is independent.
Desktop preferences stay out of OBS widget and dock settings responses.

The host uses the installed WebView2 Runtime and one
[composition controller](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2compositioncontroller).
The controller is muted before navigation. Only the player's loopback
widget URL can navigate. No host objects, external windows or script
dialogs are exposed. A message from that URL can report a numeric queue
entry ID. Native hit testing handles controls and drag gestures. The
empty surface passes clicks through until the first viewer snapshot
has been displayed, including when opening in edit mode.

The shared viewer runs under `/widget?desktop=1`. Its initial snapshot and
single order and level subscription use `desktop=true`. The desktop
projection omits scene placement, disables video, and includes the
upcoming images needed by Deck and Jellyfish. The widget uses the
[shared stereo meter](widget-lifecycle.md) and never reports a request as
shown on stream. Existing player settings for cover transitions and
music lighting apply. The private WebView2 data folder is
`.luma-webview` under the player data directory.

Snapshot, Garden, Jellyfish and Shards can animate entirely from the
clock. Cassette and Purr need sound levels only in their smaller faces.
The host suppresses spectrum events and the HTTP fallback for these
designs when no part of the selected layout uses them. Auto keeps
levels for the upcoming Mini face. Music lighting always keeps levels.
The [overlay measurements](overlay-performance.md) cover this change.

The desktop window has no taskbar button or Alt+Tab entry. Hiding closes
the controller and destroys the window. Obsolete callbacks have no
receiver after closure. A locked widget hidden by pause checks only for
resumption. Showing it starts from the latest queue cursor.

## Fallback

When the SDK loader, installed runtime or controller is unavailable,
the tray reports the failure and offers a basic GDI+ card. Hiding and
showing the overlay retries the animated widget. Luma never downloads
a browser or runs an installer. The fallback uses no browser, spectrum
calculation, video decoder, extra audio device or request receipt.

The fallback checks the current entry every 350 ms and repaints on
display changes. It requests at most one current JPEG or PNG from the
[shared artwork cache](bugs-music-proxy.md#covers-bypassed-the-saved-route).
The cache honors the music proxy and follows no redirects.
The download limit is 4 MiB and the dimension limit is 4096 pixels per
side. The player retains a square 256 px copy. A record symbol replaces
missing or unsupported artwork. No track is looked up just to fill a cover.

## Desktop checks

On a Windows desktop with the local SDK loader and runtime, use
`cargo test --locked --offline --jobs 1 --bin luma -- --test-threads=1 --ignored desktop_controller_uses_the_local_viewer native_overlay_uses_the_tray`.
The first test starts an isolated loopback player with the OBS setting
off. It waits for the real page to report the current entry, toggles
click-through, changes the theme and checks window destruction. The
second exercises the fallback and shortcut conflict path. Both use a
temporary profile. Neither needs a running OBS instance.

The following checks cover failures observed during development.

- A browser socket could outlive a hidden controller and keep sampling
  audio until the network service closed. Dropping the controller now
  ends its event stream directly. A server test holds the old response
  open, closes the desktop subscription, then attaches a fresh reader
  to the current theme with OBS still off.
- A short-lived file reader on Windows could deny an atomic replacement
  of `player.json` while the tray changed a setting. The tray schedules
  one retry after 200 ms. It reads current settings and never sleeps
  with the engine locked. A persistent failure uses the existing player
  notice. A test opens the file without delete sharing, edits the card,
  changes headphone volume before the retry and checks both saved values.
- A landscape window scaled down square artwork and the artist line
  together. On Deck the artist could appear about six pixels tall.
  Portrait designs now have a taller viewport in Cover and Auto.
  Mini uses its own shorter viewport. Jellyfish reserves extra space
  above the artwork for the glow. Tests cover the layout switch and
  removal of the extra margin when changing designs.

## Review and verification

The Ponytail review traced the tray actions through the controller,
the HTTP projection and the existing viewer back to the player. The
highest impact findings were the surviving meter subscription and
stale transport actions. A late click could affect another queue
entry after the displayed track had changed. Commands now carry the
displayed occurrence and the engine rejects stale IDs. A regression
test delivers a click across an entry change.

The review also checked what remained active with a hidden viewer.
An independent meter loop or second video player would keep work alive
with no window. The actual desktop route uses the existing stream and
suppresses video requests. A muted desktop run with an active preview
received 57.7 level events per second per viewer and evaluated about
54 spectra per second in total. See the [timing and memory checks](overlay-performance.md)
for the separate rendering measurements and rejected experiments.

All 21 themes were captured in both Cover and Mini in isolated
WebView2 runs. A browser check also measured the two Cassette hub
clocks, pause and resume, a layout switch, disabled cover effects,
the seven moving Shards fragments and cleanup on page exit.
The [OBS lifetime checks](widget-lifecycle.md) used a separate profile.
An OBS Window Capture of a controlled test window gave identical frames
with exclusion enabled and disabled. This case cannot demonstrate
protection. Display Capture and Game Capture remain unverified.

The review covers the development branch. Packaging checks validate
the SDK loader, the script and package file lists. A packaged release
and live broadcast remain outside these checks.

# Widget gallery

## Player and OBS

The dock and settings share one picker. Saved Poster selections migrate
to Deck while keeping the display mode.
The seven additional designs have these persisted keys.

| Design | Setting |
| --- | --- |
| Deck | `deck` |
| Snapshot | `snapshot` |
| Vinyl | `turntable` |
| Garden | `garden` |
| Pulse | `pulse`, `pulse_mist`, `pulse_glass` |
| Jellyfish | `jelly` |
| Purr | `cat` |

The retired `vinyl` setting still migrates to Panorama. Pulse Glass uses the
same Bridge eligibility check as Liquid Glass. It falls back to solid Pulse
until the filter draws, or when the plugin is removed. Pulse Mist needs no
plugin.

The viewer and preview tiles share the layouts and animations in
[web/designs](../web/designs). The server embeds the scripts in
`/widget-themes.js` and serves their shadow styles at `/widget-designs.css`.
The live adapter keeps one muted video through layout changes and notices.
It uses the six meter levels, track clock and existing artwork cache.
Deck and Jellyfish read the ordered thumbnail slots from `poster_cards`.
The new themes advance the event cursor on a received request and display
only the accepted or declined result.

### Dock previews

The picker starts every tile in Mini. After 650 ms of pointer hover or
keyboard focus, one tile cycles through Cover, Clip (when `now.clip` is
true) and Mini at 2.2-second intervals. Clip uses the current artwork
inside the video layout so browsing the gallery never starts a decoder.
Leaving the tile resets it. Reduced motion keeps the previews in Mini.

On pointer movement the face tilts toward the cursor and grows to 1.45×
when space permits. The button keeps its grid position. The face renders
at twice the display resolution to keep the enlarged artwork and labels
sharp. Edge tiles grow inward. A single desktop column can use the space
beside it. Check both edges of the dock and the Settings picker with the
same track, including a change of tilt during the preview cycle.

Five older themes lost their left half because the panel's `--side` colour
reached a shadow stylesheet expecting a length for the OBS anchor.
Preview frames now centre independently of that anchor. Browser checks
compared the bounds of all 17 miniatures with their containers in the
340 and 410 px docks and in Settings at 1100 px.

### Mist sizing

Compact Mist previously had a separate 320 × 46 frame, smaller typography
and shorter meter bars. Its gallery sample also omitted the second line
and clock. Removing these overrides restores the 340 × 52 Island frame
and identical sample geometry. Compare both themes with the same song,
source density and canvas position. Only the surface and lighting differ.

## Standalone demo

Open [the gallery](../gallery/index.html) directly in a modern browser.
The demo has no connection to the player, OBS or the network.
Run `node gallery/pack.cjs` to inline the scripts, styles and images in a
single HTML file under `dist/`. Run `node --test tests/gallery.test.cjs`
to check the templates, queue and portable build.

Vinyl and Pulse stopped rendering in the standalone page after the
shared face gained a call to `nocturneDecor`. The gallery now loads
`nocturne.js` before `face.js`, as the viewer does. The template tests
execute the dependencies declared by the real page in that same order.
The demo still showcases the original seven designs.

Each clip uses a 16:9 screen. The four demo scenes combine still art with
animated canvas layers. The controls play simulated events and levels.
A local video replaces the scene, loops muted and keeps its aspect ratio.
File selection leaves the sample track metadata and timeline in place.

Pulse has three surfaces in every layout. Solid uses a dark backing, Mist
allows the underlying scene to show through and Glass uses CSS backdrop
blur. The latter approximates the OBS filter in the standalone browser.

## Track changes

The incoming card owns the live video. An outgoing still and temporary
layers are discarded on completion or interruption. Each design stages the
same handoff in Clip, Cover and Mini in its own way.

- Deck deals the front card and advances the next two covers in queue order.
- Snapshot feeds a fresh print through rollers and develops the image.
- Vinyl lifts the tonearm and loads a record from the next sleeve.
- Garden blooms over the old image, then sheds petals to reveal the new one.
- Pulse changes the image along a moving spectrum trace.
- Jellyfish carries the next cover in a small bubble that grows and bursts.
- The cat claws the old image apart along a jagged cut.

## Browser checks

- Try all designs in Clip, Cover and Mini modes. Replay arrival, skip rapidly,
  send a request twice, pause and resume. Check the titles and remove stale
  layers when a new event interrupts the previous one.
- Choose a portrait clip. Switching designs should preserve the same video
  element and playback time. Keep every request outside the frame.
- Check keyboard navigation, the phone layout, reduced motion and changing
  the stage background. Verify the packed file with networking disabled.
- Trigger both request outcomes during a transition. Only the final
  result should appear. Verify the cross is centered at different scales.
  Switching themes or hiding the widget should clear the result and timer.
- Change the Pulse surface in Mini, then open Clip and Cover. The selected
  surface should persist while navigating the gallery.

## Artwork

The built-in ImageGen tool generated the following original backgrounds.
The WebP assets are in [gallery/art](../gallery/art). Each scene prompt
below used this additional instruction.

> Extra wide landscape aspect ratio exactly 16:9, full bleed edge to edge, no text, no writing, no logos, no watermark, no frame, no panels, no borders or letterboxing.

### afterglow.webp

A cinematic, emotionally stirring still frame from an original high production Japanese animated music video. A beautiful young adult woman with short windswept midnight black bob hair, large off-white studio headphones over her ears and a loose ivory shirt stands near a seaside overlook in a Japanese coastal town. Seen from behind in three-quarter profile on the RIGHT third looking left to the luminous sunset. Her upper torso and head fill half the height, her hair flies to the right in the breeze, lit by brilliant warm rim light. A huge peach sun setting on the LEFT over the sea with glittering golden reflections, deep indigo headlands, tiny hillside houses, crossing telephone wires, tall thin poles on far left, dark foreground coastal railing. Astonishing swirling coral-edged cumulus lit up in peach, pink, lilac and deeper indigo blue sky overhead. Nostalgic, saturated, glowing backlight, jewel-like colours, atmospheric depth, crisp line art and exquisite hand-painted background detail. Strong readable silhouettes even small. No birds or petals.

### pelagic.webp

An astonishing still frame from an original hand-painted anime dream sequence. A single enormous graceful humpback whale floating through a luminous turquoise sky over a moonlit archipelago. Whale gliding to left, silhouette with sparkling flecks and bright cyan rim light, long fins, readable shape occupying center upper two thirds, diagonal, tail up to the right. Billowing teal and ocean-blue clouds tinted with emerald light, small glowing moon on the left. Tiny sailboat on the sea below. Sense of vastness, midnight, bioluminescence. Dramatic vivid deep blue-green glow. Crisp lines, painterly sky and cloud detail, intentional graphic composition, rich dark navy shadows, exquisite atmospheric depth.

### redline.webp

An iconic cinematically framed hand-drawn anime still with a gorgeously detailed 1980s wedge-shaped classic dark red Japanese sports coupe parked sideways on the edge of a high cliff road in California. Rear three-quarter view from low angle looking up, elegant retro black spoiler, glowing red taillights, shiny reflections catching bright scarlet light; car occupies most of the lower half. Dramatic huge perfectly round pale yellow sun in blazing tangerine-scarlet sky behind the car, bands of wispy orange and burgundy clouds, silhouetted palms at the edges, distant layered mountains and a hint of ocean. Bold asymmetry, iconic graphic composition. Brilliant ruby red, amber, warm gold, black ink shadows. Evocative vintage city pop record art. Highly polished exquisite background paint, crisp thin linework.

### bloom.webp

A dreamy still frame of an original vibrant, colorful hand-painted Japanese animated movie. Wide windswept spring meadow covered with oversized coral red poppies and white daisies as far as the eye can see. Tall expressive flowers in the foreground on the left, gently undulating grassy green hills with a charming small country house with a red roof and a single giant leafy tree on right, distant hazy hills, spectacular sunlit fair weather white clouds in a deep azure cyan sky. Impossibly fresh lush greens, chartreuse, saturated red, butter yellow. Late afternoon sunshine bathes the whole scene in light. Exquisite brushwork and crisp fine natural details, rich atmospheric depth. No people, no birds.

### night.webp

The stage used its own prompt without the scene instruction.

Extra-wide 21:9 panoramic landscape illustration, an understated, beautiful midnight wallpaper for a night music player. Dim, quiet deep ink indigo sky full of scattered tiny crisp white stars, fading gently to misty periwinkle, muted amethyst and dusty rose on the low horizon at lower 65% of image. Faint wispy cirrus, a single faint shooting star on upper left. Lovely hand-painted atmospheric layered silhouettes of blue-purple mountain ranges receding to a central vanishing point, with dark very finely detailed silhouetted evergreen forest framing only the lower left and right edges, and a still calm dark alpine lake reflecting a subtle violet glow in the bottom fifth in between. The central 40% of the image will be obscured, so keep the center clear. Widescreen anime background painting with flat screen printed shapes, serene dreamy, mostly dark midnight blue and indigo, gentle fine grain. Elegant, spare, abstract and clean, soft depth in the distant mountains, stunning sky. No bright areas, no large focal point, no moon, no sun, no buildings, no people, no text, no graphics, no borders. Dark at top and bottom, a soft glow near horizon.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");
const pack = require("../gallery/pack.cjs");

// Load the demo's actual dependencies in browser order, before DOM setup.
const read = file => fs.readFileSync(path.join(__dirname,"../gallery",file),"utf8");
const scripts = Array.from(read("index.html").matchAll(/<script defer src="([^"]+)">/g), m => m[1]);
const source = scripts.slice(0, scripts.indexOf("widgets.js")+1).map(read).join("\n");
const {themes, tracks, widgetMarkup, miniature, outcomeIcon} = vm.runInNewContext(
  source + "\n({themes, tracks, widgetMarkup, miniature, outcomeIcon})"
);

test("each design has a dedicated clip, track and request area", () => {
  assert.deepEqual(Array.from(themes, ([key]) => key),
    ["deck","print","vinyl","garden","pulse","jelly","cat"]);
  assert.equal(new Set(themes.map(([,name]) => name)).size, 7);
  for (const [key] of themes) {
    assert.ok(!miniature(key).includes("undefined"));
    for (const [index, song] of tracks.entries()) {
      const html = widgetMarkup(key, index);
      assert.equal(html.match(/class="screen"/g)?.length, 1);
      const [track, request] = html.split('<div class="request" hidden>');
      assert.ok(track.includes(song.title) && track.includes(song.artist), key);
      const next = tracks[(index+1) % tracks.length];
      assert.ok(request.includes(next.title) && request.includes(next.art), key);
    }
  }
});

test("results use symmetric SVG geometry and skip intermediate order text", () => {
  assert.match(outcomeIcon(false), /viewBox="0 0 24 24"/);
  assert.match(outcomeIcon(false), /M5 5L19 19M19 5L5 19/);
  assert.notEqual(outcomeIcon(true), outcomeIcon(false));
  assert.doesNotMatch(pack(), /Провер(ка|яем) заказ|data-state=.?(checking|pending)/i);
});

test("jellyfish previews the next song before it surfaces", () => {
  for (const mode of ["clip","art","mini"]) {
    for (let i=0; i<tracks.length; i++) {
      const html = widgetMarkup("jelly",i,mode);
      const tag = html.split('class="next-cover"')[1].split(">")[0];
      assert.ok(tag.includes(tracks[(i+1)%tracks.length].art));
    }
  }
});

test("the jellyfish and cat have dedicated compact layouts", () => {
  const jelly = widgetMarkup("jelly", 1, "mini");
  assert.match(jelly, /class="filament"/);
  assert.doesNotMatch(jelly, /class="timeline"/);
  assert.match(widgetMarkup("jelly", 1, "art"), /class="timeline"/);
  const kitten = widgetMarkup("cat", 2, "mini");
  assert.match(kitten, /class="dream"/);
  assert.match(kitten, /class="bars"/);
  assert.match(widgetMarkup("cat", 2, "art"), /class="fishline"/);
});

test("deck shows the next two covers in order, including wraparound", () => {
  for (let i=0; i<tracks.length; i++) {
    const html = widgetMarkup("deck", i);
    for (const [position, offset] of [["near",1],["far",2]]) {
      const tag = html.split('class="back ' + position + '"')[1].split(">")[0];
      assert.ok(tag.includes(tracks[(i+offset)%tracks.length].art));
    }
  }
});

test("portable gallery includes all styles, executable scripts and local artwork", () => {
  const page = pack();
  assert.doesNotMatch(page, /<script[^>]+src=|rel="stylesheet"|art\/[\w-]+\.webp/);
  const embedded = [...page.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  assert.deepEqual(scripts.slice(-4), ["clips.js","../web/designs/changes.js","../web/designs/motion.js","gallery.js"]);
  assert.equal(embedded.length, scripts.length);
  for (const [,script] of embedded) new vm.Script(script);
  assert.equal(page.match(/<style>/g).length, 4);
  for (const style of ["solid","mist","glass"]) assert.ok(page.includes('data-material="'+style+'"'));
  assert.equal(page.match(/data:image\/webp;base64,UklGR/g).length, tracks.length+1);
});

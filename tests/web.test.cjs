// Run the actual inline scripts with local responses and a small DOM stand-in.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");

function element() {
  const classes = new Set();
  return {
    children: [], dataset: {}, value: "", style: { setProperty(k, v) { this[k] = v; }, getPropertyValue(k) { return this[k] ?? ""; } },
    get firstChild() { return this.children[0] ?? this; },
    get lastChild() { return this.children.at(-1) ?? this; },
    set className(v) { v.split(" ").forEach(c => classes.add(c)); },
    classList: {
      contains: c => classes.has(c), add: c => classes.add(c), remove: c => classes.delete(c),
      toggle: (c, flag) => flag ? classes.add(c) : classes.delete(c)
    },
    addEventListener(type, cb) { this["on" + type] = cb; },
    append(...items) {
      this.children = this.children.filter(c => !items.includes(c)).concat(items);
      for (const item of items) if (item && typeof item === "object") item.parentNode = item.parentElement = this;
    },
    replaceChildren(...items) { this.children = []; this.append(...items); },
    insertBefore(item, target) {
      this.children = this.children.filter(x => x !== item);
      this.children.splice(this.children.indexOf(target), 0, item);
      item.parentNode = item.parentElement = this;
    },
    scrollTop: 0, cloneNode() { return element(); }, focus() {}, scrollTo() {},
    remove() {
      if (this.parentNode) this.parentNode.children = this.parentNode.children.filter(el => el !== this);
      this.parentElement = this.parentNode = null;
    },
    showModal() { this.open = true; }, close() { this.open = false; },
    setAttribute(k, v) { if (k.startsWith("data-")) this.dataset[k.slice(5)] = v; else this[k] = v; },
    getAttribute(k) { return this[k]; }, removeAttribute(k) { delete this[k]; },
    querySelector() { return this; }, closest(s) { return s === ".item" ? this : null; },
    getBoundingClientRect() { return {top: 0, height: 10, left: 0, width: 100}; },
    replaceWith(item) {
      if (this.parentNode) {
        this.parentNode.insertBefore(item,this);
        this.remove();
      }
    },
    setPointerCapture() {}, load() {}
  };
}

async function page(name, data, globals = {}, hidden = false) {
  const ids = {}, timers = new Map(), posts = [];
  const get = id => ids[id] ??= Object.assign(element(), {id});
  const html = readFileSync(join(__dirname, "../web", name + ".html"), "utf8");
  const waves = [...html.matchAll(/<div class="bars">(.*?)<\/div>/g)]
    .map(match => ({children: Array.from(match[1].matchAll(/<i>/g), element)}));
  for (const [,id,htmlBars] of html.matchAll(/<span class="wave" id="([^"]+)"[^>]*>(.*?)<\/span>/g)) {
    get(id).replaceChildren(...Array.from(htmlBars.matchAll(/<i>/g), element));
  }
  const context = vm.createContext({
    document: {
      hidden, body: element(), getElementById: get, createElement: element, createElementNS: element,
      addEventListener(type, cb) { this["on" + type] = cb; },
      querySelectorAll: selector => selector === ".bars" ? waves : [], documentElement: element()
    },
    AbortController, URL, performance, location: {hash: ""}, localStorage: {getItem() {}}, innerHeight: 600, innerWidth: 390, cancelAnimationFrame() {},
    addEventListener() {}, requestAnimationFrame(fn) { if (name === "widget") fn(); },
    setTimeout(fn, ms) { timers.set(ms, fn); return ms; },
    clearTimeout(id) { timers.delete(id); }, setInterval() {}, clearInterval() {},
    async fetch(path, options) {
      if (options.body) posts.push(JSON.parse(options.body));
      // Reuse the same playback fixture for the widget and the panel.
      const result = data[path === "/api/widget-state" ? "/api/state" : path];
      if (result === undefined) throw Error("offline");
      return {ok: true, json: async () => result};
    },
    ...globals
  });
  vm.runInContext(readFileSync(join(__dirname,"../web/music-meter.js"),"utf8"),context);
  if (name === "panel") vm.runInContext(readFileSync(join(__dirname,"../web/panel-i18n.js"),"utf8"),context);
  if (name === "panel") vm.runInContext(readFileSync(join(__dirname,"../web/studio.js"),"utf8"),context);
  if (name === "panel") vm.runInContext(readFileSync(join(__dirname,"../web/downloads.js"),"utf8"),context);
  if (name === "panel") vm.runInContext(readFileSync(join(__dirname,"../web/mix-preview.js"),"utf8"),context);
  if (name === "panel") vm.runInContext(readFileSync(join(__dirname,"../web/spotify.js"),"utf8"),context);
  vm.runInContext(html.match(/<script>([\s\S]*?)<\/script>/)[1], context);
  await new Promise(resolve => setImmediate(resolve));
  return {get, timers, posts, tick: context.tick, run: expr => vm.runInContext(expr, context)};
}

if (process.env.LUMA_PANEL_PORT) {
  test("local album panel", () => require("./album-panel.cjs")(page));
}

test("the offline guide links every section in reading order for language switches", () => {
  const guide = readFileSync(join(__dirname, "..", "guide", "Гайд.html"), "utf8");
  const nav = guide.match(/<nav\b[^>]*>([\s\S]*?)<\/nav>/)[1];
  const sections = Array.from(guide.matchAll(/<section\b[^>]*\bid="([^"]+)"/g), m => m[1]);
  const destinations = Array.from(nav.matchAll(/\bhref="#([^"]+)"/g), m => m[1]);
  assert.ok(sections.includes("mix"));
  assert.deepEqual(destinations, sections);
});

test("the desktop runs the real viewer without OBS placement, airtime receipts or video", async () => {
  const calls=[], ids=[], streams=[], handlers={};
  class EventSource {
    constructor(url) { this.url=url; streams.push(this); }
    addEventListener(type, cb) { this[type]=cb; }
    close() { this.closed=true; }
  }
  const s={instance:5,widget:"auto",widget_theme:"glass",paused:false,expand:8,orders_seq:7,
    canvas:{1:{x:[.4,.6,1],y:[.3,.7,1]}},
    now:{eid:19,session:2,clip:true,playing:true,title:"Dance",elapsed:1,duration:50}};
  const host={postMessage:s=>ids.push(s),addEventListener:(type,fn)=>handlers[type]=fn};
  const {run,get,timers}=await page("widget",{},{
    EventSource, location:{search:"?desktop=1"},URLSearchParams,window:{chrome:{webview:host}},
    async fetch(path) {calls.push(path);return {ok:true,json:async()=>s};}
  });
  assert.equal(streams.length,1);
  assert.match(streams[0].url,/after=7.*stereo=true&desktop=true/);
  assert.ok(get("island").classList.contains("glass"));
  assert.equal(run("placement"),null);
  assert.equal(get("video").src,undefined);
  assert.equal(run("state"),"expanded");
  assert.deepEqual(ids,["19"]);
  const label=get("el");
  let value=label.textContent, writes=0;
  Object.defineProperty(label,"textContent",{
    get(){return value;},set(v){value=v;writes++;}
  });
  run("updateClock(); updateClock()");
  assert.equal(writes,0);
  s.widget_theme="jelly";
  streams[0].state({data:JSON.stringify(s)});
  assert.ok(get("themes").classList.contains("jelly-halo"));
  s.widget_theme="glass";
  streams[0].state({data:JSON.stringify(s)});
  assert.ok(!get("themes").classList.contains("jelly-halo"));
  get("desktop-tools").querySelectorAll=()=>[];
  handlers.message({data:{locked:false,opacity:70,hover:"close"}});
  assert.equal(run("document.body.style.opacity"),"0.7");
  assert.equal(run("document.body.classList.contains('edit')"),true);
  handlers.message({data:{locked:true,opacity:100,hover:""}});
  assert.equal(run("document.body.classList.contains('edit')"),false);
  s.paused=true; s.now.playing=false; s.now.eid=21; s.now.elapsed=10;
  streams[0].state({data:JSON.stringify(s)});
  assert.equal(run("state"),"compact");
  assert.deepEqual(ids,["19","21"]);
  assert.ok(!timers.has(15000));
  s.paused=false; s.now.eid=22; s.now.elapsed=0; s.now.title="Loading";
  streams[0].state({data:JSON.stringify(s)});
  assert.deepEqual(ids,["19","21","22"]);
  assert.equal(run("trackText.title"),"Loading");
  s.now.playing=true;
  streams[0].state({data:JSON.stringify(s)});
  assert.equal(run("state"),"expanded");
  streams[0].onmessage({lastEventId:"5:8",data:JSON.stringify({seq:8,id:8,status:"accepted",title:"A"})});
  assert.equal(run("state"),"notice");
  assert.deepEqual(calls,["/api/widget-state?desktop=true"]);
});

test("the desktop skips subpixel bar repaints without losing slow motion or the first frame after reset", async () => {
  const {run}=await page("widget",{},{
    location:{search:"?desktop=1"},URLSearchParams,window:{},
    async fetch() {return {ok:true,json:async()=>({instance:1,widget:"cover",now:null})};}
  });
  const draw=run("drawLevels"), bars=run("bars");
  run("meter.sample = v => ({wave: [v,0,0,0,0,0]})");
  draw(.5);
  const first=bars[0][0].style.height;
  assert.ok(first);
  for (const v of [.505,.510,.515]) {
    draw(v);
    assert.equal(bars[0][0].style.height,first);
  }
  draw(.52);
  const moved=bars[0][0].style.height;
  assert.ok(parseFloat(moved)>parseFloat(first));
  assert.equal(bars[1][0].style.height,moved);
  run("resetBars()");
  assert.equal(bars[0][0].style.height,"");
  draw(.52);
  assert.equal(bars[0][0].style.height,moved);
  draw(.95);
  assert.ok(parseFloat(bars[0][0].style.height)>90);
});

test("a desktop without a visible meter cancels pending samples and resumes on a lighting change",async()=>{
  const s={instance:1,widget:"cover",widget_theme:"island",now:{eid:3,session:1,playing:true,title:"Test"}};
  let pending,resolve,requests=0;
  const {run,tick}=await page("widget",{},{
    location:{search:"?desktop=1"},URLSearchParams,window:{},
    async fetch(path,{signal}) {
      if(path.includes("levels")) {
        requests++; pending=signal;
        if(requests===1) return new Promise(r=>resolve=r);
        return {ok:true,json:async()=>[-10,-10,-10,-10,-10]};
      }
      return {ok:true,json:async()=>s};
    }
  });
  const old=run("levels()");
  assert.ok(pending);
  s.widget_theme="shards"; s.widget_meter=false;
  await tick();
  assert.ok(pending.aborted);
  await run("levels()");
  assert.equal(requests,1);
  delete s.widget_meter; s.music_glow=true;
  await tick();
  await run("levels()");
  assert.equal(requests,2);
  assert.ok(run("I.classList.contains('live')"));
  resolve({ok:true,json:async()=>[]});
  await old;
  assert.ok(run("I.classList.contains('live')"));
});

test("the desktop waits for a successful initial state, including an empty queue", async()=>{
  const ids=[];
  let online=false;
  const {tick}=await page("widget",{},{
    location:{search:"?desktop=1"},URLSearchParams,
    window:{chrome:{webview:{postMessage:id=>ids.push(id),addEventListener(){}}}},
    async fetch() {return {ok:online,json:async()=>({instance:1,widget:"cover",now:null})};}
  });
  await tick(); await tick();
  assert.deepEqual(ids,[]);
  online=true; await tick();
  assert.deepEqual(ids,["0"]);
});

test("widget starts and polls with the compact state and resumes at its order cursor", async () => {
  const calls=[];
  const {run,tick}=await page("widget",{},{
    async fetch(path) {
      calls.push(path);
      return {ok:true,json:async()=>({instance:7,widget:"cover",orders_seq:42,now:null})};
    }
  });
  await tick();
  assert.deepEqual(calls,["/api/widget-state","/api/widget-state"]);
  assert.equal(run("cursor"),42);
  assert.equal(run("shownNotice"),null);
});

test("OBS source stays live in preview, retires after grace and resumes at a fresh clock and cursor", async () => {
  const handlers={}, streams=[], intervals=new Set();
  class EventSource {
    constructor(url) { this.url=url; streams.push(this); }
    addEventListener(type,cb) { this[type]=cb; }
    close() { this.closed=true; }
  }
  const s={instance:1,widget:"clip",orders_seq:3,now:{eid:7,session:2,clip:true,playing:true,title:"Song",elapsed:1}};
  const {run,get,timers,posts,tick}=await page("widget",{"/api/state":s},{
    EventSource, addEventListener:(type,cb)=>handlers[type]=cb,
    setInterval(fn){intervals.add(fn);return fn;},clearInterval(fn){intervals.delete(fn);}
  });
  const visible=visible=>handlers.obsSourceVisibleChanged({detail:{visible}});
  const active=active=>handlers.obsSourceActiveChanged({detail:{active}});
  const [old]=streams;
  assert.equal(intervals.size,3);
  assert.match(get("video").src,/eid=7&t=1.000/);
  active(false); visible(true);
  run("document.hidden=true; document.onvisibilitychange()");
  assert.ok(!timers.has(2500));
  visible(false);
  assert.ok(timers.has(2500));
  active(true); assert.ok(!timers.has(2500));
  visible("false"); assert.ok(!timers.has(2500));
  active(false);
  old.onmessage({lastEventId:"1:4",data:JSON.stringify({seq:4,id:4,status:"accepted",title:"Old"})});
  assert.equal(posts.length,1);
  timers.get(2500)();
  assert.ok(old.closed);
  assert.equal(intervals.size,0);
  assert.equal(get("video").src,undefined);
  assert.equal(run("shownNotice"),null);
  assert.equal(run("state"),"hidden");
  assert.ok(!timers.has(400) && !timers.has(1800));
  s.orders_seq=9; s.now.elapsed=42;
  await tick(); assert.equal(streams.length,1);
  visible(true); visible(true);
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(intervals.size,3);
  assert.equal(streams.length,2);
  assert.match(streams[1].url,/instance=1&after=9&/);
  assert.match(get("video").src,/eid=7&t=42.000/);
  old.onmessage({lastEventId:"1:10",data:JSON.stringify({seq:10,id:10,status:"accepted"})});
  old.state({data:"stale"}); old.levels({data:"stale"});
  assert.equal(posts.length,1);
  assert.equal(run("cursor"),9);
  handlers.obsExit();
  handlers.pageshow(); active(true); visible(true);
  assert.equal(intervals.size,0);
  assert.ok(streams[1].closed);
  assert.equal(get("video").src,undefined);
});

test("a background tab waits for first visibility and skips identical snapshots without losing the heartbeat",async()=>{
  let starts=0, applies=0, stream, ms=0;
  const s={instance:4,widget:"cover",now:{eid:3,playing:false,elapsed:12}};
  class EventSource {
    constructor() { stream=this; this.readyState=1; }
    addEventListener(type,cb) { this[type]=cb; }
    close() {}
  }
  const {run}=await page("widget",{},{
    EventSource, Artwork:{warm(){applies++;}}, performance:{now:()=>ms},
    async fetch() { starts++; return {ok:true,json:async()=>s}; }
  },true);
  assert.equal(starts,0);
  run("document.hidden=false; document.onvisibilitychange()");
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(starts,1);
  const push=()=>stream.state({data:JSON.stringify(s)});
  push();
  assert.equal(applies,2);
  run("lastPush=-Infinity; missed=2");
  push();
  assert.equal(applies,2);
  assert.equal(run("liveUpdates() && missed===0"),true);
  s.now.elapsed=42;
  push();
  assert.equal(applies,3);
  s.now.playing=true;
  s.now.title="Track";
  push();
  ms=600;
  assert.equal(run("audioNow()"),42.6);
  push();
  assert.equal(run("audioNow()"),42);
  assert.equal(applies,4);
});

test("a hidden browser aborts in-flight recoveries, levels and state even when fetch resolves late", async () => {
  const handlers={}, pending=[];
  let stall=false, calls=0;
  const s={instance:2,widget:"cover",orders_seq:7,now:{eid:3,session:2,playing:true,title:"Before",elapsed:2}};
  const {run,tick,timers,posts}=await page("widget",{},{
    addEventListener:(type,cb)=>handlers[type]=cb,
    async fetch(path,{signal}) {
      calls++;
      if (!stall) return {ok:true,json:async()=>s};
      return new Promise(resolve=>pending.push({path,signal,resolve}));
    }
  });
  stall=true;
  const old=Promise.all([tick(),run("levels()"),run("recoverOrders()")]);
  assert.equal(pending.length,3);
  run("document.hidden=true; document.onvisibilitychange()");
  timers.get(2500)();
  assert.ok(pending.every(p=>p.signal.aborted));
  await tick(); await run("levels()"); await run("recoverOrders()");
  assert.equal(calls,4);
  s.orders_seq=12; s.now.eid=5; stall=false;
  run("document.hidden=false; document.onvisibilitychange()");
  await new Promise(resolve=>setImmediate(resolve));
  for (const {path,resolve} of pending) resolve({ok:true,json:async()=>path.includes("orders")?
    {instance:2,events:[{seq:13,id:7,status:"accepted",title:"Stale"}]}:
    path.includes("levels")?[-10,-10,-10,-10,-10]:{instance:1,widget:"off"}});
  await old;
  assert.equal(run("eid"),5);
  assert.equal(run("cursor"),12);
  assert.equal(posts.length,0);
  assert.ok(!timers.has(33));
  handlers.pagehide();
  assert.equal(run("running"),false);
  handlers.pageshow(); await new Promise(resolve=>setImmediate(resolve));
  assert.equal(run("eid"),5);
  assert.equal(calls,6);
});

test("YouTube sign-in waits for consent, dismisses once and retries only the challenged entry", async () => {
  const state = {instance:42, rev:1, notices:[], queue:[], now:{eid:3, title:"Still playing"}};
  const data = {"/api/state":state,"/api/youtube":youtubeMethods};
  const {get, posts, tick} = await page("panel", data);
  const dialog = get("yt-login"), source = get("yt-source"), retry = get("yt-retry");
  assert.ok(!dialog.open);
  state.youtube_prompt = {id:12, eid:7, title:"Blocked <track>", alternate:"SoundCloud returned no results"};
  await tick();
  await new Promise(resolve=>setImmediate(resolve));
  assert.ok(dialog.open && retry.disabled);
  assert.equal(get("yt-song").textContent, "Blocked <track>");
  assert.equal(get("yt-alternate").textContent, "SoundCloud returned no results");
  get("yt-later").onclick();
  await tick();
  assert.ok(!dialog.open && !get("yt-notice").classList.contains("hidden"));
  get("yt-show").onclick();
  assert.ok(dialog.open);
  assert.deepEqual(posts.splice(0),[{instance:42,eid:7,prompt:12,action:"sources"}]);
  data["/api/youtube"]={ok:false,error:"Try a file"};
  source.value = "chrome"; source.onchange();
  assert.ok(!retry.disabled && !get("yt-remember").checked);
  const pending = retry.onclick();
  assert.ok(retry.disabled);
  await retry.onclick(); await pending;
  assert.deepEqual(posts,[{instance:42, eid:7, prompt:12, source:"chrome", remember:false}]);
  assert.equal(get("yt-status").textContent,"Try a file");
  assert.ok(dialog.open && !retry.disabled);
  source.value = "file"; source.onchange();
  assert.ok(!get("yt-file-help").classList.contains("hidden"));
  assert.ok(get("yt-browser-help").classList.contains("hidden"));
  data["/api/youtube"] = {ok:true,cancelled:true};
  await retry.onclick();
  assert.ok(dialog.open);
  data["/api/youtube"] = {ok:true};
  get("yt-remember").checked = true;
  await retry.onclick();
  assert.deepEqual(posts.at(-1),{instance:42,eid:7,prompt:12,source:"file",remember:true});
  assert.ok(!dialog.open);
  state.youtube_prompt = null;
  state.youtube_connected = true;
  await tick();
  assert.equal(get("yt-alternate").textContent, "");
  assert.ok(!get("yt-connected").classList.contains("hidden"));
  await get("yt-disconnect").onclick();
  assert.deepEqual(posts.at(-1),{instance:42,action:"disconnect"});
});

test("YouTube website button sends only a fixed action and never signs the player in", async () => {
  const state={instance:17,rev:1,notices:[],queue:[],paused:true,youtube_prompt:{id:5,eid:3,title:"A"}};
  const data={"/api/state":state,"/api/youtube":youtubeMethods};
  const {get,posts,tick}=await page("panel",data);
  const target={instance:17,eid:3,prompt:5}, open=get("yt-open"), source=get("yt-source");
  assert.deepEqual(posts.splice(0),[{...target,action:"sources"}]);
  assert.ok(get("yt-consent").classList.contains("hidden") && get("yt-retry").disabled);
  assert.ok(!open.disabled);
  source.value="chrome"; source.onchange();
  get("yt-remember").checked=true;
  assert.match(get("yt-method-info").textContent,/Google Chrome/);
  assert.ok(!get("yt-consent").classList.contains("hidden"));
  let release;
  data["/api/youtube"]=new Promise(resolve=>{release=resolve});
  const first=open.onclick();
  assert.ok(open.disabled);
  await open.onclick();
  release({ok:true});
  await first;
  await tick();
  assert.deepEqual(posts,[{...target,action:"open"}]);
  assert.ok(get("yt-connected").classList.contains("hidden") && get("yt-login").open);
  assert.match(get("yt-open-status").textContent,/После входа/);
  assert.ok(!open.disabled);
  data["/api/youtube"]={ok:false,error:"No default browser"};
  await open.onclick();
  assert.equal(get("yt-open-status").textContent,"No default browser");
  assert.ok(get("yt-open-status").classList.contains("err"));
  data["/api/youtube"]=new Promise(resolve=>{release=resolve});
  const old=open.onclick();
  state.youtube_prompt={id:6,eid:7,title:"B"};
  data["/api/youtube"]={ok:true,browsers:[],bundled:false};
  await tick(); release({ok:true}); await old;
  assert.equal(get("yt-open-status").textContent,"");
  assert.ok(!open.disabled && get("yt-retry").disabled);
  await open.onclick();
  assert.deepEqual(posts.at(-1),{instance:17,eid:7,prompt:6,action:"open"});
});

test("YouTube file check reports the picker separately and cancels just the active check", async () => {
  const state={instance:17,rev:1,notices:[],queue:[],paused:true,youtube_prompt:{id:7,eid:8,title:"A"}};
  const data={"/api/state":state,"/api/youtube":youtubeMethods};
  const {get,posts,tick}=await page("panel",data);
  const source=get("yt-source"), retry=get("yt-retry"), cancel=get("yt-later");
  source.value="file"; source.onchange();
  get("yt-remember").checked=true;
  let release;
  data["/api/youtube"]=new Promise(resolve=>{release=resolve});
  const first=retry.onclick();
  assert.match(get("yt-status").textContent,/окне Windows/);
  assert.ok(retry.disabled && get("yt-open").disabled);
  state.youtube_prompt.check=91;
  await tick();
  assert.match(get("yt-status").textContent,/Файл выбран/);
  assert.match(cancel.textContent,/Отменить проверку/);
  data["/api/youtube"]={ok:true,cancelled:true};
  await cancel.onclick();
  assert.deepEqual(posts.at(-1),{instance:17,eid:8,prompt:7,action:"cancel",check:91});
  state.youtube_prompt.check=null;
  release({ok:true,cancelled:true}); await first; await tick();
  assert.match(get("yt-status").textContent,/отменена/);
  assert.ok(!retry.disabled && !get("yt-remember").checked && get("yt-login").open);
  assert.equal(posts.length,3);
});

test("YouTube guest retry is explicit, clears consent and leaves a repeat challenge for skip", async () => {
  const state={instance:42,rev:1,queue:[],notices:[],now:{eid:3,title:"Playing"},youtube_prompt:{id:5,eid:7,title:"Chosen"}};
  const data={"/api/state":state,"/api/youtube":youtubeMethods};
  const {get,posts,tick}=await page("panel",data);
  const target={instance:42,eid:7,prompt:5};
  const guest=get("yt-guest"), skip=get("yt-skip"), source=get("yt-source");
  assert.deepEqual(posts.splice(0),[{...target,action:"sources"}]);
  assert.ok(!guest.disabled && !skip.disabled);
  source.value="helium";source.onchange();get("yt-remember").checked=true;
  data["/api/youtube"]={ok:false,error:"YouTube still requires sign-in"};
  const pending=guest.onclick();
  assert.ok(guest.disabled && skip.disabled && get("yt-retry").disabled);
  await Promise.all([guest.onclick(),skip.onclick(),get("yt-retry").onclick(),pending]);
  await tick();await tick();
  assert.deepEqual(posts,[{...target,action:"guest"}]);
  assert.equal(get("yt-guest-status").textContent,"YouTube still requires sign-in");
  assert.ok(!get("yt-remember").checked && get("yt-remember").disabled);
  assert.equal(source.value,"");
  assert.ok(get("yt-login").open && !skip.disabled && !guest.disabled);
  data["/api/youtube"]={ok:true};
  await skip.onclick();
  assert.deepEqual(posts.at(-1),{...target,action:"skip"});
  assert.ok(!get("yt-login").open);
});

test("a guest response cannot replace a newer challenge and missing tools still allow skip", async () => {
  const state={instance:7,rev:1,queue:[],notices:[],paused:true,youtube_prompt:{id:1,eid:2,title:"One"}};
  let release;
  const data={"/api/state":state,"/api/youtube":youtubeMethods};
  const {get,posts,tick}=await page("panel",data);
  data["/api/youtube"]=new Promise(resolve=>{release=resolve});
  const pending=get("yt-guest").onclick();
  state.youtube_prompt={id:2,eid:3,title:"Two"};
  data["/api/youtube"]={ok:true,bundled:false,browsers:[]};
  await tick();release({ok:true});await pending;
  assert.ok(get("yt-login").open && get("yt-guest").disabled && !get("yt-skip").disabled);
  assert.equal(get("yt-song").textContent,"Two");
  await get("yt-guest").onclick();
  assert.equal(posts.filter(p=>p.action==="guest").length,1);
  data["/api/youtube"]=youtubeMethods;
  await get("yt-refresh").onclick();
  data["/api/youtube"]={ok:true};
  await get("yt-guest").onclick();
  assert.deepEqual(posts.at(-1),{instance:7,eid:3,prompt:2,action:"guest"});
  assert.ok(!get("yt-login").open);
});

test("proxy help offers four static templates, never the active connection", () => {
  const html=require("node:fs").readFileSync(require("node:path").join(__dirname,"../web/panel.html"),"utf8");
  const help=html.match(/<details id="proxy-help">([\s\S]*?)<\/details>/)[1];
  const rows=[...help.matchAll(/<code class="mono" id="([^"]+)">([^<]+)<\/code>/g)];
  assert.deepEqual(rows.map(m=>m[2]), [
    "http://192.0.2.1:8080","https://192.0.2.1:8443",
    "http://user:pass@192.0.2.1:8080","https://user:pass@192.0.2.1:8443"
  ]);
  assert.deepEqual([...help.matchAll(/data-copy="([^"]+)"/g)].map(m=>m[1]),rows.map(m=>m[1]));
  assert.doesNotMatch(help,/data-copy="s-proxy"|<input|onclick=/);
});

test("proxy controls distinguish saved, checked, denied and stale results without leaking credentials", async () => {
  const state={instance:5,rev:1,queue:[],notices:[],proxy_revision:2};
  const prefs={instance:5,devices:[],music_sites:["youtube.com"],music_proxy:"https://192.0.2.1:443",proxy_auth:true,proxy_revision:2};
  const data={"/api/state":state,"/api/settings":prefs};
  const {get,posts,run}=await page("panel",data,{URL});
  await run("loadSettings()");
  const field=get("s-proxy"), eye=get("proxy-eye"), check=get("proxy-check"), status=get("proxy-state"), details=get("proxy-result");
  assert.equal(posts.length,0);
  assert.equal(status.textContent,"Сохранён");
  assert.equal(field.type,"password");
  assert.match(field.placeholder,/192\.0\.2\.1/);
  const credentials="https://user:dummy@192.0.2.1:443";
  data["/api/proxy"]={ok:true,value:credentials};
  await eye.onclick();
  assert.equal(field.type,"text");assert.equal(field.value,credentials);
  await eye.onclick();assert.equal(field.type,"password");assert.equal(field.value,"");
  assert.deepEqual(posts.splice(0),[{instance:5,revision:2,action:"reveal"}]);
  const box=get("proxy-box");
  box.open=false;
  const reveal=eye.onclick();
  box.ontoggle();
  await reveal;
  assert.equal(field.type,"password");
  assert.equal(field.value,"");
  assert.equal(posts.pop().action,"reveal");
  data["/api/proxy"]={ok:true,status:"connected",ms:152,checked_at:1734778923};
  const first=check.onclick();
  assert.ok(check.disabled);
  await check.onclick();await first;
  assert.match(status.textContent,/^Сайт проверен · /);
  box.ontoggle();
  assert.match(status.textContent,/^Сайт проверен · /);
  assert.match(details.textContent,/152/);
  assert.deepEqual(posts.splice(0),[{instance:5,revision:2,action:"check"}]);
  for (const [failure,expected] of [["auth",/407/],["dns",/DNS/],["timeout",/8/],["proxy_tls",/TLS/],["site_tls",/сертификат/],["connection",/порт/],["tunnel",/соединение/],["unexpected",/204/],["private-dummy",/не завершена/]]) {
    data["/api/proxy"]={ok:true,status:failure,error:credentials,ms:100,checked_at:1734778923};
    await check.onclick();
    assert.equal(status.textContent,"Ошибка");
    assert.match(details.textContent,expected);
    assert.doesNotMatch(details.textContent,/dummy|user:/);
  }
  let finish;
  data["/api/proxy"]=new Promise(r=>finish=r);
  const pending=check.onclick();
  field.value="https://new:dummy@192.0.2.2:443";field.oninput();
  assert.equal(status.textContent,"Сохраняю…");
  finish({ok:true,status:"connected",ms:12,checked_at:1734778923});await pending;
  assert.doesNotMatch(status.textContent,/Сайт проверен/);
  data["/api/settings"]={ok:true,music_proxy:"https://192.0.2.2:443",proxy_auth:true,proxy_revision:3};
  await run("flushEdits()");
  assert.equal(status.textContent,"Сохранён");
  assert.equal(posts.at(-1).music_proxy,"https://new:dummy@192.0.2.2:443");
  assert.equal(field.value,"");
  data["/api/settings"]={ok:true,music_proxy:"",proxy_auth:false,proxy_revision:4};
  await get("proxy-clear").onclick();
  assert.equal(posts.at(-1).music_proxy,"");
  assert.equal(status.textContent,"Без прокси");
  assert.ok(check.disabled);
  field.value="http://user:dummy@192.0.2.1:8080";field.oninput();
  assert.equal(get("proxy-basic").classList.contains("hidden"),false);
  await run("discardEdits()");
  assert.equal(field.value,"");
  assert.equal(field.type,"password");
});

test("proxy navigation, panel reload and Luma restart show the last check without rechecking",async()=>{
  const state={instance:5,rev:1,queue:[],notices:[],proxy_revision:2};
  const prefs={instance:5,devices:[],music_sites:[],music_proxy:"http://127.0.0.1:8080",proxy_auth:true,proxy_revision:2};
  const data={"/api/state":state,"/api/settings":prefs};
  const {get,posts,run,tick}=await page("panel",data,{URL});
  const settle=()=>new Promise(resolve=>setImmediate(resolve));
  const open=async()=>{run('go("set")');await settle();};
  const title=()=>get("proxy-state").textContent;
  const details=()=>get("proxy-result").textContent;
  const field=get("s-proxy");
  await open();
  for(const [status,label,detail] of [["connected",/^Сайт проверен/,/151 мс/],["auth",/^Ошибка/,/407/]]) {
    prefs.proxy_check={status,ms:151,checked_at:1734778923};
    data["/api/proxy"]={ok:true,...prefs.proxy_check};
    await get("proxy-check").onclick();
    const before=[title(),details()];
    data["/api/proxy"]={ok:true,value:"http://user:dummy@127.0.0.1:8080"};
    await get("proxy-eye").onclick();
    assert.equal(field.type,"text");
    run('go("now")');
    assert.equal(field.type,"password");
    assert.equal(field.value,"");
    await open();
    assert.deepEqual([title(),details()],before);
    assert.match(title(),label);
    assert.match(details(),/Последняя проверка.*2024.*\d\d:\d\d/);
    assert.match(details(),detail);
    const reloaded=await page("panel",data,{URL});
    await reloaded.run("loadSettings()");
    assert.equal(reloaded.get("proxy-result").textContent,before[1]);
    assert.deepEqual(reloaded.posts,[]);
  }
  assert.deepEqual(posts.map(p=>p.action),["check","reveal","check","reveal"]);
  data["/api/state"]={...state,instance:6,proxy_revision:0};
  Object.assign(prefs,{instance:6,proxy_revision:0});
  await tick();await settle();
  assert.match(details(),/407/);
  prefs.proxy_check=null;
  prefs.proxy_revision=1;
  data["/api/state"]={...data["/api/state"],proxy_revision:1};
  await tick();await settle();
  assert.equal(title(),"Сохранён");
  assert.doesNotMatch(details(),/407|Последняя проверка/);
  assert.equal(field.value,"");
  assert.equal(posts.length,4);
});

test("the test page can succeed while the YouTube audio server stalls on this proxy",async()=>{
  const state={instance:5,rev:1,queue:[],notices:[],proxy_revision:2};
  const check={status:"connected",ms:152,checked_at:1734778923};
  const prefs={instance:5,devices:[],music_sites:[],music_proxy:"http://127.0.0.1:8080",proxy_auth:true,proxy_revision:2,proxy_check:check};
  const data={"/api/state":state,"/api/settings":prefs,"/api/proxy":{ok:true,...check}};
  const {get,posts,run,tick}=await page("panel",data,{URL});
  const label=()=>get("proxy-state").textContent;
  const audio=get("proxy-audio");
  run('go("set")');await new Promise(resolve=>setImmediate(resolve));
  assert.match(label(),/^Сайт проверен/);
  assert.match(get("proxy-result").textContent,/152 мс.*аудиосерверы/);
  assert.ok(audio.classList.contains("hidden"));
  data["/api/state"]={...state,rev:2,proxy_audio_error:"Ошибка TLS с googlevideo.com."};
  await tick();
  assert.equal(get("proxy-box").dataset.state,"audio");
  assert.match(label(),/YouTube/);
  assert.match(audio.textContent,/TLS.*поставщика прокси/);
  assert.equal(posts.length,0);
  await get("proxy-check").onclick();
  assert.match(label(),/YouTube/);
  assert.match(get("proxy-result").textContent,/152 мс/);
  assert.deepEqual(posts,[{instance:5,revision:2,action:"check"}]);
  data["/api/state"]={...state,rev:3};
  await tick();
  assert.match(label(),/^Сайт проверен/);
  assert.equal(audio.textContent,"");
  data["/api/state"]={...state,rev:4,proxy_audio_error:"Совпадающий маршрут"};
  await tick();
  assert.match(audio.textContent,/Совпадающий/);
  const field=get("s-proxy");
  field.value="http://127.0.0.1:8888";field.oninput();
  assert.equal(audio.textContent,"");
  assert.equal(posts.length,1);
});

test("late proxy replies cannot overwrite a newer check, a new credential or a restarted player",async()=>{
  const state={instance:5,rev:1,queue:[],notices:[],proxy_revision:2};
  const prefs={instance:5,devices:[],music_sites:[],music_proxy:"http://127.0.0.1:8080",proxy_auth:true,proxy_revision:2};
  const data={"/api/state":state,"/api/settings":prefs};
  const {get,posts,run,tick}=await page("panel",data,{URL});
  const settle=()=>new Promise(resolve=>setImmediate(resolve));
  run('go("set")');await settle();
  const status=get("proxy-state"), details=get("proxy-result");
  const success={ok:true,status:"connected",ms:123,checked_at:1734778923};
  let finish,read;
  data["/api/proxy"]=new Promise(r=>finish=r);
  const check=get("proxy-check").onclick();
  run('go("now")');
  data["/api/settings"]=new Promise(r=>read=r);
  run('go("set")');
  finish(success);await check;
  read({...prefs,proxy_check:{status:"auth",ms:5,checked_at:1734778900}});await settle();
  assert.match(details.textContent,/123 мс/);
  data["/api/proxy"]=new Promise(r=>finish=r);
  const reveal=get("proxy-eye").onclick();
  run('go("now")');
  finish({ok:true,value:"http://demo:dummy@127.0.0.1:8080"});await reveal;
  assert.equal(get("s-proxy").type,"password");
  assert.equal(get("s-proxy").value,"");
  data["/api/settings"]={...prefs,proxy_check:success};
  run('go("set")');await settle();
  data["/api/proxy"]=new Promise(r=>finish=r);
  const pending=get("proxy-check").onclick();
  data["/api/settings"]={...prefs,instance:6};
  data["/api/state"]={...state,instance:6};
  await tick();await settle();
  finish(success);await pending;
  assert.equal(status.textContent,"Сохранён");
  assert.doesNotMatch(details.textContent,/123 мс/);
  data["/api/settings"]=new Promise(r=>read=r);
  const delayed=run("loadSettings()");
  data["/api/state"]={...data["/api/state"],proxy_revision:3};
  await tick();
  data["/api/settings"]={...prefs,instance:6,proxy_revision:3};
  read({...prefs,instance:6,proxy_check:success});await delayed;
  assert.equal(status.textContent,"Сохранён");
  assert.equal(run("settingsInstance"),6);
  assert.deepEqual(posts.map(p=>p.action),["check","reveal","check"]);
});

test("proxy validation never checks a partially entered address or a failed save",async()=>{
  const state={instance:5,rev:1,queue:[],notices:[]};
  const data={"/api/state":state,"/api/settings":{instance:5,devices:[],music_sites:[],music_proxy:"",proxy_revision:0}};
  const {get,posts,run}=await page("panel",data,{URL});
  await run("loadSettings()");
  const field=get("s-proxy"),check=get("proxy-check");
  for (const invalid of ["https://invalid","https://127.0.0.1:0","https://user@192.0.2.1:443","https://192.0.2.1:443/?extra","http://host:5000/path","socks://127.0.0.1:443"]){
    field.value=invalid;field.oninput();
    assert.ok(check.disabled);
    await check.onclick();
    await run("flushEdits()");
  }
  assert.equal(posts.length,0);
  data["/api/settings"]={ok:false,error:"Save failed"};
  field.value="http://127.0.0.1:8080";field.oninput();
  await check.onclick();
  assert.equal(posts.length,1);
  assert.equal(get("proxy-state").textContent,"Ошибка");
  assert.ok(check.disabled);
});

test("a stale YouTube login response cannot close a new prompt", async () => {
  const state = {instance:7,rev:1,queue:[],notices:[],paused:true,youtube_prompt:{id:1,eid:2,title:"One"}};
  let release;
  const data = {"/api/state":state,"/api/youtube":youtubeMethods};
  const {get,tick} = await page("panel",data);
  data["/api/youtube"]=new Promise(resolve=>{release=resolve});
  get("yt-source").value="firefox";
  get("yt-source").onchange();
  const pending=get("yt-retry").onclick();
  state.youtube_prompt={id:2,eid:3,title:"Two"};
  await tick();
  release({ok:true});
  await pending;
  assert.ok(get("yt-login").open && get("yt-retry").disabled);
  assert.equal(get("yt-song").textContent,"Two");
  state.youtube_prompt=null;
  await tick();
  assert.ok(!get("yt-login").open && get("yt-notice").classList.contains("hidden"));
});

const youtubeMethods = {ok:true, bundled:true, browsers:[
  {id:"chrome",label:"Google Chrome",chromium:true},
  {id:"firefox",label:"Firefox",chromium:false},
  {id:"helium",label:"Helium",compatible:true,chromium:true},
  {id:"yandex",label:"Яндекс Браузер",compatible:true,chromium:true},
  {id:"zen",label:"Zen Browser",compatible:true,chromium:false}
],video:"https://www.youtube.com/watch?v=abcdefghijk"};

test("YouTube only lists detected methods and sends a browser id after consent", async () => {
  const state={instance:7,rev:1,queue:[],notices:[],paused:true,youtube_prompt:{id:1,eid:2,title:"One"}};
  const data={"/api/state":state,"/api/youtube":youtubeMethods};
  const {get,posts,tick}=await page("panel",data);
  const source=get("yt-source"), retry=get("yt-retry");
  const list=()=>source.children.map(item=>item.value);
  const request={instance:7,eid:2,prompt:1};
  assert.deepEqual(posts,[{...request,action:"sources"}]);
  assert.deepEqual(list(),["","chrome","firefox","helium","yandex","zen","file"]);
  assert.equal(get("yt-site").href,youtubeMethods.video);
  assert.ok(!get("yt-site").classList.contains("hidden"));
  assert.ok(retry.disabled);
  await tick();
  assert.equal(posts.length,1);
  data["/api/youtube"]={ok:false,error:"Windows protects this session"};
  for(const name of ["helium","yandex","zen"]){
    source.value=name; source.onchange();
    assert.equal(get("yt-remember").checked,false);
    assert.ok(!retry.disabled && !get("yt-browser-help").classList.contains("hidden"));
    assert.equal(get("yt-compat").textContent.includes("Windows"),name!=="zen");
    assert.ok(get("yt-method-info").textContent.includes("профиль"));
    get("yt-remember").checked=true;
    await retry.onclick();
    assert.deepEqual(posts.at(-1),{...request,source:name,remember:true});
    assert.equal(get("yt-status").textContent,"Windows protects this session");
  }
  source.value="chrome:Other";source.onchange();await retry.onclick();
  assert.equal(posts.length,4);
  data["/api/youtube"]={ok:true,browsers:[],bundled:true,video:"https://example.test/other"};
  await get("yt-refresh").onclick();
  assert.deepEqual(list(),["","file"]);
  assert.equal(get("yt-site").href,"https://www.youtube.com/");
  assert.ok(get("yt-site").classList.contains("hidden"));
  assert.ok(retry.disabled && !get("yt-remember").checked);
  source.value="file"; source.onchange();
  assert.match(get("yt-method-info").textContent,/cookies\.txt/);
  data["/api/youtube"]={ok:true,browsers:[],bundled:false};
  await get("yt-refresh").onclick();
  assert.deepEqual(list(),[""]);
  assert.ok(source.disabled && retry.disabled);
  assert.match(get("yt-method-info").textContent,/yt-dlp/);
});

test("late YouTube browser discovery cannot restore an older source or video", async () => {
  const state={instance:72,rev:1,queue:[],notices:[],paused:true,youtube_prompt:{id:1,eid:2,title:"First"}};
  let release;
  const data={"/api/state":state,"/api/youtube":new Promise(resolve=>{release=resolve})};
  const {get,tick}=await page("panel",data);
  assert.ok(get("yt-source").disabled);
  state.youtube_prompt={id:3,eid:4,title:"Second"};
  data["/api/youtube"]={ok:true,bundled:true,browsers:[]};
  await tick();
  release(youtubeMethods);
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(get("yt-song").textContent,"Second");
  assert.deepEqual(get("yt-source").children.map(item=>item.value),["","file"]);
  assert.equal(get("yt-site").href,"https://www.youtube.com/");
  assert.ok(get("yt-retry").disabled);
});

test("widget tolerates transient failures, closes the clip and recovers reused IDs", async () => {
  const state = {instance: 1, widget: "clip", expand: 8,
    now: {eid: 1, session: 1, playing: true, elapsed: 0, clip: true, title: "A", artist: "A"}};
  const data = {"/api/state": state};
  const {get, timers, tick} = await page("widget", data);
  const island = get("island");
  assert.equal(island.dataset.state, "clip");
  assert.ok(get("video").src);
  delete data["/api/state"];
  await tick(); await tick();
  assert.equal(island.dataset.state, "clip");
  await tick();
  assert.equal(island.dataset.state, "pill");
  assert.equal(get("video").src, undefined);
  timers.get(380)();
  assert.equal(island.dataset.state, "hidden");
  data["/api/state"] = state;
  state.now.artist = "B";
  await tick();
  assert.equal(get("sub").textContent, "B");
  state.instance++;
  state.now.artist = "C";
  await tick();
  assert.equal(get("sub").textContent, "C");
});

test("playlist Jam uses the clicked recording across reorders without playing it", async () => {
  const tracks = ["A","B","C"].map(url => ({url,title:url}));
  const data = {
    "/api/state": {instance:7,rev:1,notices:[],queue:[],now:{eid:3,title:"Other"}},
    "/api/library": {rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"test",tracks}]},
    "/api/cmd": {ok:true}
  };
  const {get, posts, run} = await page("panel",data);
  await run("openPlaylist('p')");
  const list = get("pl-tracks"), selected = list.children[1];
  selected.children[1].onclick();
  const start = get("menu-items").lastChild;
  assert.equal(start.lastChild,"Начать джем");
  list.append(selected);
  const pending = start.onclick();
  await start.onclick();
  await pending;
  assert.deepEqual(posts,[{cmd:"pl_jam",instance:7,id:"p",url:"B",row_id:null}]);
  assert.match(get("toasts").lastChild.textContent,/джем.*B/);
});

async function batchPanel(reply,stored=new Map()) {
  const calls=[];
  const state={instance:11,rev:1,queue:[],notices:[],now:{eid:3,title:"Playing"}};
  const fixture=await page("panel",{},{
    crypto:{randomUUID:()=>"test-job"},
    localStorage:{getItem:k=>stored.get(k),setItem:(k,v)=>stored.set(k,v)},
    async fetch(path,options) {
      if (path==="/api/state") return {ok:true,json:async()=>state};
      if (path!=="/api/cmd") throw Error("offline");
      const body=JSON.parse(options.body);
      calls.push(body);
      return {ok:true,json:async()=>reply(body)};
    }
  });
  fixture.run("go('downloads')");
  const {get}=fixture;
  const allow=()=>{get("dl-consent").checked=true;get("dl-consent").onchange();};
  const enter=value=>{get("dl-input").value=value;get("dl-input").oninput();};
  return {...fixture,calls,allow,enter};
}

test("batch queue verifies titles sequentially, skips aliases and errors, and restores only unfinished work",async()=>{
  const stored=new Map();
  let release,attempt=0;
  const reply=({cmd,query,ticket})=>{
    if(cmd==="download_folder")return {ok:true,folder:"grant",path:"D:/Music"};
    if(cmd==="download_save") return {ok:true,path:ticket+".mp4",height:480};
    if(query==="Bad" && !attempt++)return {ok:false,error:"No video"};
    if(query==="Ambiguous")return {ok:true,skipped:true,reason:"Choose a recording"};
    const result={ok:true,url:query==="Other"?"page2":"page1",title:"Found",artist:"Group",ticket:query};
    return query==="Group — One, Two-Three"?new Promise(resolve=>{release=()=>resolve(result);}):result;
  };
  const {get,run,calls,allow,enter}=await batchPanel(reply,stored);
  const start=get("dl-start"), list=get("dl-list");
  enter("  Group — One, Two-Three\r\n ;Bad; bad \n Alias; Ambiguous; Other\n");
  await start.onclick();
  assert.ok(start.disabled&&!get("dl-consent").checked);
  assert.equal(calls.length,0);
  await get("dl-folder").onclick();
  assert.equal(get("dl-path").textContent,"D:/Music");
  get("dl-format").value="mp4";get("dl-format").onchange();
  assert.ok(!get("dl-quality").classList.contains("hidden"));
  get("dl-quality").firstChild.value="720";
  allow();
  const pending=start.onclick();
  await start.onclick();
  assert.equal(calls.length,2);
  assert.equal(list.children.length,5);
  assert.equal(list.firstChild.firstChild.firstChild.textContent,"Проверяется");
  run("go('now')");
  release();await pending;
  assert.deepEqual(calls.slice(1).map(c=>c.query||c.ticket),["Group — One, Two-Three","Group — One, Two-Three","Bad","Alias","Ambiguous","Other","Other"]);
  assert.ok(calls.slice(1).every(c=>c.permitted&&c.quality===720&&c.format==="mp4"));
  assert.ok(calls.filter(c=>c.ticket).every(c=>c.folder==="grant"&&!c.path));
  assert.match(list.firstChild.firstChild.lastChild.textContent,/480p/);
  assert.equal(list.children[1].firstChild.firstChild.textContent,"Ошибка");
  assert.equal(list.children[2].firstChild.lastChild.textContent,"Повтор ссылки");
  assert.equal(list.children[3].firstChild.firstChild.textContent,"Пропущено");
  assert.equal(get("dl-progress").value,5);
  const next=await batchPanel(reply,stored);
  assert.equal(next.calls.length,0);
  assert.equal(next.get("dl-consent").checked,false);
  assert.equal(next.get("dl-start").disabled,true);
  assert.equal(next.get("dl-list").firstChild.firstChild.firstChild.textContent,"Готово");
  next.allow();
  await next.get("dl-start").onclick();
  assert.equal(next.calls.length,0);
  assert.equal(next.get("dl-path").textContent,"Выберите прежнюю папку");
  await next.get("dl-folder").onclick();
  await next.get("dl-start").onclick();
  assert.deepEqual(next.calls.slice(1).map(c=>c.query),["Bad","Ambiguous"]);
  next.enter("New");
  assert.equal(next.get("dl-consent").checked,false);
});

test("a failed download cannot permanently block its alias after editing or reloading",async()=>{
  const stored=new Map();
  const reply=({cmd,query,ticket})=>cmd==="download_check" ?
    {ok:true,url:"same-page",ticket:query} :
    ticket==="One" ? {ok:false,error:"offline"} : {ok:true,path:"alias.mp3"};
  const first=await batchPanel(reply,stored);
  first.enter("One;Alias");
  first.allow();
  await first.get("dl-start").onclick();
  assert.deepEqual(first.calls.filter(c=>c.cmd==="download_save").map(c=>c.ticket),["One"]);
  first.enter("Alias");
  first.allow();
  assert.equal(first.get("dl-start").disabled,false);
  const next=await batchPanel(reply,stored);
  next.allow();
  assert.equal(next.get("dl-start").disabled,false);
  await next.get("dl-start").onclick();
  assert.deepEqual(next.calls.map(c=>c.query||c.ticket),["Alias","Alias"]);
  assert.equal(next.get("dl-list").firstChild.firstChild.firstChild.textContent,"Готово");
});

test("releasing an alias retains explicit consent to restart a partial save",async()=>{
  const p=await batchPanel(({cmd,query,ticket,restart})=>cmd==="download_check" ?
    {ok:true,url:"same-page",ticket:query} :
    ticket==="One" && !restart ? {ok:false,restart:true} : {ok:true,path:"song.mp3"});
  p.enter("One;Alias");
  p.allow();
  await p.get("dl-start").onclick();
  await p.get("dl-start").onclick();
  const first=p.get("dl-list").firstChild.lastChild;
  await first.onclick();
  assert.ok(first.classList.contains("hidden"));
  p.enter("One");
  p.allow();
  assert.ok(p.get("dl-start").disabled);
  assert.ok(!first.classList.contains("hidden"));
  await first.onclick();
  assert.equal(p.calls.at(-1).restart,true);
});

test("parallel jobs obey the server limit, pause independently and resume their original selections",async()=>{
  const stored=new Map(),saving=new Map();
  const fixture=await batchPanel(({cmd,job,query})=>{
    if(cmd==="download_check")return {ok:true,ticket:query,url:"source/"+query,limit:2};
    if(cmd==="download_cancel"){saving.get(job)?.({ok:true,cancelled:true});return {ok:true};}
    return new Promise(resolve=>saving.set(job,resolve));
  },stored);
  fixture.enter("One;Two;Three");fixture.allow();
  const pending=fixture.get("dl-start").onclick();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(saving.size,2);
  assert.ok(!fixture.calls.some(c=>c.query==="Three"));
  await fixture.get("dl-pause").onclick();
  await pending;
  assert.equal(fixture.calls.filter(c=>c.cmd==="download_cancel").length,2);
  assert.ok(fixture.get("dl-list").children.every(r=>r.firstChild.firstChild.textContent==="На паузе"));
  const next=await batchPanel(({cmd,query})=>cmd==="download_check"?
    {ok:true,url:"source/"+query,ticket:query,limit:2}:{ok:true,path:"done.mp3"},stored);
  assert.equal(next.calls.length,0);
  next.allow();await next.get("dl-start").onclick();
  assert.deepEqual(next.calls.filter(c=>c.query).map(c=>c.selected),["source/One","source/Two",undefined]);
  assert.equal(next.get("dl-progress").value,3);
});

test("uncertain sources and restarts require a click, HTTP 429 pauses later rows",async()=>{
  const {calls,get,enter,allow}=await batchPanel(({query,selected,restart,cmd})=>{
    if(query==="Wait")return {ok:false,rateLimited:true,limit:1,error:"429"};
    if(cmd==="download_save")return restart?{ok:true,path:"done.mp3"}:{ok:false,restart:true,error:"Range unavailable"};
    if(selected)return {ok:true,ticket:"checked",url:selected};
    return {ok:true,skipped:true,choices:[{title:"Version A",url:"a"},{title:"Version B",url:"b"}]};
  });
  enter("Pick;Wait;Later");allow();
  await get("dl-start").onclick();
  assert.deepEqual(calls.map(c=>c.query),["Pick","Wait"]);
  const row=get("dl-list").firstChild;
  await row.firstChild.children[3].children[1].onclick();
  assert.equal(calls.at(-2).selected,"b");
  assert.equal(calls.at(-1).restart,false);
  assert.equal(row.lastChild.textContent,"Начать заново");
  await row.lastChild.onclick();
  assert.equal(calls.at(-1).restart,true);
  assert.equal(row.firstChild.firstChild.textContent,"Готово");
});

test("temporary lookup failures back off, cancellation stops retries and permanent errors let the next song start",async()=>{
  let count=0;
  const {calls,get,allow,enter,timers}=await batchPanel(({cmd,query})=>{
    if(cmd==="download_save")return {ok:true,path:"one.mp3"};
    if(cmd==="download_cancel")return {ok:true,cancelled:true};
    if(query==="Missing")return {ok:false,error:"Gone"};
    if(query==="One" && count++>0)return {ok:true,ticket:"verified",url:"recording"};
    return {ok:false,retryable:true,error:"network"};
  });
  const flush=()=>new Promise(resolve=>setImmediate(resolve));
  enter("One; Missing; Slow; Cancel; Later");allow();
  const pending=get("dl-start").onclick();
  await flush();timers.get(2000)();await flush();
  assert.deepEqual(calls.map(c=>c.query||c.cmd),["One","One","download_save","Missing","Slow"]);
  timers.get(2000)();await flush();timers.get(4000)();await flush();
  assert.equal(calls.filter(c=>c.query==="Slow").length,3);
  assert.equal(calls.at(-1).query,"Cancel");
  await get("dl-cancel").onclick();await pending;
  assert.equal(calls.at(-1).cmd,"download_cancel");
  assert.equal(calls.filter(c=>c.query==="Cancel").length,1);
  assert.ok(calls.every(c=>!("quality" in c)&&c.query!=="Later"));
  await get("dl-list").children[1].lastChild.onclick();
  assert.equal(calls.at(-1).query,"Missing");
  assert.equal(calls.filter(c=>c.cmd==="download_save").length,1);
});

test("downloads require permission, bind to the visible entry and cancel only their own job", async () => {
  const state = {instance:7,rev:1,notices:[],queue:[],now:{eid:3,title:"One"}};
  const data = {"/api/state":state};
  const {get, posts, tick} = await page("panel",data,{crypto:{randomUUID:()=>"job-1"}});
  const download = get("b-download"), items = get("menu-items");
  function choose() {
    download.onclick();
    const [title,,label,audio,video] = items.children;
    assert.equal(title.textContent,state.now.title);
    assert.ok(audio.disabled && video.disabled);
    label.firstChild.checked = true;
    label.firstChild.onchange();
    assert.ok(!audio.disabled && !video.disabled);
    return {audio,video};
  }
  const stale = choose();
  state.now = {eid:4,title:"Two"}; await tick();
  await stale.audio.onclick();
  assert.equal(posts.length,0);
  assert.match(get("toasts").lastChild.textContent,/сменился/);
  let finish;
  data["/api/cmd"] = new Promise(resolve => {finish=resolve;});
  const {video} = choose();
  video.onclick();
  assert.equal(items.children[1].value,"max");
  items.children[1].value="720";
  const pending = items.lastChild.onclick();
  await items.lastChild.onclick();
  assert.deepEqual(posts,[{cmd:"download",instance:7,eid:4,job:"job-1",format:"mp4",quality:720,permitted:true}]);
  state.now = null; await tick();
  assert.ok(!download.disabled);
  data["/api/cmd"] = {ok:true,cancelled:true};
  await download.onclick();
  assert.deepEqual(posts[1],{cmd:"download_cancel",instance:7,job:"job-1"});
  finish({ok:true,cancelled:true}); await pending;
  assert.match(get("toasts").lastChild.textContent,/отменена/);
  assert.ok(download.disabled);
  state.now = {eid:6,title:"Three"}; await tick();
  data["/api/cmd"] = {ok:false,error:"No video"};
  choose().video.onclick();
  await items.lastChild.onclick();
  assert.equal(posts.at(-1).quality,"max");
  assert.equal(get("toasts").lastChild.textContent,"No video");
  data["/api/cmd"] = {ok:true,path:"Downloads/test.mp3"};
  await choose().audio.onclick();
  assert.equal(posts.at(-1).format,"mp3");
  assert.ok(!("quality" in posts.at(-1)));
  assert.match(get("toasts").lastChild.textContent,/Downloads\/test.mp3/);
});

test("reorder and play use the same track even before the list refreshes", async () => {
  const tracks = ["A","B","C"].map(url => ({url, title: url}));
  const data = {
    "/api/state": {instance: 1, rev: 1, notices: [], queue: []},
    "/api/library": {rev: 1, active: "p", blacklist: [], lists: [{id: "p", name: "test", tracks}]},
    "/api/cmd": {ok: true}
  };
  const {get, posts, run} = await page("panel", data);
  await run("openPlaylist('p')");
  const list = get("pl-tracks"), a = list.children[0];
  list.onpointerdown({button: 0, clientY: 0, target: a});
  list.onpointermove({clientY: 100});
  list.onpointerup({type: "pointerup"});
  assert.equal(list.children[2], a);
  await a.firstChild.onclick();
  assert.deepEqual(posts[0], {cmd: "pl_move", instance: 1, id: "p", target: "C", after: true, url: "A"});
  assert.equal(posts[1].cmd, "pl_play");
  assert.equal(posts[1].url, "A");
});

test("repeated imported recordings keep independent controls as earlier slots arrive", async () => {
  const first={url:"https://example.test/a",title:"A",row_id:"first"};
  const second={...first,row_id:"second"};
  const tracks=[first,second];
  const state={instance:4,rev:1,notices:[],queue:[],active:"p",upcoming:[first,second],
    now:{kind:"playlist",playlist_id:"p",eid:8,playing:true,...second}};
  const library={rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Set",tracks}]};
  const {get,posts,run}=await page("panel",{"/api/state":state,"/api/library":library,"/api/cmd":{ok:true}});
  await run("openPlaylist('p')");
  const list=get("pl-tracks"),a=list.firstChild,b=list.lastChild;
  const shortcut=get("shortcuts").firstChild,tile=get("pl-chips").firstChild;
  assert.ok(!a.classList.contains("cur"));
  assert.ok(b.classList.contains("cur"));
  await a.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"pl_play",instance:4,id:"p",url:first.url,row_id:"first"});
  await b.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"pause",instance:4,eid:8});
  const replace=list.replaceChildren;
  list.replaceChildren=()=>assert.fail("a late match must not detach the focused row");
  tracks.splice(1,0,{url:"https://example.test/b",title:"B",row_id:"late"});
  library.rev++;
  await run("loadLibrary()");
  assert.equal(list.firstChild,a);
  assert.equal(list.lastChild,b);
  assert.equal(list.children.length,3);
  assert.equal(get("shortcuts").firstChild,shortcut);
  assert.equal(get("pl-chips").firstChild,tile);
  assert.match(tile.lastChild.textContent,/3/);
  tracks[1]={...tracks[1],duration:123};
  library.rev++;
  await run("loadLibrary()");
  assert.equal(list.lastChild,b);
  assert.equal(list.children[1].children[3].textContent,"2:03");
  list.replaceChildren=replace;
  await run('moveRow($("pl-tracks"),$("pl-tracks").lastChild,$("pl-tracks").firstChild,false)');
  assert.deepEqual(posts.at(-1),{cmd:"pl_move",instance:4,id:"p",url:first.url,
    target:first.url,row_id:"second",target_row:"first",after:false});
  await get("pl-listen").onclick();
  assert.deepEqual(posts.at(-1),{cmd:"pl_play",instance:4,id:"p",url:first.url,row_id:"first"});
});

test("playlist covers pause and resume only the current playlist entry", async () => {
  const song = {url:"https://example.test/a", title:"A"};
  const other = {url:"https://example.test/b", title:"B"};
  const lists = ["a","b"].map(id => ({id, name:"Mix", tracks:[song,other], smart_mix:true}));
  const state = {instance:5, rev:7, notices:[], queue:[], active:"a", upcoming:[song],
    now:{kind:"playlist", playlist_id:"a", eid:9, playing:true, elapsed:43, ...song}};
  const {get, posts, run, tick} = await page("panel", {"/api/state":state,
    "/api/library":{instance:5, rev:7, active:"a", lists, blacklist:[]}, "/api/cmd":{ok:true}});
  await run("openPlaylist('a')");
  const row = get("pl-tracks").firstChild, cover = row.firstChild;
  assert.ok(row.classList.contains("cur"));
  assert.equal(cover.title,"Пауза");
  assert.equal(cover.lastChild.firstChild.firstChild.href,"#i-pause");
  await cover.onclick();
  state.paused = true;
  await tick();
  assert.equal(cover.title,"Продолжить");
  assert.equal(cover.lastChild.firstChild.firstChild.href,"#i-play");
  await cover.onclick();
  await get("upcoming").firstChild.firstChild.onclick();
  assert.deepEqual(posts, Array(3).fill({cmd:"pause",instance:5,eid:9}));
  await get("pl-tracks").lastChild.firstChild.onclick();
  assert.deepEqual(posts.at(-1), {cmd:"pl_play",instance:5,id:"a",url:other.url,row_id:null});
  // The same recording can also belong to a different playlist or a viewer.
  state.paused = false;
  state.now = {...state.now,playlist_id:"b",eid:10};
  await tick();
  assert.ok(!row.classList.contains("cur"));
  assert.equal(cover.title,"Включить сейчас");
  await cover.onclick();
  assert.deepEqual(posts.at(-1), {cmd:"pl_play",instance:5,id:"a",url:song.url,row_id:null});
  state.now = {kind:"order",eid:11,...song};
  await tick();
  await cover.onclick();
  assert.deepEqual(posts.at(-1), {cmd:"pl_play",instance:5,id:"a",url:song.url,row_id:null});
  state.now = {kind:"playlist",playlist_id:"a",eid:12,...song};
  await tick();
  await cover.onclick();
  assert.deepEqual(posts.at(-1), {cmd:"pause",instance:5,eid:12});
});

test("dragging across two neighbors does not measure or animate a thousand songs", async () => {
  const tracks=Array.from({length:1000},(_,i)=>({url:String(i),title:String(i)}));
  const data={"/api/state":{instance:1,rev:1,notices:[],queue:[]},
    "/api/library":{rev:1,active:"x",blacklist:[],lists:[{id:"x",name:"Live",tracks}]}};
  const {get,run}=await page("panel",data,{matchMedia:()=>({matches:false})});
  await run("openPlaylist('x')");
  const list=get("pl-tracks");
  let reads=0;
  list.children.forEach((row,i)=>{
    row.getBoundingClientRect=()=>{
      reads++;
      const top=(i-498)*64;
      return {top,bottom:top+64,height:64,left:0,width:400};
    };
  });
  list.onpointerdown({button:0,clientY:160,target:list.children[500]});
  list.onpointermove({clientY:288});
  assert.ok(reads<=5);
  assert.deepEqual(list.children.filter(r=>r.style.transform).map(r=>r.dataset.url),["501","502"]);
  list.onpointercancel({});
  assert.equal(list.children.filter(r=>r.style.transform).length,0);
});

test("panel preserves write errors, retries explicitly and never reports a failed reward as saved", async () => {
  const state = {rev: 0, notices: [], queue: [], library_error: "Ошибка записи", library_retry: true};
  const data = {"/api/state": state, "/api/cmd": {ok: false, error: state.library_error}};
  const {get, posts, tick, run} = await page("panel", data);
  assert.equal(get("library-error").textContent, state.library_error);
  await get("library-retry").onclick();
  assert.equal(posts[0].cmd, "pl_save");
  assert.equal(get("toasts").lastChild.textContent, state.library_error);
  state.library_retry = false;
  await tick();
  assert.ok(get("library-retry").classList.contains("hidden"));
  state.library_error = null;
  await tick();
  assert.ok(get("library-warning").classList.contains("hidden"));
  delete data["/api/cmd"];
  await get("tw-save").onclick();
  assert.equal(get("toasts").lastChild.textContent, "Плеер не отвечает");
  assert.match(run("STATUS.pending"), /Twitch/);
  assert.equal(run("STATUS.fulfilled"), "Выполнено в Twitch");
  state.history_blocked = true;
  await tick();
  assert.match(get("history-warning").textContent, /приостановлено/);
  state.history_blocked = false; state.history_dirty = true;
  await tick();
  assert.match(get("history-warning").textContent, /повторит запись/);
  state.history_dirty = false;
  await tick();
  assert.ok(get("history-warning").classList.contains("hidden"));
  assert.equal(run("trackUrl('youtu.be/abcd')"), "https://youtu.be/abcd");
});

test("queue moves keep the drop target across a concurrent play and reconnects do not prompt for login", async () => {
  const state = {instance: 3, rev:0, notices:[], queue:[1,2,3,4].map(eid=>({eid,title:String(eid)})),
    twitch:{client_id:true,busy:true}};
  const {get,posts,tick} = await page("panel",{"/api/state":state,"/api/cmd":{ok:true}});
  assert.match(get("dj").lastChild.textContent,/подключается/);
  const list = get("queue");
  list.onpointerdown({button:0,clientY:0,target:list.children[1]});
  list.onpointermove({clientY:100});
  state.queue.shift();
  await tick();
  list.onpointerup({type:"pointerup"});
  assert.deepEqual(posts,[{cmd:"q_move",instance:3,eid:2,target:4,after:true}]);
});

test("a late poll cannot hide a newer warning and a volume drag posts the last value once", async () => {
  const state = {rev: 0, notices: [], queue: []};
  const data = {"/api/state": state, "/api/cmd": {ok: true}};
  const {get, posts, timers, tick, run} = await page("panel", data);
  run("let complete; const original = fetch; fetch = () => new Promise(resolve => complete = resolve)");
  const slow = tick();
  run("fetch = original");
  state.library_error = "Ошибка";
  await tick();
  run("complete({json: async () => ({rev: 0, notices: [], queue: []})})");
  await slow;
  assert.equal(get("library-error").textContent, "Ошибка");
  const slider = get("v-self");
  slider.value = 25; slider.oninput();
  slider.value = 55; slider.onchange();
  assert.ok(!timers.has(60));
  assert.deepEqual(posts, [{cmd: "volume", which: "self", value: 0.55}]);
});

test("video errors fall back to the cover for this session and a stalled level poll times out", async () => {
  const state = {instance: 1, widget: "clip", expand: 8,
    now: {eid: 1, session: 8, clip: true, playing: true, elapsed: 0, title: "Test"}};
  const {get, timers, tick, run} = await page("widget", {"/api/state":state});
  const video = get("video");
  video.onerror();
  assert.equal(get("island").dataset.state, "expanded");
  await tick();
  assert.equal(video.src, undefined);
  state.now.session++;
  await tick();
  assert.ok(video.src);
  run("fetch = (path, {signal}) => new Promise((resolve, reject) => signal.addEventListener('abort', reject))");
  const poll = run("levels()");
  timers.get(1000)();
  await poll;
  assert.ok(timers.has(33));
});

test("the two six-bar waves follow bass, melody and cymbals without pinning at the limits", async () => {
  const state = {instance: 1, widget: "cover", expand: 8,
    now: {eid: 1, session: 8, playing: true, elapsed: 0, title: "Test"}};
  const {run, tick, get} = await page("widget", {"/api/state":state});
  const draw = run("drawLevels"), bars = run("bars");
  assert.equal(bars.length, 2);
  assert.ok(bars.every(group => group.length === 6));
  let time = 0;
  function sample(db, step = 33) {
    draw(db, time += step);
    const values = Array.from(bars[0], b => parseFloat(b.style.height));
    assert.deepEqual(values, Array.from(bars[1], b => parseFloat(b.style.height)));
    return values;
  }
  const steady = db => Array(5).fill(db);
  const first = sample(steady(-42));
  for (const db of [-56, -18, -38]) {
    for (let i=0; i<90; ++i) {
      const h = sample(steady(db));
      assert.ok(Math.max(...h) <= 97.5);
      if (i===89) {
        assert.ok(h.every(v => v>15 && v<68) && Math.min(h[2],h[3])>40, h.join(","));
        assert.ok(h[0]<h[1] && h[1]<h[2] && h[3]>h[4] && h[4]>h[5]);
      }
    }
  }
  const quiet = sample(steady(-38));
  const kick = sample([-8,-38,-38,-38,-38]);
  // A single short kick starts in the first frame and keeps moving
  // after the signal returns to its baseline. The shoulder follows later.
  assert.ok(kick[2] > quiet[2]+15 && kick[2] < 80);
  const crest = sample(steady(-38));
  assert.ok(crest[2] > kick[2]+8 && crest[2] > quiet[2]+30);
  assert.ok(crest[1] > kick[1]+2 && crest[1] < crest[2]-20);
  assert.ok(crest[0] < crest[1] && Math.abs(crest[5]-quiet[5])<1);
  const decay = sample(steady(-38));
  assert.ok(crest[2]>decay[2] && decay[2]>quiet[2]+10);
  const melody = sample([-38,-38,-8,-38,-38], 66);
  assert.ok(melody[3] > melody[2] && melody[4] > quiet[4]+10);
  const hat = sample([-38,-38,-38,-38,-9], 66);
  assert.ok(hat[5]>hat[0]+20 && hat[4]>quiet[4]+10);
  for(let i=0;i<15;i++) sample(steady(-120));
  assert.ok(sample(steady(-120)).every(v => v<11));
  sample([-38,-38,-38,-38,NaN]);
  assert.ok(bars.every(group => group.every(bar => bar.style.height==="")));
  sample(steady(-8));
  state.now.session++;
  await tick();
  assert.ok(!get("island").classList.contains("live"));
  assert.deepEqual(sample(steady(-42)),first);
  state.now.playing=false; state.paused=true;
  await tick();
  assert.ok(bars.every(group => group.every(bar => bar.style.height==="")));
});

test("a split attack drives the wave quickly and the light gently, then releases and resets", async () => {
  for (const [band, center, light] of [[0, 2, "bass-light"], [2, 3, "melody-light"]]) {
    const state = {music_glow:true,instance:1, widget:"cover", expand:0,
      now:{eid:1, session:1, playing:true, elapsed:0, title:"Test"}};
    const {get, run, tick} = await page("widget", {"/api/state":state});
    const draw = run("drawLevels"), bars = run("bars");
    let time = 0;
    function frame(db, elapsed = 17) {
      const levels = Array(5).fill(-40);
      levels[band] = db;
      draw(levels, time += elapsed);
      const heights = bars.map(group => parseFloat(group[center].style.height));
      assert.equal(heights[0], heights[1]);
      return [heights[0], +get(light).style.opacity];
    }
    const start = frame(-40);
    for (let i=0; i<100; ++i) frame(-40);
    const quiet = frame(-40);
    frame(-34, 13);
    frame(-24, 16);
    const attack = frame(-10, 18);
    assert.ok(attack[0] > quiet[0]+18 && attack[1] > quiet[1] && attack[1]-quiet[1] < .01);
    frame(-40);
    const crest = frame(-40);
    assert.ok(crest[0] > 85 && crest[0] > attack[0]);
    for (let i=0; i<4; ++i) frame(-40);
    const tail = frame(-40);
    assert.ok(tail[0] < crest[0] && tail[0] > quiet[0]);
    assert.ok(tail[1] > crest[1] && tail[1] < .1);
    for (let i=0; i<30; ++i) frame(-40);
    assert.ok(frame(-40)[1] < tail[1]);
    state.now.session++;
    await tick();
    assert.equal(+get(light).style.opacity, 0);
    assert.deepEqual(frame(-40), start);
    state.now.playing = false;
    await tick();
    assert.equal(+get(light).style.opacity, 0);
    assert.ok(bars.every(group => group.every(bar => bar.style.height === "")));
  }
});

test("sustained mids keep the crest through small bass fluctuations but yield to a kick", async () => {
  for (const step of [17, 33, 66]) {
    const state = {instance: 1, widget: "cover",
      now: {eid: 1, session: 8, playing: true, elapsed: 0, title: "Test"}};
    const {run, tick} = await page("widget", {"/api/state":state});
    const draw = run("drawLevels"), bars = run("bars[0]");
    let time = 0;
    function sample(bass) {
      draw([bass, -26, -25, -35, -42], time += step);
      return Array.from(bars, b => parseFloat(b.style.height));
    }
    const initial = sample(-23);
    for (let i = 0; i < 90; ++i) {
      const h = sample(i % 2 ? -24 : -22);
      if (i < 45) continue;
      assert.equal(h[3], Math.max(...h));
      assert.ok(h[3] - h[2] > 12 && h[3] - Math.min(...h) > 40, h.join(","));
    }
    const attack = sample(-1);
    // Compare the same 66 ms note at all three sample rates.
    let kick = attack;
    for (let elapsed=step; elapsed<66; elapsed+=step) kick=sample(-1);
    assert.ok(kick[2] > 85 && kick[2] > kick[3], kick.join(","));
    state.now.session++;
    await tick();
    assert.deepEqual(sample(-23), initial);
  }
});

test("artwork waits for the next image and ignores stale loads, missing covers and errors", async () => {
  const images = [];
  class Image { constructor() { images.push(this); } }
  const state = {instance: 1, widget: "cover", expand: 8,
    now: {eid: 1, session: 8, playing: true, elapsed: 0, title: "Test", thumbnail: "one"}};
  const {get, tick, timers} = await page("widget", {"/api/state":state}, {Image});
  const island = get("island"), has = c => island.classList.contains(c);
  const art = () => island.style[has("art-b") ? "--art-b" : "--art-a"];
  const next = async src => {
    state.now = {...state.now, eid: state.now.eid + 1, thumbnail: src};
    await tick();
    return images.at(-1);
  };
  assert.ok(has("cover-motion") && has("nothumb"));
  images[0].onload();
  assert.equal(art(), 'url("one")');
  const late = await next("two");
  assert.equal(art(), 'url("one")');
  const third = await next("three");
  third.onload(); late.onload();
  assert.ok(has("art-b") && !has("nothumb"));
  assert.equal(art(), 'url("three")');
  assert.equal(get("clipbox").style.backgroundImage, art());
  const count = images.length;
  state.cover_transition = false;
  state.music_glow = true;
  await tick();
  assert.equal(images.length, count);
  assert.ok(!has("cover-motion") && has("music-glow"));
  (await next("four")).onload();
  assert.equal(art(), 'url("four")');
  assert.ok(!has("art-b"));
  const slow = await next("slow");
  timers.get(650)();
  assert.ok(has("nothumb"));
  slow.onload();
  assert.equal(art(), 'url("slow")');
  (await next("missing")).onerror();
  assert.ok(has("nothumb"));
  await next(null);
  assert.equal(art(), "none");
  state.now.thumbnail = "late metadata";
  await tick();
  images.at(-1).onload();
  assert.equal(art(), 'url("late metadata")');
});

test("glow follows the live bands in both layouts without changing any wave height", async () => {
  for (const expand of [0, 8]) {
    const state = {music_glow:true,instance: 1, widget: "auto", expand,
      now: {eid: 1, session: 1, playing: true, elapsed: 0, title: "Test"}};
    const {get, tick, run} = await page("widget", {"/api/state":state});
    const unlit = await page("widget", {"/api/state":{...state, music_glow:false}});
    const draw = run("drawLevels"), control = unlit.run("drawLevels");
    const heights = run("() => bars[0].map(b => b.style.height).join()");
    const reference = unlit.run("() => bars[0].map(b => b.style.height).join()");
    const opacity = name => +get(name).style.opacity;
    const dark = () => assert.ok(["bass-light","melody-light","halo"].every(id => opacity(id) === 0));
    let time = 0;
    function sample(db) {
      draw(db, time += 33); control(db, time);
      assert.equal(heights(), reference());
      assert.equal(+unlit.get("halo").style.opacity, 0);
    }
    assert.equal(get("island").dataset.state, expand ? "expanded" : "compact");
    for (let i=0; i<90; ++i) sample(Array(5).fill(-38));
    const bass = opacity("bass-light"), halo = opacity("halo");
    sample([-4,-38,-38,-38,-38]);
    assert.ok(opacity("bass-light") > bass && opacity("halo") > halo);
    const melody = opacity("melody-light");
    sample([-38,-38,-4,-38,-38]);
    assert.ok(opacity("melody-light") > melody);
    sample(Array(5).fill(-120));
    assert.ok(opacity("halo") > 0);
    for (let i=0; i<36; i++) sample(Array(5).fill(-120));
    dark();
    sample([-4,-38,-38,-38,-38]);
    assert.ok(opacity("halo") > 0);
    state.music_glow = false;
    await tick();
    dark();
    sample(Array(5).fill(-8));
    dark();
    assert.ok(get("island").classList.contains("cover-motion"));
    state.music_glow = true;
    await tick();
    sample(Array(5).fill(-4));
    assert.ok(opacity("halo") > 0);
    state.now.playing = false;
    await tick();
    dark();
  }
});

test("a late decision cancels the pending theme card's exit", () => {
  const source = readFileSync(join(__dirname,"../web/widget-motion.js"),"utf8");
  const motion = vm.runInNewContext(source + "\nWidgetMotion", {document:{createElement:element}});
  for (let theme=0; theme<5; theme++) {
    let leaving = false;
    const box = {
      ...element(),
      querySelector() { return null; },
      animate() {
        leaving = true;
        return {effect:{updateTiming() {}}, cancel() { leaving = false; }};
      }
    };
    for (const rejected of [false,true]) {
      motion.leave(box,theme);
      assert.equal(leaving,true);
      motion.result(box,theme,rejected);
      assert.equal(leaving,false);
    }
  }
});

test("widget themes follow live state, accepted metadata and the existing audio meter", async () => {
  const state = {instance:1, widget:"mini", widget_theme:"orbit", expand:8,
    now:{eid:7, title:"Song", artist:"Singer", playing:true, duration:100, elapsed:0}};
  const renders = [], samples = [], choices = [];
  const WidgetThemes = {mount(host,video) {
    assert.equal(host.id,"themes");
    assert.equal(video.id,"video");
    return {
      select(name) { choices.push(name); return name !== "island"; },
      render(...args) { renders.push(args); }, sound(...args) { samples.push(args); },
      progress() {}, art() {}, tint() {}, leaveNotice() {}
    };
  }};
  const {get,run,tick} = await page("widget", {"/api/state":state}, {WidgetThemes});
  assert.equal(choices.at(-1),"orbit");
  assert.equal(renders.at(-1)[0],"compact");
  assert.equal(get("island").hidden,true);
  run("drawLevels([-20,-30,-24,-40,-50])");
  assert.equal(samples.at(-1)[0].length,6);
  assert.ok(samples.at(-1)[0].some(v=>v>0));
  run('receive({seq:1,id:2,user:"alex",status:"received",title:"secret",thumbnail:"secret.jpg"})');
  assert.equal(renders.at(-1)[0],"notice");
  assert.ok(!JSON.stringify(renders.at(-1)[3]).includes("secret"));
  run('receive({seq:2,id:2,user:"alex",status:"accepted",title:"Accepted",thumbnail:"ok.jpg"})');
  assert.equal(renders.at(-1)[3].title,"Accepted");
  assert.equal(renders.at(-1)[3].heading,"Добавлен трек");
  assert.equal(renders.at(-1)[3].credit,"заказал alex");
  state.widget_theme = "island";
  await tick();
  assert.equal(get("island").hidden,false);
  run("clearNotices();render()");
  assert.equal(get("island").dataset.state,"compact");
});

test("designs with final receipts skip checking and still show the matching decision", async () => {
  const state = {instance:1,widget:"cover",widget_theme:"deck",
    now:{eid:1,title:"Now",playing:true,elapsed:0,duration:90}};
  const frames = [];
  const WidgetThemes = {mount:()=>({
    finalOnly:true,select:()=>true,render:(view,n,playing,data)=>frames.push([view,data]),
    sound(){},progress(){},art(){},tint(){},leaveNotice(){}
  })};
  const {run} = await page("widget",{"/api/state":state},{WidgetThemes});
  run('receive({seq:1,id:2,user:"alex",status:"received",title:"raw"})');
  assert.equal(run("cursor"),1);
  assert.equal(frames.at(-1)[0],"expanded");
  assert.equal(run("shownNotice"),null);
  run('receive({seq:2,id:2,user:"alex",status:"rejected",title:"raw"})');
  assert.equal(frames.at(-1)[1].status,"rejected");
  run('receive({seq:3,id:3,user:"alex",status:"received"});receive({seq:4,id:3,status:"accepted",title:"Next"})');
  assert.equal(run("notices.length"),1);
  assert.equal(run("notices[0].title"),"Next");
  assert.ok(!JSON.stringify(frames).includes("raw"));
});

test("settings save independent OBS effects and numeric prefetch depth, and reconnects are visible", async () => {
  const state = {instance: 3, rev:0, queue:[], notices:[],
    now:{eid:7, title:"A", artist:"Singer", duration:100, elapsed:0, reconnecting:true}};
  const settings = {ok:true, devices:[], music_sites:[], music_proxy:""};
  const {get, run, tick, posts} = await page("panel", {"/api/state":state, "/api/settings":settings});
  assert.equal(get("np-artist").textContent, "Восстанавливаю связь…");
  assert.ok(get("np-bar").classList.contains("loading"));
  state.now.reconnecting = false;
  await tick();
  assert.equal(get("np-artist").textContent, "Singer");
  assert.ok(!get("np-bar").classList.contains("loading"));
  await run("loadSettings()");
  const transition = get("s-cover-transition"), glow = get("s-music-glow"), depth = get("s-prefetch");
  assert.ok(transition.checked && !glow.checked);
  assert.equal(depth.value, "5");
  assert.equal(get("s-widget-theme").value,"island");
  get("s-widget-theme").value = "panorama";
  await get("s-widget-theme").onchange();
  assert.deepEqual(posts.at(-1), {instance:3, widget_theme:"panorama"});
  settings.widget_theme = "panorama";
  for (const n of [3, 4, 5]) {
    depth.value = String(n); transition.checked = n === 3; glow.checked = n === 4;
    for (const field of [depth,transition,glow]) await field.onchange();
    const saved = Object.assign({}, ...posts);
    assert.equal(saved.prefetch_count, n);
    assert.equal(saved.widget_theme, "panorama");
    assert.equal(saved.cover_transition, n === 3);
    assert.equal(saved.music_glow, n === 4);
    Object.assign(settings, saved);
    await run("loadSettings()");
    assert.equal(depth.value, String(n));
    assert.equal(transition.checked, n === 3);
    assert.equal(glow.checked, n === 4);
  }
});

test("wave highlights follow the current artwork even when the previous image loads late", async () => {
  const images = [];
  class Image {
    constructor() { images.push(this); }
    removeAttribute(key) { delete this[key]; }
  }
  const {run} = await page("widget", {"/api/state":{instance:1, widget:"cover"}}, {Image});
  run(`
    document.createElement = () => ({ getContext: () => ({
      drawImage(img) { this.pixels = img.pixels; },
      getImageData() { return {data: this.pixels}; }
    }) });
    tint("first");
  `);
  const first = images[0].onload;
  run('tint("second")');
  assert.equal(images[0].src,undefined);
  assert.equal(images[0].onload,null);
  const palette = () => Array.from(run("['--tint','--wave-top'].map(k => document.documentElement.style[k])"));
  const fallback = palette();
  images[1].pixels = [90,25,220,255, 255,154,112,255];
  images[1].onload();
  const current = palette();
  assert.notDeepEqual(current, fallback);
  assert.ok(parseInt(current[1].slice(4)) > parseInt(current[0].slice(4)) + 40);
  images[0].pixels = [0,255,0,255];
  first();
  assert.deepEqual(palette(), current);
  run('tint("third")');
  const third = images[2].onload;
  run('tint(null)');
  images[2].pixels = [0,255,0,255];
  third();
  assert.deepEqual(palette(), fallback);
  run('tint("white")');
  images[3].pixels = [255,255,255,255];
  images[3].onload();
  assert.equal(palette()[0], "rgb(255,255,255)");
  assert.equal(run("document.documentElement.style['--art-level']"), "0.5");
  run('tint("dark")');
  images[4].pixels = [48,24,12,255];
  images[4].onload();
  assert.match(palette()[0], /^rgb\(196,/);
  assert.equal(run("document.documentElement.style['--art-level']"), "1");
  run('tint("cors")');
  images[5].onerror();
  assert.deepEqual(palette(), fallback);
});

test("a Channel Points decision opens the animated song card without an earlier receipt", async () => {
  const state={instance:7,widget:"cover",orders_seq:0,cover_transition:true,
    now:{eid:3,playing:true,title:"Current",duration:90,elapsed:12}};
  const {get,run,posts}=await page("widget",{"/api/state":state});
  assert.notEqual(get("island").dataset.state,"notice");
  run('receive({seq:1,id:4,status:"accepted",user:"Alex",title:"Matched song",artist:"Musician",thumbnail:"ok.jpg"})');
  assert.equal(get("n-label").textContent,"Добавлен трек");
  assert.equal(get("n-title").textContent,"Matched song");
  assert.ok(get("island").classList.contains("arrival"));
  assert.deepEqual(posts,[{instance:7,id:4,status:"accepted"}]);
});

test("the widget can still update a pending donation in place and queue the next one", async () => {
  let events;
  class EventSource {
    constructor(url) { this.url = url; events = this; }
    addEventListener(type, cb) { this["on" + type] = cb; }
    close() { this.closed = true; }
  }
  const state = {instance: 1, widget:"cover", orders_seq:7};
  const data = {"/api/state":state};
  const {get, timers, posts, tick} = await page("widget",data,{EventSource,performance:{now:()=>0}});
  const emit = (seq,id,status,title) => events.onmessage({lastEventId:"1:" + seq,
    data: JSON.stringify({id,seq,status,title,user:"Listener"})});
  assert.equal(events.url, "/api/orders?instance=1&after=7&updates=true&stereo=true");
  emit(7, 0, "accepted", "Old");
  assert.equal(posts.length,0);
  emit(8, 1, "received", "Raw");
  assert.equal(get("island").dataset.state,"notice");
  assert.equal(get("n-label").textContent,"Заказ получен");
  assert.equal(get("n-title").textContent,"Проверяем…");
  emit(9, 2, "received", "Raw");
  emit(10, 1, "accepted", "A");
  emit(11, 2, "accepted", "B");
  emit(11, 2, "accepted", "Repeated");
  assert.equal(get("n-title").textContent,"A");
  timers.get(900)();
  assert.equal(get("n-title").textContent,"B");
  assert.deepEqual(posts, [
    {instance:1, id:1, status:"received"}, {instance:1, id:1, status:"accepted"},
    {instance:1, id:2, status:"accepted"}
  ]);
  timers.get(1800)();
  emit(12, 3, "rejected", "Hidden");
  assert.equal(get("n-label").textContent,"Заказ не принят");
  assert.doesNotMatch(get("n-title").textContent,/Hidden/);
  const old = events;
  state.instance++; state.orders_seq = 0;
  await tick();
  assert.equal(old.closed,true);
  assert.equal(events.url, "/api/orders?instance=2&after=0&updates=true&stereo=true");
  old.onmessage({lastEventId:"1:13",data:JSON.stringify({seq:13, id:1, status:"accepted"})});
  assert.equal(posts.length,4);
});

test("widget recovers late order events when push delivery is unavailable", async () => {
  const state = {instance: 9, widget:"cover", orders_seq:3};
  const data = {"/api/state":state, "/api/orders?instance=9&after=3&poll=true":{instance:9,
    events:[{id:2,seq:4,status:"accepted",title:"A"},{id:3,seq:5,status:"accepted",title:"B"}]}};
  const {get,tick,timers} = await page("widget",data,{performance:{now:()=>0}});
  state.orders_seq = 5;
  await tick();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(get("n-title").textContent,"A");
  timers.get(900)();
  assert.equal(get("n-title").textContent,"B");
});

test("retracting a burst drops queued, visible and grouped cards without affecting newer orders",async()=>{
  const {get,run,timers,posts}=await page("widget",{"/api/state":{instance:1,widget:"mini",orders_seq:0,
    now:{eid:80,session:1,playing:true,title:"Song",elapsed:1}}},{performance:{now:()=>0}});
  const add=id=>run(`receive({seq:cursor+1,id:${id},status:'accepted',title:'Track ${id}'})`);
  const remove=(...ids)=>run(`receive({seq:cursor+1,status:'removed',ids:[${ids}]})`);
  for(let id=1;id<=6;id++)add(id);
  remove(2,4,99);
  assert.equal(get("n-title").textContent,"Track 1");
  timers.get(900)();
  assert.equal(get("n-title").textContent,"Ещё 3 заказа");
  remove(3);
  assert.equal(get("n-sub").textContent,"Принято 2");
  remove(5,6);
  assert.equal(run("shownNotice"),null);
  assert.equal(get("island").dataset.state,"compact");
  assert.deepEqual(posts.map(p=>p.id),[1]);
  add(7);add(8);add(9);add(10);
  remove(7,8,9);
  assert.equal(get("n-title").textContent,"Track 10");
  run("receive({seq:cursor-1,status:'removed',ids:[10]})");
  assert.equal(run("shownNotice.id"),10);
  remove(10);
  assert.equal(run("notices.length"),0);
  assert.ok(!timers.has(1800) && !timers.has(900));
  assert.deepEqual(posts.map(p=>p.id),[1,7,10]);
});

test("a burst rolls to the next cover and groups the rest without losing decisions", async () => {
  for (const count of [3, 4, 10, 128]) {
    const state = {instance:1,widget:"cover",orders_seq:0};
    const {get, timers, tick, run, posts} = await page("widget", {"/api/state":state}, {performance:{now:()=>0}});
    const emit = (seq,id,status) => run(`receive({seq:${seq},id:${id},status:'${status}',title:'Track ${id}',user:'Viewer ${id}'})`);
    for (let i=1;i<=count;i++) emit(i,i,"received");
    for (let i=1;i<count;i++) emit(count+i,i,i===3 && count>3 ? "rejected" : "accepted");
    assert.equal(get("n-title").textContent, "Track 1");
    assert.equal(run("notices.length"), 2);
    timers.get(900)();
    assert.equal(get("n-title").textContent, "Track 2");
    assert.equal(get("island").dataset.state, "notice");
    timers.get(900)();
    if (count === 3) {
      assert.equal(get("n-title").textContent, "Проверяем…");
      emit(6,3,"accepted");
      assert.equal(get("n-title").textContent, "Track 3");
    } else {
      assert.match(get("n-title").textContent, new RegExp("Ещё " + (count - 2) + " заказ"));
      assert.match(get("n-sub").textContent, /Проверяем 1/);
      emit(2*count,count,"accepted");
      assert.equal(get("n-sub").textContent, `Принято ${count-3} · Отказано 1`);
      assert.equal(posts.length,3); // no fictitious acknowledgement for a batch
      assert.equal(run("notices.length"),0);
    }
    timers.get(1800)();
    assert.equal(run("shownNotice"),null);
    emit(2*count+1, 200, "accepted");
    emit(2*count+2, 201, "accepted");
    state.widget="off"; await tick();
    assert.equal(run("notices.length"),0);
    assert.equal(run("shownNotice"),null);
    assert.ok(!timers.has(900));
  }
});

test("overlapping orders share the hold time and late decisions keep the group cover stable", async () => {
  let now = 0;
  const images = [];
  class Image { set src(value) { images.push(value); } }
  const {run,get,timers} = await page("widget", {"/api/state":{instance:1,widget:"cover"}}, {Image,performance:{now:()=>now}});
  const emit = (id,status) => run(`receive({seq:cursor+1,id:${id},status:'${status}',thumbnail:'art${id}',title:'Order ${id}'})`);
  emit(1,"accepted");
  now = 400;
  emit(2,"accepted");
  emit(3,"accepted");
  for (let id=4;id<=128;id++) emit(id,"received");
  assert.deepEqual(images,["art2","art3"]);
  now = 900;
  timers.get(500)();
  assert.equal(get("n-cover").src,"art2");
  now = 1800;
  timers.get(900)();
  assert.equal(get("n-cover").src,"art3");
  for (let id=4;id<=128;id++) emit(id,"accepted");
  assert.equal(get("n-cover").src,"art3");
  assert.equal(get("n-sub").textContent,"Принято 126");
  assert.deepEqual(images,["art2","art3"]);
  timers.get(1800)();
  emit(129,"accepted");
  now += 1450;
  emit(130,"accepted");
  timers.get(0)();
  assert.equal(get("n-title").textContent,"Order 130");
});

test("in-place metadata changes preserve the playback session and expansion deadline",async()=>{
  const state={instance:4,widget:"auto",expand:8,now:{eid:3,session:1,playing:true,elapsed:1,duration:20,
    title:"Title",artist:"Artist",kind:"playlist",playlist:"Before"}};
  const {tick,run,get}=await page("widget",{"/api/state":state});
  const until=run("expandUntil");
  state.now.playlist="After"; state.now.artist="New"; await tick();
  assert.equal(get("sub").textContent,"New · «After»");
  assert.equal(run("expandUntil"),until);
});

test("the dock only streams the spectrum for visible playback and gallery views", async () => {
  const sources = [];
  class EventSource {
    constructor(url) { this.url=url; this.readyState=1; sources.push(this); }
    addEventListener(type, cb) { this[type]=cb; }
    close() { this.readyState=2; }
  }
  const state={instance:1,rev:0,notices:[],queue:[],now:{title:"Track",eid:1,playing:true}};
  const {run,get}=await page("panel",{"/api/state":state},{EventSource});
  const first=sources[0];
  assert.match(first.url,/stereo=true$/);
  run("go('lists')");
  assert.equal(first.readyState,2);
  assert.match(sources.at(-1).url,/stereo=false$/);
  assert.equal(sources.at(-1).levels,undefined);
  first.state({data:JSON.stringify({...state,now:null})});
  assert.equal(get("np-title").textContent,"Track");
  run("document.hidden=true; go('now')");
  assert.equal(sources.length,2);
  run("document.hidden=false; subscribe()");
  assert.match(sources.at(-1).url,/stereo=true$/);
  assert.equal(sources.filter(s=>s.readyState===1).length,1);
});

test("closed playlist rows are released and rebuilt from the existing library", async () => {
  const tracks=Array.from({length:50},(_,i)=>({title:String(i),url:"https://test/"+i}));
  const data={"/api/state":{instance:1,rev:1,notices:[],queue:[]},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Test",tracks}]}};
  const {run,get}=await page("panel",data);
  await run("openPlaylist('p')");
  assert.equal(get("pl-tracks").children.length,50);
  run("go('now')");
  assert.equal(get("pl-tracks").children.length,0);
  assert.equal(get("pl-cover").children.length,0);
  delete data["/api/library"];
  await run("openPlaylist('p')");
  assert.equal(get("pl-tracks").children.length,50);
});

test("the state stream wins over an older poll, suppresses HTTP while healthy and falls back on disconnect", async () => {
  for (const name of ["widget", "panel"]) {
    let source;
    class EventSource {
      constructor(url) { this.url = url; source = this; this.readyState = 1; }
      addEventListener(type, cb) { this["on" + type] = cb; }
      close() { this.readyState = 2; }
    }
    const intervals = new Map();
    const track = id => ({instance: 9, widget:"cover", rev:0, queue:[], notices:[], orders_seq:0, expand:8,
      now:{eid:id,session:id,title:"Track" + id,artist:"Track" + id,playing:true,duration:90,elapsed:0}});
    const initial = track(1);
    const data = {"/api/state":initial};
    const {get,run,tick} = await page(name,data,{EventSource,setInterval(fn,ms){ intervals.set(ms,fn); }});
    const title = () => get(name === "panel" ? "np-title" : "sub").textContent;
    assert.equal(title(),"Track1");
    assert.match(source.url,name === "panel" ? /updates\?stereo=true$/ : /orders.*updates=true/);
    run("let complete, calls = 0; const original = fetch; fetch = () => new Promise(resolve => {calls++; complete = resolve})");
    const pending = tick();
    source.onstate({data:JSON.stringify(track(2))});
    assert.equal(title(),"Track2");
    run("complete({ok:true,json:async()=>({instance:1,widget:'off',rev:0,queue:[],notices:[]})})");
    await pending;
    assert.equal(title(),"Track2");
    const check = intervals.get(name === "panel" ? 700 : 300);
    check();
    source.onlevels({data:"[-40,-35,-42,-23,-60]"});
    if (name === "widget") {
      assert.equal(get("island").classList.contains("live"),true);
      await run("levels()");
    } else {
      assert.equal(get("now-wave").children.length, 6);
      assert.ok(get("now-wave").children.every(b => parseFloat(b.style.height) > 10));
    }
    assert.equal(run("calls"),1);
    run("fetch = original");
    data["/api/state"] = track(3);
    source.readyState = 0;
    check();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(title(),"Track3");
  }
});

test("the dock and its preview follow exactly the same live levels as the viewer", async () => {
  let source, now=0;
  class EventSource {
    constructor() { source=this; }
    addEventListener(name,fn) { this[name]=fn; }
  }
  const state={instance:1,widget:"cover",music_glow:true,rev:0,queue:[],notices:[],
    now:{eid:1,session:1,title:"A",playing:true}};
  const dock=await page("panel",{"/api/state":state},{EventSource,performance:{now:()=>now}});
  const widget=await page("widget",{"/api/state":state});
  const draw=widget.run("drawLevels"), bars=widget.run("bars[0]");
  const heights=group=>Array.from(group,b=>b.style.height);
  const a=dock.get("now-wave").children,b=dock.get("preview-wave").children;
  for(let i=0;i<60;i++){
    const lv=[i%20<4?-9:-34,-28,-20,-35,i%12===0?-14:-44,-10,-110];
    now+=[14,20,16,18][i%4];
    source.levels({data:JSON.stringify(lv)});
    draw(lv,now);
    assert.deepEqual(heights(a),heights(bars));
    assert.deepEqual(heights(b),heights(a));
  }
  const light=side=>+dock.get("island").style.getPropertyValue("--"+side);
  assert.ok(light("left")>.07 && light("right")===0);
  source.state({data:JSON.stringify({...state,music_glow:false})});
  assert.equal(light("left"),0);
  source.error();
  assert.ok([...a,...b].every(bar=>bar.style.height===""));
  source.levels({data:"[-10,-20,-30,-40,-50]"});
  assert.ok(a.every(bar=>parseFloat(bar.style.height)>10));
  source.state({data:JSON.stringify({...state,now:{...state.now,session:2}})});
  assert.ok(a.every(bar=>bar.style.height===""));
  source.state({data:JSON.stringify({...state,paused:true})});
  source.levels({data:"[-10,-20,-30,-40,-50]"});
  assert.ok(b.every(bar=>bar.style.height===""));
});

test("history ignores a response superseded by a newer revision", async () => {
  const {run} = await page("panel", {"/api/state":{instance:1,rev:0,notices:[],queue:[]},
    "/api/history":{rev:3,items:[]}});
  run("let complete; const original = fetch; fetch = () => new Promise(resolve => complete = resolve)");
  const slow = run("loadHistory()");
  run("fetch = original");
  await run("loadHistory()");
  run("complete({json: async () => ({rev:2,items:[]})})");
  await slow;
  assert.equal(run("histRev"),3);
});

test("late imports respect navigation and a new playlist selects its explicit ID", async () => {
  const lib = {rev: 1, active:"a", lists:["a","b","c"].map(id=>({id,name:id,tracks:[]})), blacklist:[]};
  const data = {"/api/state":{instance:1,rev:1,notices:[],queue:[]}, "/api/library":lib};
  const {get,run} = await page("panel", data);
  run("let done; const original = fetch; fetch = (path,opts) => path === '/api/cmd' ? new Promise(resolve => done = resolve) : original(path,opts)");
  await run("openPlaylist('a')");
  get("pl-url").value = "https://example.test/list";
  const add = get("pl-add").onclick();
  await run("openPlaylist('b')");
  const help = get("pl-status").textContent;
  get("pl-url").value = "https://example.test/list";
  run("done({ok:true,json:async()=>({ok:true,pid:'c',name:'Mix',added:500,found:500,banned:0,truncated:true})})");
  await add;
  assert.equal(run("viewPl"),"b");
  assert.equal(get("pl-status").textContent,help);
  assert.equal(get("pl-url").value,"https://example.test/list");
  assert.match(get("toasts").lastChild.textContent,/Mix.*первые 500/);
  get("pl-new-name").value = "new";
  const create = get("pl-new-ok").onclick();
  lib.active = "new";
  lib.lists.push({id:"new",name:"new",tracks:[]});
  await run("loadLibrary()");
  assert.equal(run("viewPl"),"b");
  run("done({ok:true,json:async()=>({ok:true,pid:'new'})})");
  await create;
  assert.equal(run("viewPl"),"new");
});

test("rapid back and next share the last acknowledged destination across both players",async()=>{
  const state={instance:3,rev:0,queue:[],notices:[],now:{eid:9,title:"D",duration:100,elapsed:0}};
  const reply={ok:true,navigation_eid:10};
  const {get,posts,run,tick}=await page("panel",{"/api/state":state,"/api/cmd":reply});
  const first=get("b-back").onclick(), second=get("mini-back").onclick();
  assert.equal(posts.length,1);
  await Promise.all([first,second]);
  assert.deepEqual(posts,[{cmd:"back",instance:3,eid:9},{cmd:"back",instance:3,eid:9,after_eid:10}]);
  await get("mini-next").onclick();
  assert.deepEqual(posts.at(-1),{cmd:"skip",instance:3,eid:9,after_eid:10});
  state.instance=4;
  await tick();
  await get("b-back").onclick();
  assert.deepEqual(posts.at(-1),{cmd:"back",instance:4,eid:9});
  const row=run('newTrackRow({kind:"replay",title:"D",eid:10,user:"Viewer"},null,4)');
  assert.equal(row.children[2].lastChild.textContent,"Повтор");
  assert.doesNotMatch(row.lastChild.firstChild.title,/возврат/);
});

test("seek gestures never retarget the next song and ban uses the displayed identity", async () => {
  const state = {instance: 3, rev:0, notices:[], queue:[], now:{eid:7, title:"A", duration:100, elapsed:0}};
  const {get,posts,tick} = await page("panel",{"/api/state":state,"/api/cmd":{ok:true}});
  const bar = get("np-seek");
  bar.onpointerdown({button:0,clientX:40});
  state.now = {...state.now, eid:8, title:"B"};
  await tick();
  bar.onpointerup();
  assert.equal(posts.length,0);
  get("b-ban").onclick();
  state.now = {...state.now, eid:9, title:"C"};
  await tick();
  await get("b-ban").onclick();
  assert.equal(posts.length,0);
  await get("b-ban").onclick();
  await get("mini-back").onclick();
  assert.deepEqual(posts,[{cmd:"ban",instance:3,eid:9},{cmd:"back",instance:3,eid:9}]);
});

test("both Play buttons follow the paused state and the final device cursor",async()=>{
  const state={instance:7,rev:0,queue:[],notices:[],paused:false,volume_self:.34,volume_stream:.89,
    now:{eid:42,title:"Song",duration:20,elapsed:10.95,playing:true,session:3}};
  let ms=0;
  const {get,run,tick,posts}=await page("panel",{"/api/state":state,"/api/cmd":{ok:true}},
    {performance:{now:()=>ms}});
  const icon=()=>get("play-ico").firstChild.getAttribute("href");
  assert.equal(icon(),"#i-pause");
  await get("b-play").onclick();
  state.paused=true;state.now.playing=false;
  await tick();
  assert.equal(icon(),"#i-play");
  assert.equal(get("b-play")["aria-label"],get("mini-play")["aria-label"]);
  // The tail crosses a second boundary after the button has changed.
  state.now.elapsed=11.05;
  await tick();
  ms=2200;
  run("go('lists');frame()");
  assert.equal(get("np-el").textContent,"0:11");
  await get("mini-play").onclick();
  state.paused=false;state.now.playing=true;
  await tick();
  assert.equal(icon(),"#i-pause");
  assert.equal(get("b-play")["aria-label"],get("mini-play")["aria-label"]);
  await Promise.all([get("mini-play").onclick(),get("b-play").onclick()]);
  assert.deepEqual(posts,Array.from({length:4},()=>({cmd:"pause",instance:7,eid:42})));
  assert.equal(get("v-self").value,34);
  assert.equal(get("v-stream").value,89);
});

test("the bottom player shares the timeline and monitor with Now and follows the current entry",async()=>{
  const state={instance:7,rev:0,queue:[],notices:[],volume_self:.34,volume_stream:.89,stream_device:true,
    now:{eid:42,title:"Song",artist:"Artist",url:"https://example.test/1",elapsed:75,duration:200,
      mix_key:"8A",mix_bpm:113,liked:true,playing:true}};
  let ms=0;
  const {get,run,tick,posts,timers}=await page("panel",{"/api/state":state,"/api/cmd":{ok:true}},
    {performance:{now:()=>ms}});
  const mini=get("mini"),bar=get("np-seek");
  assert.ok(!mini.classList.contains("show"));
  run("go('lists');frame()");
  assert.ok(mini.classList.contains("show"));
  assert.equal(get("scrub").parentNode,get("mini-middle"));
  assert.equal(get("mix-self").parentNode,get("mini-tools"));
  assert.equal(get("mini-bpm").textContent,"113 BPM");
  assert.equal(get("mini-key").textContent,"8A");
  assert.equal(get("mini-key").title,"Ля минор");
  assert.equal(get("mini-like")["aria-pressed"],"true");
  assert.equal(get("np-dur").textContent,"3:20");
  assert.equal(get("np-el").textContent,"1:15");
  assert.ok(timers.has(200));
  ms=1200;
  run("frame()");
  assert.equal(get("np-el").textContent,"1:16");
  bar.onpointerdown({button:0,clientX:25});
  bar.onpointerup();
  assert.deepEqual(posts[0],{cmd:"seek",t:50,eid:42,instance:7});
  const slider=get("v-self");
  slider.value=21;await slider.onchange();
  assert.deepEqual(posts.at(-1),{cmd:"volume",which:"self",value:.21});
  assert.equal(get("v-stream").value,89);
  await get("mini-open").onclick();
  await get("mini-like").onclick();
  await get("mini-play").onclick();
  await get("mini-next").onclick();
  assert.deepEqual(posts.slice(-4),["open_track","like","pause","skip"].map(cmd=>
    ({cmd,instance:7,eid:42,...(cmd==="like"?{library_rev:0}:{})})));
  bar.onpointerdown({button:0,clientX:81});
  run("go('now');frame()");
  bar.onpointerup();
  assert.equal(posts.length,6);
  assert.equal(get("scrub").parentNode,get("np-hero"));
  assert.equal(get("mix-self").parentNode,get("mixpanel"));
  assert.match(get("np-dur").textContent,/^−/);
  assert.ok(!mini.classList.contains("show"));
  run("go('lists')");
  state.now={eid:43,title:"Next",elapsed:0,duration:0};
  await tick();
  assert.equal(get("mini-key").textContent,"");
  assert.equal(get("mini-bpm").textContent,"");
  assert.equal(get("mini-open").disabled,true);
  assert.equal(bar["aria-disabled"],"true");
  state.now=null;
  await tick();
  assert.ok(!mini.classList.contains("show"));
});

test("volume serializes writes and skips queued intermediate values", async () => {
  const {get,run,timers} = await page("panel",{"/api/state":{instance:1,rev:0,notices:[],queue:[]}});
  run("let done, sent=[]; fetch = (path,{body}) => {sent.push(JSON.parse(body).value); return new Promise(resolve => done = () => resolve({ok:true,json:async()=>({ok:true})}))}");
  const slider = get("v-self");
  slider.value = 25; slider.oninput(); timers.get(60)();
  slider.value = 55; slider.oninput(); timers.get(60)();
  slider.value = 80; slider.onchange();
  assert.equal(run("sent.join()"), "0.25");
  run("done()");
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(run("sent.join()"), "0.25,0.8");
  run("done()");
});

test("unsaved Twitch IDs retry only the save and discovered rewards can be linked", async () => {
  const reward = {id:"r",title:"Song",cost:50,enabled:true,auto_fulfill:true};
  const tw = {login:"test", rewards:[], unlinked:[reward], unsaved:true};
  const {get,run,posts} = await page("panel",{"/api/state":{instance:1,rev:0,notices:[],queue:[]},
    "/api/twitch":tw, "/api/cmd":{ok:true}});
  await run("loadTwitch()");
  assert.equal(get("tw-save").disabled,true);
  await get("tw-retry").onclick();
  tw.unsaved = false;
  await run("loadTwitch()");
  const row = get("tw-unlinked").firstChild;
  assert.match(row.children[1].lastChild.textContent,/вернуть нельзя/);
  await row.lastChild.onclick({currentTarget:row.lastChild});
  assert.deepEqual(posts,[{cmd:"tw_save"}, {cmd:"tw_link",rid:"r"}]);
});

test("playlist deletion requires two clicks on the same playlist and player instance", async () => {
  const lists = ["a","b","c"].map(id => ({id, name:id, tracks:[]}));
  const data = {"/api/state":{instance:1, rev:1, notices:[], queue:[]},
    "/api/library":{rev:1, active:"a", lists, blacklist:[]}, "/api/cmd":{ok:true}};
  const {get, run, tick, posts, timers} = await page("panel", data);
  const del = get("pl-del");
  del.onclick();
  const oldTimer = timers.get(4000);
  assert.equal(del.lastChild, "Удалить?");
  data["/api/library"] = {rev:2, active:"b", lists:lists.slice(1), blacklist:[]};
  await run("loadLibrary()");
  assert.equal(run("viewPl"), "b");
  assert.notEqual(del.lastChild, "Удалить?");
  del.onclick();
  oldTimer();
  assert.equal(del.lastChild, "Удалить?");
  assert.equal(posts.length, 0);
  data["/api/state"] = {...data["/api/state"], instance:2, rev:2};
  await tick();
  await run("loadLibrary()");
  del.onclick();
  assert.equal(posts.length, 0);
  await del.onclick();
  assert.deepEqual(posts, [{cmd:"pl_delete", id:"b", instance:2}]);
});

test("settings cannot be saved before loading, on failure or from a superseded request", async () => {
  const data = {"/api/state":{instance:1, rev:0, queue:[], notices:[]}};
  const {get, run, posts} = await page("panel", data);
  const save = get("s-fields"), retry = get("s-retry");
  const change = () => get("s-youtube").onchange();
  await run("loadSettings()");
  assert.ok(save.disabled);
  assert.ok(!get("s-load-error").classList.contains("hidden"));
  await change();
  let first;
  data["/api/settings"] = new Promise(resolve => first = resolve);
  const slow = retry.onclick();
  await change();
  assert.equal(posts.length, 0);
  const settings = {instance:1, devices:[], music_sites:["youtube.com"], music_proxy:"", client_id:"new"};
  data["/api/settings"] = {...settings, instance:2};
  await retry.onclick();
  assert.ok(save.disabled);
  data["/api/settings"] = settings;
  await retry.onclick();
  first({...settings, client_id:"old"});
  await slow;
  assert.ok(!save.disabled);
  assert.ok(get("s-load-error").classList.contains("hidden"));
  assert.equal(get("s-youtube").checked, true);
  data["/api/settings"] = {ok:true};
  await change();
  assert.equal(posts.length, 1);
  assert.equal(posts[0].instance, 1);
  assert.ok(!("client_id" in posts[0]));
  assert.deepEqual(posts[0].music_sites, ["youtube.com", "youtu.be"]);
  get("s-soundcloud").checked = true;
  await get("s-soundcloud").onchange();
  assert.deepEqual(posts[1].music_sites, ["youtube.com", "youtu.be","soundcloud.com"]);
  get("s-youtube").checked = false;
  await change();
  assert.deepEqual(posts[2].music_sites, ["soundcloud.com"]);
});

test("history plays from the cover and puts Jam before the block and heart buttons",async()=>{
  const song={id:12,title:"Song",artist:"Artist",url:"https://youtu.be/0123456789a",time:5};
  const data={"/api/state":{instance:23,rev:1,hist:2,queue:[],notices:[]},
    "/api/history":{instance:23,rev:2,library_rev:1,items:[song,{id:13,title:"Refused",time:6}]},
    "/api/cmd":{ok:true}};
  const {run,get,posts}=await page("panel",data);
  await run("tab='hist'; loadHistory()");
  const [row,refused]=get("hist-list").children;
  assert.equal(refused.children.length,2);
  assert.equal(refused.firstChild.onclick,undefined);
  const [play,,jam,block,heart]=row.children;
  assert.equal(play.lastChild.firstChild.firstChild.href,"#i-play");
  assert.equal(play.lastChild.children.length,1);
  assert.equal(play["aria-label"],"Включить Song");
  assert.equal(jam.firstChild.firstChild.href,"#i-jam");
  assert.equal(jam["aria-haspopup"],"dialog");
  assert.equal(block.firstChild.firstChild.href,"#i-ban");
  assert.equal(heart.firstChild.firstChild.href,"#i-heart");
  await play.onclick();
  assert.deepEqual(posts.shift(),{cmd:"hist_play",instance:23,hid:12});
  data["/api/cmd"]={ok:true,instance:23,search_id:"history",results:[{title:"Similar",url:"https://soundcloud.com/a/b"}]};
  await jam.onclick();
  assert.deepEqual(posts.shift(),{cmd:"hist_jam",instance:23,hid:12});
  assert.equal(get("jam-seed").textContent,"Song · Artist");
  assert.equal(get("jam-found").children.length,1);
  data["/api/cmd"]={ok:true};
  await get("jam-loop").onclick();
  assert.deepEqual(posts.shift(),{cmd:"mix_start",instance:23,search_id:"history"});
});

test("stream history plays from the cover and opens Jam beside the duration",async()=>{
  const state={instance:42,rev:1,notices:[],queue:[],hist:2,airtime_rev:1,lang:"en",
    now:{eid:77,title:"Other",url:"https://youtu.be/abcdefghijk"}};
  const data={"/api/state":state,"/api/history":{instance:42,items:[],rev:2,library_rev:1},
    "/api/cmd":{ok:true,instance:42,sessions:[{id:"one",started:100,count:2,seconds:28,top_tracks:[]}]}};
  const {get,posts,run}=await page("panel",data);
  await run("tab='hist';loadHistory()");
  await get("air-tab").onclick();
  const controls=get("airtime").children.find(r=>r?.classList?.contains("stream-actions"));
  data["/api/cmd"]={ok:true,instance:42,id:"one",tracks:["A","B"].map(title=>({title,time:5,seconds:14,url:"https://soundcloud.com/test/"+title}))};
  controls.lastChild.onclick();
  await new Promise(resolve=>setImmediate(resolve));
  const [play,,,jam]=get("airtime").lastChild.lastChild.children;
  assert.equal(play.title,"Play now");
  assert.match(jam["aria-label"],/Jam.*B$/);
  data["/api/cmd"]={ok:true};
  await play.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"hist_play",instance:42,session:"one",index:1});
  await jam.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"hist_jam",instance:42,session:"one",index:1});
  assert.equal(get("jam-seed").textContent,"B");
});

test("history moderation targets a real history row and keeps the heart last",async()=>{
  const data={"/api/state":{instance:23,rev:1,hist:2,queue:[],notices:[]},
    "/api/history":{instance:23,rev:2,library_rev:1,items:[{id:12,user:"Vera",title:"Song",url:"https://youtu.be/0123456789a",time:5}]},
    "/api/cmd":{ok:true}};
  const {run,get,posts}=await page("panel",data);
  await run("tab='hist'; loadHistory()");
  const row=get("hist-list").firstChild;
  const ban=row.children.find(b=>b?.classList?.contains("stop"));
  await ban.onclick();
  assert.deepEqual(posts[0],{cmd:"bl_add",instance:23,hid:12});
  await run('Studio.restrict("Vera",{instance:23,hid:12})');
  await get("menu-items").firstChild.onclick();
  assert.deepEqual(posts[1],{cmd:"user_ban",instance:23,hid:12,minutes:10});
});

test("ETA updates do not replace the draggable row, and stopping Jam uses its epoch",async()=>{
  const state={instance:33,rev:1,notices:[],queue:[{eid:21,user:"A",kind:"order",eta:71,title:"Song"}],
    mix:{epoch:13,title:"Seed"}};
  const {get,posts,tick}=await page("panel",{"/api/state":state,"/api/cmd":{ok:true}});
  const row=get("queue").firstChild;
  assert.match(row.etaLabel.textContent,/1:11/);
  state.queue[0].eta=69;
  await tick();
  assert.equal(get("queue").firstChild,row);
  assert.match(row.etaLabel.textContent,/1:09/);
  await get("mix-running").lastChild.onclick();
  assert.deepEqual(posts[0],{cmd:"mix_stop",epoch:13,instance:33});
});

test("stream history exports the selected OBS session without sending track URLs",async()=>{
  const state={instance:42,rev:1,notices:[],queue:[],hist:2,airtime_rev:1};
  const data={"/api/state":state,"/api/history":{instance:42,items:[],rev:2,library_rev:1},
    "/api/cmd":{ok:true,streaming:true,instance:42,sessions:[{id:"one",started:100,count:4,seconds:28,top_tracks:[]}]}};
  const {get,posts,run}=await page("panel",data);
  await run("tab='hist';loadHistory()");
  await get("air-tab").onclick();
  const controls=get("airtime").children.find(r=>r?.classList?.contains("stream-actions"));
  data["/api/cmd"]={ok:true,id:"live-one",added:4};
  await controls.firstChild.onclick();
  const op=posts.find(p=>p.cmd==="airtime_save");
  assert.equal(op.session,"one");
  assert.equal(op.instance,42);
  assert.ok(!op.tracks);
});

test("incomplete interaction settings keep valid commands and discard invalid hidden limits",async()=>{
  const command={name:"!next",on:true,access:"followers",follow_days:5,action:"skip",cooldown:5,reply:"",vote_percent:25,vote_min:3};
  const {run,get,posts}=await page("panel",{"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/twitch":{login:"demo",chat_access:true,role_scopes:[]},
    "/api/cmd":{ok:true,instance:22,lists:[],config:{enabled:true,commands:[null,command]}}});
  run('openSheet("social")');
  await new Promise(resolve=>setImmediate(resolve));
  const host=get("extra-tools"),rules=host.children[6];
  assert.equal(rules.children.length,1);
  const opts=rules.firstChild.children[4];
  const select=(el,value)=>{el.value=value;el.onchange();};
  const clear=el=>{el.value="";el.oninput();};
  clear(opts.firstChild.lastChild.lastChild);
  select(opts.firstChild.firstChild.lastChild,"mods");
  clear(opts.children[3].lastChild);
  select(opts.children[1].lastChild,"direct");
  await host.lastChild.lastChild.onclick();
  const {roulette,commands}=posts.at(-1).config;
  assert.equal(roulette.points,false);
  assert.equal(commands[0].name,"!next");
  assert.equal(commands[0].access,"mods");
  assert.equal(commands[0].vote_percent,0);
  assert.ok(!("follow_days" in commands[0]) && !("vote_min" in commands[0]));
  select(opts.children[1].lastChild,"vote");
  clear(opts.children[2].lastChild);
  select(rules.firstChild.children[3].lastChild,"track");
  await host.lastChild.lastChild.onclick();
  const updated=posts.at(-1).config.commands[0];
  assert.equal(updated.action,"track");
  assert.ok(!("vote_percent" in updated) && !("vote_min" in updated));
});

test("chat vote threshold, follower ages and point access save independently",async()=>{
  const {run,get,posts}=await page("panel",{"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/twitch":{login:"demo",chat_access:true,role_scopes:[]},
    "/api/cmd":{ok:true,instance:22,lists:[{id:"l",name:"Songs",length:25}],role_scopes:["moderator:read:followers"]}});
  run('openSheet("social")');
  await new Promise(resolve=>setImmediate(resolve));
  const host=get("extra-tools"),spin=host.children[2],chat=host.children[5],rule=host.children[6].lastChild;
  const select=(el,value)=>{el.value=value;el.onchange();};
  const set=(el,value)=>{el.value=value;el.oninput();};
  select(spin.firstChild,"l");
  spin.children[1].firstChild.checked=true;spin.children[1].firstChild.onchange();
  const access=spin.children[2];
  select(access.firstChild.lastChild,"vip");
  assert.ok(access.lastChild.classList.contains("hidden"));
  const opts=rule.children[4];
  select(opts.firstChild.firstChild.lastChild,"followers");
  assert.ok(!opts.firstChild.lastChild.classList.contains("hidden"));
  set(opts.firstChild.lastChild.lastChild,"14");
  select(opts.children[1].lastChild,"vote");
  assert.equal(opts.children[2].lastChild.value,"25");
  set(opts.children[2].lastChild,"33");set(opts.children[3].lastChild,"4");
  const enable=chat.firstChild.firstChild;
  enable.checked=true;enable.onchange();
  await host.lastChild.lastChild.onclick();
  const {roulette,commands}=posts.at(-1).config;
  assert.equal(roulette.access,"vip");
  assert.equal(roulette.points,true);
  assert.equal(commands[4].access,"followers");
  assert.equal(commands[4].follow_days,14);
  assert.equal(commands[4].vote_percent,33);
  assert.equal(commands[4].vote_min,4);
  assert.match(chat.children[1].textContent,/войдите в Twitch заново/);
});

function mixReportText(node){
  if(node.classList.contains("mix-report-label")) return "";
  return node.children.length?node.children.map(mixReportText).filter(Boolean).join(" \u00b7 "):(node.textContent||"");
}

async function transitionPanel(preview,lang="ru"){
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[],lang,transition_rev:preview?.rev??0},
    "/api/cmd":{ok:true,preview}};
  const {run,get,tick,posts}=await page("panel",data);
  run(`const create=document.createElement, bars=[], lines=[];
    document.createElement=tag=>{
      const el=create(tag);
      if(tag==="canvas") el.getContext=()=>({
        clearRect(){bars.length=lines.length=0;},fillRect(x,y,w,h){if(h>1 && h<el.height)bars.push(h);},
        beginPath(){this.path=[];},lineTo(x,y){this.path.push(y);},
        setLineDash(dash){this.dashed=dash.length>0;},
        stroke(){lines.push({color:this.strokeStyle,path:this.path,dashed:!!this.dashed});}
      });
      return el;
    };
    Studio.settings({crossfade_seconds:0,crossfade_curve:'linear',crossfade_bass:false,crossfade_beat:false});
    openSheet("fade")`);
  await new Promise(resolve=>setImmediate(resolve));
  return {run,get,tick,posts,data,host:get("extra-tools"),graph:()=>JSON.parse(run("JSON.stringify(lines)"))};
}

test("the open transition graph updates only on a new mix and preserves the controls",async()=>{
  const {host,graph,tick,posts,data}=await transitionPanel();
  const preview={rev:1,title_out:"A",title_in:"B",seconds:4,envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]};
  const slider=host.firstChild.lastChild.lastChild;
  slider.value=700;slider.oninput();
  const update=async patch=>{
    data["/api/state"]={...data["/api/state"],...patch};
    await tick();
    await new Promise(resolve=>setImmediate(resolve));
  };
  assert.match(host.lastChild.textContent,/После первого сведения/);
  data["/api/cmd"]={ok:true,preview};
  await update({transition_rev:1,now:{eid:3,session:3,title:"B"}});
  assert.equal(graph().length,2);
  assert.equal(host.children[5].firstChild.textContent,"B");
  await update({now:{eid:3,session:4,title:"B"}});
  await update({now:{eid:4,session:5,title:"C"}});
  assert.equal(posts.filter(p=>p.cmd==="transition_preview").length,2);
  data["/api/cmd"]={ok:true,preview:{...preview,rev:2,title_in:"D",bass:true}};
  await update({transition_rev:2});
  assert.equal(graph().length,4);
  assert.equal(host.children[5].firstChild.textContent,"D");
  assert.equal(host.firstChild.lastChild.lastChild,slider);
  assert.equal(Number(slider.value),700);
  const smart=host.children[2].firstChild.firstChild;
  smart.checked=true;smart.onchange();
  assert.equal(host.children[5].firstChild.textContent,"D");
});

test("late transition previews cannot replace a newer mix or a restarted player's empty graph",async()=>{
  const {host,tick,posts,data,run}=await transitionPanel();
  const preview={seconds:4,envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]};
  const update=async (transition_rev,instance=22)=>{
    data["/api/state"]={...data["/api/state"],transition_rev,instance};
    await tick();
    await new Promise(resolve=>setImmediate(resolve));
  };
  let release;
  data["/api/cmd"]=new Promise(resolve=>{release=resolve;});
  await update(1);
  data["/api/cmd"]={ok:true,preview:{...preview,rev:2,title_in:"Latest"}};
  await update(2);
  release({ok:true,preview:{...preview,rev:1,title_in:"Old"}});
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(host.children[5].firstChild.textContent,"Latest");
  data["/api/cmd"]=new Promise(resolve=>{release=resolve;});
  await update(3);
  data["/api/cmd"]={ok:true,preview:null};
  await update(0,23);
  assert.equal(run("sheet.open"),false);
  run('openSheet("fade")');
  release({ok:true,preview:{...preview,rev:3,title_in:"Previous session"}});
  await new Promise(resolve=>setImmediate(resolve));
  assert.match(host.lastChild.textContent,/После первого сведения/);
  run("sheet.close()");
  await update(1,23);
  assert.equal(posts.filter(p=>p.cmd==="transition_preview").length,5);
});

test("the last transition keeps its recorded curves and a shared amplitude scale",async()=>{
  const preview={style:"release",bass:false,seconds:4,incoming:[.2],outgoing:[.8],intro:1.26,outro:.8,
    envelope:[[1,0,1,0,0,0],[.5,.5,.5,.5,0,0],[0,1,0,1,0,0]]};
  const {run,get,host,graph}=await transitionPanel(preview);
  assert.equal(host.firstChild.firstChild.firstChild.checked,true);
  const duration=host.firstChild.lastChild.lastChild;
  assert.equal(Number(duration.value),5000);
  assert.equal(Number(duration.max),5000);
  duration.value=600;duration.oninput();
  assert.equal(get("fade-badge").textContent,"0,6 с");
  const quick=host.firstChild.firstChild.firstChild;
  quick.checked=false;quick.onchange();
  assert.equal(host.firstChild.firstChild.firstChild.checked,false);
  assert.equal(get("fade-badge").textContent,"Выкл.");
  const enabled=host.children[2].firstChild.firstChild;
  assert.equal(run("bars[0]/bars[1]"),4);
  const recorded=graph();
  assert.deepEqual(recorded.map(l=>l.color),["#7bcbff","#7bcbff"]);
  assert.ok(Math.abs(recorded[0].path[1]-448*.264)<1e-6);
  enabled.checked=true;enabled.onchange();
  assert.equal(get("fade-badge").textContent,"Авто");
  assert.equal(host.children[2].firstChild.firstChild.checked,true);
  assert.equal(host.children.length,7);
  assert.equal(host.firstChild.firstChild.firstChild.checked,false);
  assert.deepEqual(graph(),recorded);
  assert.doesNotMatch(mixReportText(host.children[6]),/Бас|Сила фильтра|темп/i);
  assert.match(mixReportText(host.children[6]),/ранний вход на затухании · конец −0,8\sс · начало −1,3\sс/);
});

test("the transition graph keeps all six recorded channels when Smart crossfade changes",async()=>{
  const envelope=[[1,0,1,0,0,.7],[.79,.37,.53,.23,.17,.41],[0,1,0,1,1,0]];
  const {host,graph}=await transitionPanel({curve:"auto",style:"highpass",bass:true,seconds:5,tempo_ratio:.933,envelope});
  const recorded=graph();
  assert.deepEqual(recorded.map(l=>l.dashed),[false,false,true,false,false,true]);
  for(const [i,column] of [2,0,4,3,1,5].entries()){
    const y=448*(i<3?.264:.736);
    assert.deepEqual(recorded[i].path,envelope.map(row=>y+448*(.18-.36*row[column])));
  }
  const legend=mixReportText(host.children[6]);
  assert.match(legend,/Бас.*Сила фильтра/);
  assert.match(legend,/перекрытие с ВЧ-фильтрами/);
  assert.match(legend,/темп на выходе -6,7\s*%/);
  const smart=host.children[2].firstChild.firstChild;
  smart.checked=true;smart.onchange();
  assert.deepEqual(graph(),recorded);
  assert.equal(mixReportText(host.children[6]),legend);
});

test("a boosted entrance shares the gain scale but leaves filters at full height",async()=>{
  const envelope=[[1,0,1,0,0,1],[.6,1.3,.4,.1,0,0],[0,2,0,2,1,0]];
  const {host,graph}=await transitionPanel({style:"overlap",seconds:8.73,bass:true,level_db:6,recovery_seconds:8,envelope});
  const lines=graph();
  assert.ok(Math.abs(lines[1].path[0]-448*.264)<1e-6);
  assert.ok(Math.abs(lines[4].path[2]-448*(.736-.18))<1e-6);
  assert.ok(Math.abs(lines[5].path[0]-448*(.736-.18))<1e-6);
  assert.match(mixReportText(host.lastChild),/НЧ-фильтром на входе и ВЧ-фильтром на выходе.*вход \+6\sдБ · возврат за 8\sс/);
});

test("the vocal handoff reports the actual overlap and both cuts",async()=>{
  const preview={style:"lead",seconds:3.78,bass:true,matched:false,intro:8.97,outro:4.96,
    envelope:[[1,0,1,0,0,1],[.6,.9,.4,.7,.2,0],[0,1,0,1,1,0]]};
  const {host,graph}=await transitionPanel(preview);
  assert.equal(graph().length,6);
  assert.match(mixReportText(host.lastChild),/3,8\sс · затухание до вокала · конец −5\sс · начало −9\sс/);
  assert.doesNotMatch(mixReportText(host.lastChild),/ритм совпал|возврат/);
  const en=await transitionPanel(preview,"en");
  assert.match(mixReportText(en.host.lastChild),/fade before the vocal/);
});

test("the latest mix explains processing and distinguishes the soft release from a hard stop",async()=>{
  const report={style:"lead",seconds:4.56,tail_seconds:.76,vocal_after:3.8,volume_mode:"lead",eq_mode:"lead",
    filter_mode:"low_in_high_out",bass:true,envelope:[[1,0,1,0,0,1],[0,1,0,1,1,0]]};
  const {host}=await transitionPanel(report);
  assert.match(mixReportText(host.lastChild),/тихий хвост после входа вокала 0,8\sс.*смена баса до вокала.*НЧ-фильтр на входе, ВЧ на выходе/);
  assert.doesNotMatch(mixReportText(host.lastChild),/затухание до вокала|луп|эхо/);
  const fx={...report,style:"smooth",volume_mode:"build",eq_mode:"three_band",filter_mode:null,tail_seconds:null,effect:"echo_three_quarter_fade"};
  const english=await transitionPanel({...fx,contour_db:2.37},"en");
  assert.match(mixReportText(english.host.lastChild),/build and quick exit · three-band fade · echo ¾ with fade/);
  assert.match(mixReportText(english.host.lastChild),/combined gain adjustment up to 2\.4\sdB/);
  const carry=await transitionPanel({...fx,volume_mode:"carry",eq_mode:"late",effect:null});
  assert.match(mixReportText(carry.host.lastChild),/первый трек поддерживает тихое вступление · смена баса ближе к концу/);
  const drums={...fx,style:"drums",volume_mode:"drums",eq_mode:"late",filter_mode:"high_both",effect:null};
  assert.match(mixReportText((await transitionPanel(drums)).host.lastChild),/плавная смена по ударам барабана · смена баса ближе к концу/);
  assert.match(mixReportText((await transitionPanel(drums,"en")).host.lastChild),/drum-aligned crossfade/);
  const phrase={...drums,style:"phrase",volume_mode:"phrase"};
  const balanced={...fx,balance_db:3.74};
  const faded={...phrase,rhythmic_exit:true,outro:10.27};
  assert.match(mixReportText((await transitionPanel(faded)).host.lastChild),/выход по ритму до затухания, конец −10,3\sс/);
  assert.match(mixReportText((await transitionPanel(faded,"en")).host.lastChild),/beat exit before fade, outro −10\.3\ss/);
  assert.match(mixReportText((await transitionPanel(balanced)).host.lastChild),/раздельная коррекция до 3,7\sдБ/);
  assert.match(mixReportText((await transitionPanel(balanced,"en")).host.lastChild),/individual gain adjustment up to 3\.7\sdB/);
  assert.match(mixReportText((await transitionPanel(phrase)).host.lastChild),/длинное сведение по ритму/);
  const entry={...fx,intro:10.07,musical_entry:true};
  assert.match(mixReportText((await transitionPanel(entry)).host.lastChild),/вход по ритму с 10,1\sс/);
  assert.match(mixReportText((await transitionPanel(entry,"en")).host.lastChild),/rhythmic entry at 10\.1\ss/);
  const loop=await transitionPanel({...fx,effect:null,loop_beats:4,filter_mode:"high_in_low_out"});
  assert.match(mixReportText(loop.host.lastChild),/трёхполосное затухание · ВЧ-фильтр на входе, НЧ на выходе · луп на 4 доли/);
  const unknown=await transitionPanel({...fx,effect:"delay_fake",volume_mode:"constructor",loop_beats:5,contour_db:"oops"});
  assert.doesNotMatch(mixReportText(unknown.host.lastChild),/функция|function|delay_fake|луп|undefined|коррекция/);
});

test("musical cue distinguishes pickup offset from the actual drop",async()=>{
  const report={seconds:4,bass:true,matched:true,intro:18,entry_section:"drop",cue_at:20,
    musical_entry:true,envelope:[[1,0,1,0,0,0],[.7,.7,.5,.5,0,0],[0,1,0,1,0,0]]};
  const {host}=await transitionPanel(report,"en");
  assert.match(mixReportText(host.lastChild),/Musical cue/);
  assert.match(mixReportText(host.lastChild),/Start 0:18\.0.*Drop \/ bass entrance.*0:20\.0/);
  const stale=await transitionPanel({...report,cue_at:25},"en");
  assert.doesNotMatch(mixReportText(stale.host.lastChild),/Musical cue|Drop \/ bass entrance/);
});

test("the spectral graph shows separate mid and high curves",async()=>{
  const report={seconds:4,bass:true,matched:true,volume_mode:"spectral",eq_mode:"three_band",foreground_release:true,
    envelope:[[1,0,1,0,0,0,1,0,1,0],[1,1,0,1,0,0,.7,.7,.5,.5],[0,1,0,1,0,0,0,1,0,1]]};
  const {host}=await transitionPanel(report,"en");
  assert.match(mixReportText(host.lastChild),/Mids.*Highs/);
  assert.match(mixReportText(host.lastChild),/spectral blend/);
  assert.match(mixReportText(host.lastChild),/Soft foreground release/);
  const cutoff=await transitionPanel({...report,filter_curve:"cutoff"},"en");
  assert.match(mixReportText(cutoff.host.lastChild),/Cutoff sweep/);
});

test("mix report groups actual colored curves, status and metrics",async()=>{
  const report={seconds:6.8,bass:true,matched:true,bass_focus:true,spectral_mix:"bass",volume_mode:"smooth",
    eq_mode:"middle",filter_mode:"low_both",tempo_ratio:1.037,outro:4.1,
    envelope:[[1,0,1,0,0,1,1,0,1,0],[0,1,0,1,1,0,0,1,0,1]]};
  const {host}=await transitionPanel(report);
  const card=host.lastChild, legend=card.children[0], status=card.children[1];
  assert.ok(card.classList.contains("mix-report"));
  assert.deepEqual(legend.children.map(item=>item.lastChild.textContent),["\u0413\u0440\u043e\u043c\u043a\u043e\u0441\u0442\u044c","\u0411\u0430\u0441","\u0421\u0435\u0440\u0435\u0434\u0438\u043d\u0430","\u0412\u0435\u0440\u0445\u0438","\u0421\u0438\u043b\u0430 \u0444\u0438\u043b\u044c\u0442\u0440\u0430"]);
  for(const [index,color] of ["volume","bass","mids","highs","filter"].entries()){
    assert.ok(legend.children[index].firstChild.classList.contains(color));
    assert.equal(legend.children[index].firstChild.getAttribute("aria-hidden"),"true");
  }
  assert.equal(status.firstChild.textContent,"\u041f\u043e\u0441\u043b\u0435\u0434\u043d\u0438\u0439 \u043f\u0435\u0440\u0435\u0445\u043e\u0434");
  assert.match(status.lastChild.textContent,/6,8\s\u0441/);
  assert.deepEqual(card.children.slice(2).map(group=>group.firstChild.textContent),["\u0421\u0432\u0435\u0434\u0435\u043d\u0438\u0435","\u041e\u0441\u043e\u0431\u0435\u043d\u043d\u043e\u0441\u0442\u0438","\u041a\u043e\u0440\u0440\u0435\u043a\u0446\u0438\u044f","\u0413\u0440\u0430\u043d\u0438\u0446\u044b"]);
  assert.match(mixReportText(card),/\u0447\u0451\u0442\u043a\u0430\u044f \u0441\u043c\u0435\u043d\u0430 \u0431\u0430\u0441\u0430.*\u0440\u0438\u0442\u043c \u0441\u043e\u0432\u043f\u0430\u043b.*\u0442\u0435\u043c\u043f \u043d\u0430 \u0432\u044b\u0445\u043e\u0434\u0435 \+3,7\s*%.*\u043a\u043e\u043d\u0435\u0446 \u22124,1\s\u0441/);
  const cutoff=await transitionPanel({...report,filter_curve:"cutoff"},"en");
  assert.ok(cutoff.host.lastChild.firstChild.children.some(item=>item.lastChild.textContent==="Cutoff position"));
  const description=root=>root.children.find(el=>el.classList?.contains("mix-plot")).getAttribute("aria-label");
  assert.match(description(host),/пунктир — сила фильтра/);
  assert.match(description(cutoff.host),/dashes show cutoff position/);
  assert.doesNotMatch(description(cutoff.host),/filter strength/);
  const minimal=await transitionPanel({seconds:3,envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]},"en");
  assert.deepEqual(minimal.host.lastChild.firstChild.children.map(item=>item.lastChild.textContent),["Volume"]);
  assert.doesNotMatch(description(minimal.host),/dashes show/);
  assert.equal(minimal.host.lastChild.children.length,2);
});

test("a one-sided filter only draws on its track, with translated style and tempo",async()=>{
  const envelope=[[1,0,1,0,0,0],[0,1,0,1,.9,0]];
  const {host,graph}=await transitionPanel({style:"build",bass:false,seconds:4,tempo_ratio:1.04,envelope},"en");
  assert.deepEqual(graph().map(l=>l.dashed),[false,true,false]);
  assert.match(mixReportText(host.children[6]),/Filter strength.*build and low-pass exit.*outgoing tempo \+4%/);
  assert.doesNotMatch(mixReportText(host.children[6]),/bass/);
  const low=await transitionPanel({style:"lowpass",bass:true,seconds:4,tempo_ratio:1,envelope});
  assert.match(mixReportText(low.host.children[6]),/перекрытие с НЧ-фильтрами/);
  assert.doesNotMatch(mixReportText(low.host.children[6]),/темп/);
});

test("smart mode has one switch and never fabricates a graph before the first mix",async()=>{
  const {host,graph,get}=await transitionPanel();
  const smart=host.children[2].firstChild.firstChild;
  smart.checked=true;smart.onchange();
  assert.equal(graph().length,0);
  assert.match(host.lastChild.textContent,/После первого сведения/);
  const [toggleRow,description,upcoming]=host.children[2].children;
  assert.equal(toggleRow.firstChild.checked,true);
  assert.match(description.textContent,/Luma выбирает длительность/);
  assert.equal(description.children.length,0);
  assert.equal(upcoming.textContent,"Показать текущую схему");
  assert.equal(typeof upcoming.onclick,"function");
  const toggle=host.children[2].firstChild.firstChild;
  toggle.checked=false;toggle.onchange();
  assert.equal(get("fade-badge").textContent,"5 с");
  assert.equal(Number(host.firstChild.lastChild.lastChild.value),5000);
});

test("a saved mix offers a one-click crossfade even after restarting the player",async()=>{
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[],crossfade_seconds:0},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Work",smart_mix:true,tracks:[{url:"a"},{url:"b"}]}]},
    "/api/harmonic":{state:"idle"},
    "/api/settings":{ok:true}};
  const {get,run,posts}=await page("panel",data);
  await run("openPlaylist('x')");
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(posts,[]);
  assert.equal(get("mix-order").firstChild.firstChild["aria-checked"],"true");
  await get("mix-order").lastChild.lastChild.onclick();
  assert.deepEqual(posts,[{instance:22,crossfade_seconds:5}]);
});

test("Smart mix shows precise progress, local finish time and a stable cancel button",async()=>{
  const res={state:"running",pid:"x",job:4,total:424,processed:1,eta_seconds:720};
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Work",tracks:[{url:"a"},{url:"b"}]}]},
    "/api/harmonic":res,"/api/cmd":{ok:true,state:"cancelled",pid:"x",job:4}};
  const {get,run,timers,posts}=await page("panel",data);
  run("Date.now=()=>new Date(2026,1,1,23,55,0).getTime()");
  await run("openPlaylist('x')");
  await new Promise(resolve=>setImmediate(resolve));
  const host=get("mix-order"), controls=host.firstChild, cancel=controls.lastChild;
  const summary=controls.firstChild.firstChild, bar=controls.firstChild.lastChild;
  assert.equal(summary.lastChild.textContent,"0,2%");
  assert.equal(Number(bar.max),424);
  assert.equal(Number(bar.value),1);
  assert.match(host.lastChild.lastChild.textContent,/00:07/);
  assert.match(host.lastChild.lastChild.textContent,/12 мин/);
  res.processed=423;res.eta_seconds=4;
  timers.get(1000)();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(controls.lastChild,cancel);
  assert.equal(summary.lastChild.textContent,"99,8%");
  assert.equal(Number(bar.value),423);
  assert.match(host.lastChild.lastChild.textContent,/4 с/);
  res.processed=424;
  timers.get(1000)();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(summary.firstChild.textContent,"Умный микс");
  assert.equal(host.lastChild.lastChild.textContent,"Собираем микс…");
  await cancel.onclick();
  assert.equal(posts.at(-1).cmd,"harmonic_cancel");
  assert.match(host.lastChild.textContent,/отменён/);
  assert.ok(!timers.has(1000));
});

test("a stale mix poll cannot restore a canceled job or cancel another playlist",async()=>{
  const res={state:"running",pid:"x",job:4,total:424,processed:0,eta_seconds:null};
  const list=id=>({id,name:id,tracks:[{url:"a"},{url:"b"}]});
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[list("x"),list("y")]},
    "/api/harmonic":res,"/api/cmd":{ok:true,state:"cancelled",pid:"x",job:4}};
  const {get,run,timers,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('y')");await wait();
  const host=get("mix-order");
  assert.equal(host.firstChild.lastChild.textContent,"Открыть");
  await host.firstChild.lastChild.onclick();await wait();
  assert.equal(run("viewPl"),"x");
  assert.match(host.lastChild.lastChild.textContent,/Оцениваем/);
  const cancel=host.firstChild.lastChild;
  let release;
  data["/api/harmonic"]=new Promise(resolve=>{release=resolve;});
  timers.get(1000)();await wait();
  const pending=cancel.onclick();cancel.onclick();await pending;
  release(res);await wait();
  assert.deepEqual(posts.map(p=>p.cmd),["harmonic_plan","harmonic_cancel"]);
  assert.equal(posts[0].pid,"y");
  assert.match(host.lastChild.textContent,/отменён/);
  assert.ok(!timers.has(1000));
});

function busyAlbumFixture(){
  const tracks=[{url:"a"},{url:"b"},{url:"c"}];
  const library=(rev,on)=>({rev,active:"x",blacklist:[],lists:[
    {id:"x",name:"Ready",smart_mix:on,tracks},
    {id:"y",name:"Busy",tracks:[{url:"d"},{url:"e"}]}]});
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":library(3,false),"/api/harmonic":{state:"running",pid:"y",job:4,total:2,processed:1},
    "/api/cmd":{ok:true,total:3,cached:2,new_scans:0,can_mix_saved:true,saved_only:true}};
  return {data,library};
}

test("a busy scanner allows an album with measurements only in the shared index",async()=>{
  const {data,library}=busyAlbumFixture();
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const host=get("mix-order"),toggle=host.firstChild.firstChild;
  assert.equal(toggle.role,"switch");
  assert.equal(toggle.disabled,false);
  assert.match(host.lastChild.textContent,/сохранённые замеры/);
  timers.get(1000)();await wait();
  assert.deepEqual(posts,[{cmd:"harmonic_plan",instance:22,pid:"x",scope:"all"}]);
  // The other scan completed just before the click. Keep the promise
  // to use only saved measurements even if the scanner is now idle.
  data["/api/harmonic"]={state:"idle"};
  data["/api/library"]=library(4,true);
  data["/api/cmd"]={ok:true,state:"done",pid:"x",result_pid:"x"};
  await toggle.onclick();await wait();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_start",instance:22,pid:"x",saved_only:true});
  assert.equal(host.firstChild.firstChild["aria-checked"],"true");
});

test("another album's late error cannot replace the local Mix status",async()=>{
  const {data}=busyAlbumFixture();
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const host=get("mix-order");
  assert.match(host.lastChild.textContent,/сохранённые замеры/);
  data["/api/harmonic"]={state:"error",pid:"y",job:4,error:"Error in Y"};
  timers.get(1000)();await wait();
  assert.doesNotMatch(host.lastChild.textContent,/Error in Y/);
  assert.match(host.lastChild.textContent,/Анализ сохранит порядок/);
  assert.equal(host.firstChild.firstChild.disabled,false);
  assert.ok(!timers.has(1000));
  data["/api/cmd"]={ok:false,error:"Error in X"};
  await host.firstChild.firstChild.onclick();await wait();
  assert.equal(host.lastChild.textContent,"Error in X");
  assert.deepEqual(posts.map(p=>[p.cmd,p.pid]),[["harmonic_plan","x"],["harmonic_start","x"]]);
});

test("browsing large albums keeps one pending estimate and only the latest selection",async()=>{
  const lists=["x","y","z"].map(id=>({id,name:id,tracks:Array.from({length:51},(_,i)=>({url:id+i,duration:200}))}));
  let release;
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists},"/api/harmonic":{state:"idle"},
    "/api/cmd":new Promise(resolve=>{release=resolve;})};
  const {get,run,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  const open=async id=>{await run("openPlaylist('"+id+"')");await wait();};
  await open("x");await open("y");await open("x");
  assert.deepEqual(posts.map(p=>p.pid),["x"]);
  release({ok:true,total:51,new_scans:1,eta_low:1,eta_high:10});await wait();
  const help=()=>get("mix-order").firstChild.lastChild.lastChild.textContent;
  assert.match(help(),/1 нов/);
  assert.equal(posts.length,1);
  data["/api/cmd"]=new Promise(resolve=>{release=resolve;});
  await open("y");await open("x");await open("z");
  assert.deepEqual(posts.map(p=>p.pid),["x","y"]);
  data["/api/cmd"]={ok:true,total:51,new_scans:2,eta_low:1,eta_high:10};
  release({ok:true,total:51,new_scans:3,eta_low:1,eta_high:10});await wait();
  assert.deepEqual(posts.map(p=>p.pid),["x","y","z"]);
  assert.ok(posts.every(p=>p.cmd==="harmonic_plan"));
  assert.match(help(),/2 нов/);
});

test("a stalled album estimate releases the next visible draft on timeout",async()=>{
  const lists=["x","y"].map(id=>({id,name:id,tracks:Array.from({length:60},(_,i)=>({url:id+i,duration:200}))}));
  const calls=[],data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists},"/api/harmonic":{state:"idle"}};
  const {get,run,timers}=await page("panel",data,{fetch:async(url,opt)=>{
    if(url!=="/api/cmd")return {ok:true,json:async()=>data[url]};
    const body=JSON.parse(opt.body);
    calls.push({body,signal:opt.signal});
    if(body.pid==="x")return new Promise((_,reject)=>opt.signal.addEventListener("abort",()=>reject(Error("timeout"))));
    return {ok:true,json:async()=>({ok:true,total:16,new_scans:0})};
  }});
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  await run("openPlaylist('y')");await wait();
  const controls=get("mix-order").firstChild,draft=controls.lastChild.firstChild.lastChild.lastChild;
  draft.value="16";draft.onchange();await wait();
  assert.equal(calls.length,1);
  timers.get(5000)();await wait();
  assert.ok(calls[0].signal.aborted);
  assert.deepEqual(calls.map(c=>c.body.scope),["60","16"]);
  assert.ok(calls.every(c=>c.body.cmd==="harmonic_plan"));
  assert.equal(controls.firstChild.disabled,false);
  assert.match(controls.lastChild.lastChild.textContent,/16 \/ 60/);
});

test("a saved prefix reuses the pending estimate and refreshes it when the scanner frees up",async()=>{
  const tracks=Array.from({length:120},(_,i)=>({url:String(i),duration:200}));
  let release;
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"y",blacklist:[],lists:[{id:"x",name:"Long",tracks},{id:"y",name:"Busy",tracks:[{url:"a"},{url:"b"}]}]},
    "/api/harmonic":{state:"running",pid:"y",job:7,total:2,processed:1},
    "/api/cmd":new Promise(resolve=>{release=resolve;})};
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  assert.equal(posts.length,1);
  release({ok:true,total:100,cached:3,new_scans:0,can_mix_saved:true,saved_only:true});await wait();
  const controls=get("mix-order").firstChild;
  assert.equal(controls.firstChild.role,"switch");
  assert.equal(controls.firstChild.disabled,false);
  assert.match(controls.lastChild.lastChild.textContent,/100 \/ 120.*Без новых замеров/);
  assert.doesNotMatch(controls.lastChild.lastChild.textContent,/до 0/);
  assert.equal(posts.length,1);
  data["/api/harmonic"]={state:"idle"};
  data["/api/cmd"]={ok:true,total:100,cached:3,new_scans:97,eta_low:12,eta_high:120};
  timers.get(1000)();await wait();
  assert.equal(posts.length,2);
  assert.match(controls.lastChild.lastChild.textContent,/100 \/ 120.*97 нов/);
  await controls.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_start",instance:22,pid:"x",scope:"100",expected_total:100});
});

test("a saved-only estimate stays binding if the delayed status already reports idle",async()=>{
  const tracks=Array.from({length:60},(_,i)=>({url:String(i),duration:200}));
  let release;
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Select",tracks}]},
    "/api/harmonic":new Promise(resolve=>{release=resolve;}),
    "/api/cmd":{ok:true,total:60,cached:3,new_scans:0,can_mix_saved:true,saved_only:true}};
  const {get,run,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  release({state:"idle"});await wait();
  const controls=get("mix-order").firstChild;
  assert.match(controls.lastChild.lastChild.textContent,/Без новых замеров/);
  data["/api/cmd"]={ok:true,state:"running",pid:"x",job:8,total:60,processed:0};
  await controls.firstChild.onclick();
  assert.equal(posts.at(-1).saved_only,true);
});

test("a late busy estimate cannot strand a disabled mix after the scanner goes idle",async()=>{
  const tracks=Array.from({length:60},(_,i)=>({url:String(i),duration:200}));
  let release;
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Select",tracks}]},
    "/api/harmonic":{state:"idle"},
    "/api/cmd":new Promise(resolve=>{release=resolve;})};
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  release({ok:true,total:60,cached:1,new_scans:0,can_mix_saved:false,saved_only:true});await wait();
  const controls=get("mix-order").firstChild;
  assert.equal(controls.firstChild.disabled,true);
  data["/api/cmd"]={ok:true,total:60,cached:1,new_scans:59,eta_low:12,eta_high:120};
  timers.get(1000)?.();await wait();
  assert.equal(controls.firstChild.disabled,false);
  assert.deepEqual(posts.map(p=>p.cmd),["harmonic_plan","harmonic_plan"]);
  assert.match(controls.lastChild.lastChild.textContent,/59 нов/);
});

test("a new measurement in the same list can unlock a saved mix during the same busy job",async()=>{
  const tracks=Array.from({length:60},(_,i)=>({url:String(i),duration:200}));
  const library=(rev,items)=>({rev,active:"x",blacklist:[],lists:[
    {id:"x",name:"Long",tracks:items},{id:"y",name:"Busy",tracks:[{url:"a"},{url:"b"}]}]});
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":library(3,tracks),"/api/harmonic":{state:"running",pid:"y",job:7,total:2,processed:1},
    "/api/cmd":{ok:true,total:60,cached:1,new_scans:0,can_mix_saved:false,saved_only:true}};
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const controls=get("mix-order").firstChild;
  assert.equal(controls.lastChild.textContent,"Открыть");
  data["/api/library"]=library(4,tracks.map((row,i)=>i<2?{...row,mix_intro:0,mix_bpm:121}:row));
  data["/api/cmd"]={ok:true,total:60,cached:2,new_scans:0,can_mix_saved:true,saved_only:true};
  await run("loadLibrary()");await wait();
  timers.get(1000)();await wait();
  assert.equal(posts.length,2);
  assert.equal(controls.firstChild.role,"switch");
  assert.equal(controls.firstChild.disabled,false);
  data["/api/cmd"]={ok:true,state:"done",pid:"x",result_pid:"x"};
  await controls.firstChild.onclick();
  const start=posts.find(p=>p.cmd==="harmonic_start");
  assert.deepEqual(start,{cmd:"harmonic_start",instance:22,pid:"x",scope:"60",expected_total:60,saved_only:true});
});

test("a measured playlist can switch its own mix on and off during another scan",async()=>{
  const tracks=[{url:"a",mix_bpm:121,mix_intro:0},{url:"b"},{url:"c",mix_bpm:120,mix_outro:0}];
  const library=(rev,on)=>({rev,active:"x",blacklist:[],lists:[
    {id:"x",name:"Ready",smart_mix:on,tracks:on?[tracks[0],tracks[2],tracks[1]]:tracks},
    {id:"y",name:"Busy",tracks:[{url:"d"},{url:"e"}]}]});
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":library(3,false),"/api/harmonic":{state:"running",pid:"y",job:4,total:2,processed:1},
    "/api/cmd":{ok:true,total:3,cached:2,new_scans:0,can_mix_saved:true,saved_only:true}};
  const {get,run,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const toggle=()=>get("mix-order").firstChild.firstChild;
  assert.equal(toggle().role,"switch");
  assert.equal(toggle().disabled,false);
  assert.match(get("mix-order").lastChild.textContent,/сохранённые замеры/);
  data["/api/library"]=library(4,true);
  data["/api/cmd"]={ok:true,state:"done",pid:"x",result_pid:"x"};
  await toggle().onclick();await wait();
  assert.equal(toggle()["aria-checked"],"true");
  // The restored list asks for its own estimate after the off response.
  data["/api/cmd"]={ok:true,total:3,cached:2,new_scans:0,can_mix_saved:true,saved_only:true};
  data["/api/library"]=library(5,false);
  await toggle().onclick();await wait();
  assert.equal(toggle()["aria-checked"],"false");
  assert.equal(toggle().disabled,false);
  assert.deepEqual(posts,[{cmd:"harmonic_plan",instance:22,pid:"x",scope:"all"},
    {cmd:"harmonic_start",instance:22,pid:"x",saved_only:true},{cmd:"harmonic_off",instance:22,pid:"x"},
    {cmd:"harmonic_plan",instance:22,pid:"x",scope:"all"}]);
  await run("openPlaylist('y')");await wait();
  assert.equal(get("mix-order").firstChild.firstChild.firstChild.lastChild.textContent,"50%");
});

test("smart ordering is opt-in and targets the exact source playlist",async()=>{
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Work",tracks:[{url:"a"},{url:"b"}]}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":{ok:true,state:"running",job:4,total:2,processed:0}};
  const {get,run,posts}=await page("panel",data);
  await run("openPlaylist('x')");
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(posts,[]);
  const controls=get("mix-order").firstChild;
  assert.equal(controls.children.length,2);
  assert.equal(controls.firstChild.role,"switch");
  assert.equal(controls.firstChild["aria-checked"],"false");
  await controls.firstChild.onclick();
  assert.deepEqual(posts[0],{cmd:"harmonic_start",instance:22,pid:"x"});
  await controls.lastChild.onclick();
  assert.equal(posts[1].cmd,"harmonic_cancel");
  assert.equal(posts[1].job,4);
});

test("Auto uses the main player, follows its clock and ignores stale responses",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url.toUpperCase(),mix_bpm:120,duration:90}));
  const current={...tracks[1],playlist_id:"p",kind:"playlist",eid:17,elapsed:20};
  const data={"/api/state":{instance:5,rev:1,now:current,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Live",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"}};
  const calls=[], clips=[];
  class Clip {
    constructor(src){this.src=src;this.currentTime=0;this.paused=true;clips.push(this);}
    pause(){this.paused=true;this.onpause?.();}
    play(){this.paused=false;this.onplay?.();return Promise.resolve();}
    removeAttribute(){this.src="";}
    load(){}
  }
  const task=()=>new Promise(resolve=>setImmediate(resolve));
  const {get,run,timers}=await page("panel",data,{Audio:Clip,fetch:async(url,opt)=>{
    if(url!=="/api/cmd")return {ok:true,json:async()=>data[url]};
    return new Promise(send=>calls.push({body:JSON.parse(opt.body),signal:opt.signal,
      finish:json=>send({ok:true,json:async()=>json})}));
  }});
  await run("openPlaylist('p')");
  const list=get("pl-tracks"),rail=get("pair-rail");
  assert.equal(list.children.length,3);
  assert.equal(list.children[1].pairButton["aria-pressed"],"true");
  timers.get(250)();
  assert.deepEqual(calls[0].body,{cmd:"mix_preview",pid:"p",instance:5,index:1,from:"b",to:"c",auto:true});
  list.firstChild.pairButton.onclick();
  assert.ok(calls[0].signal.aborted);
  assert.deepEqual(calls[1].body,{cmd:"play_transition",pid:"p",instance:5,index:0,from:"a",to:"b",auto:false});
  const result={ok:true,eid:18,preview:{seconds:4,join:83,before:3,after:3,volume_mode:"phrase",filter_mode:"low_in",
    tone_match:true,envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]}};
  const updated=[{...tracks[0],artist:"Verified"},{...tracks[1],title:"New title"},tracks[2]];
  data["/api/library"]={rev:2,active:"p",blacklist:[],lists:[{id:"p",name:"Live",tracks:updated,smart_mix:true}]};
  await run("loadLibrary()");
  assert.match(mixReportText(rail.firstChild),/New title/);
  assert.equal(list.firstChild.pairButton["aria-pressed"],"true");
  assert.ok(!calls[1].signal.aborted);
  const thumbnails=[0,2].map(i=>rail.lastChild.children[i].firstChild);
  calls[1].finish(result);calls[0].finish(result);await task();
  assert.ok([0,2].every((i,j)=>rail.lastChild.children[i].firstChild===thumbnails[j]));
  assert.equal(clips.length,0);
  assert.ok(rail.lastChild.children.some(row=>row.lastChild?.textContent?.includes("по тембру")));
  run("S.now.url='a';S.now.eid=18;S.now.elapsed=82;MixPreview.state(S)");
  assert.equal(list.firstChild.pairButton["aria-pressed"],"true");
  assert.match(rail.lastChild.children[3].firstChild.textContent,/0:02/);
  run("S.paused=true;MixPreview.state(S)");
  assert.ok(!list.firstChild.pairButton.classList.contains("listening"));
  run("S.now.url='c';S.now.eid=19;MixPreview.state(S)");
  assert.equal(list.lastChild.pairButton["aria-pressed"],"true");
  list.lastChild.pairButton.onclick();
  assert.equal(calls[2].body.to,"a");
  run("setDetail(false)");
  calls[2].finish(result);await task();
  assert.ok(!calls[2].signal.aborted);
  assert.equal(clips.length,0);
  assert.ok(rail.classList.contains("hidden"));
  assert.deepEqual(calls.map(x=>x.body.cmd),["mix_preview","play_transition","play_transition"]);
});

test("a passive album graph follows late track labels without reopening a ready pair",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url,duration:90,row_id:url+"-1"}));
  const list=(rev,tracks)=>({rev,active:"p",blacklist:[],lists:[{id:"p",name:"Live",tracks,smart_mix:true}]});
  const data={"/api/state":{instance:5,rev:1,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":list(1,tracks),"/api/harmonic":{state:"idle"}};
  const calls=[];
  const {get,run,timers}=await page("panel",data,{fetch:async(url,opt)=>{
    if(url!=="/api/cmd")return {ok:true,json:async()=>data[url]};
    return new Promise(send=>calls.push({body:JSON.parse(opt.body),signal:opt.signal,
      finish:json=>send({ok:true,json:async()=>json})}));
  }});
  await run("openPlaylist('p')");
  const rail=get("pair-rail"),brief=()=>mixReportText(rail.firstChild);
  const preview=()=>{const fn=timers.get(250);timers.delete(250);fn();};
  const task=()=>new Promise(resolve=>setImmediate(resolve));
  preview();
  data["/api/library"]=list(2,[...tracks.slice(0,2).map(t=>({...t})),{...tracks[2],title:"Unrelated"}]);
  await run("loadLibrary()");
  assert.ok(!calls[0].signal.aborted);
  assert.equal(timers.has(250),false);
  const originalCover=rail.lastChild.firstChild.firstChild;
  const next={...tracks[1],title:"New title",artist:"Verified",thumbnail:"art-b",duration:122};
  data["/api/library"]=list(3,[tracks[0],next,tracks[2]]);
  await run("loadLibrary()");
  calls[0].finish({ok:false,cancelled:true});
  await task();
  assert.match(brief(),/New title/);
  assert.match(mixReportText(rail.lastChild.children[2]),/Verified/);
  assert.ok(calls[0].signal.aborted);
  assert.ok(originalCover===rail.lastChild.firstChild.firstChild);
  preview();
  calls[1].finish({ok:true,preview:{seconds:4,before:2,after:2,envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]}});
  await task();
  const graph=rail.lastChild.children[1], cover=rail.lastChild.children[2].firstChild;
  assert.ok(graph.classList.contains("pair-chart"));
  const edited={...next,title:"Final title",artist:"Artist B",thumbnail:"new-art",mix_bpm:128,mix_key:"7A"};
  data["/api/library"]=list(4,[{...tracks[0],artist:"Artist A"},edited,tracks[2]]);
  await run("loadLibrary()");
  assert.match(brief(),/Final title/);
  assert.match(mixReportText(rail.lastChild.children[0]),/Artist A/);
  const incoming=rail.lastChild.children[2];
  assert.match(mixReportText(incoming),/Artist B.*128 BPM.*7A/);
  assert.notEqual(incoming.firstChild,cover);
  assert.equal(rail.lastChild.children[1],graph);
  assert.equal(timers.has(250),false);
  assert.equal(get("pl-tracks").firstChild.pairButton["aria-pressed"],"true");
  assert.deepEqual(calls.map(c=>[c.body.cmd,c.body.auto]),[["mix_preview",true],["mix_preview",true]]);
});

test("an interrupted smart preview leaves a visible explanation without retrying remotely",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url,duration:90}));
  const data={"/api/state":{instance:5,rev:1,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":{ok:false,cancelled:true}};
  const {get,run,timers,posts}=await page("panel",data);
  await run("openPlaylist('p')");
  await timers.get(250)();
  const status=()=>get("pair-rail").lastChild.children[1];
  assert.match(status().firstChild.textContent,/Подготовка отменена/);
  assert.match(mixReportText(get("pair-rail").firstChild),/Подготовка отменена/);
  assert.equal(status().children.length,1);
  get("pl-tracks").firstChild.pairButton.onclick();
  await new Promise(resolve=>setImmediate(resolve));
  assert.match(status().firstChild.textContent,/Подготовка отменена/);
  assert.equal(typeof status().lastChild.onclick,"function");
  assert.deepEqual(posts.map(p=>p.cmd),["mix_preview","play_transition"]);
});

test("Smart mix time includes skipped cues and retimed audio once, and excludes wraparound",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url,duration:120,mix_bpm:120,mix_intro:2,mix_outro:3}));
  const data={"/api/state":{instance:5,rev:1,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Live",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":{ok:true,preview:{seconds:4,tempo_ratio:1.25,intro:1,outro:1,
      envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]}}};
  const {get,run,timers}=await page("panel",data);
  await run("openPlaylist('p')");
  const time=get("pl-mix-time");
  assert.match(time.textContent,/6:00.*≈ 5:34/);
  await timers.get(250)();
  assert.match(time.textContent,/≈ 5:40/);
  assert.match(time.title,/1 \/ 2/);
  run("lib.lists[0].smart_mix=false;renderLists()");
  assert.equal(time.textContent,"");
});

test("opening during an overlap waits for the real pair without decoding a third song",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url,mix_bpm:124}));
  const now={...tracks[1],playlist_id:"p",kind:"playlist",eid:2,elapsed:1};
  const data={"/api/state":{instance:4,rev:1,now,transition_rev:3,active:"p",crossfade_seconds:5,
      active_transition:{status:"mixing"},queue:[],notices:[]},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"}};
  const calls=[];
  const {get,run,timers}=await page("panel",data,{fetch:async(url,opt)=>{
    if(url!=="/api/cmd")return {ok:true,json:async()=>data[url]};
    return new Promise(send=>calls.push({body:JSON.parse(opt.body),signal:opt.signal,
      finish:preview=>send({ok:true,json:async()=>({ok:true,preview})})}));
  }});
  await run("openPlaylist('p')");
  const list=get("pl-tracks");
  assert.equal(list.firstChild.pairButton["aria-pressed"],"true");
  assert.deepEqual(calls.map(c=>c.body.cmd),["transition_preview"]);
  assert.ok(!timers.has(250));
  run("S.paused=true;S.active_transition.status='mixing_paused';MixPreview.state(S)");
  run("S.paused=false;S.active_transition.status='mixing';MixPreview.state(S)");
  assert.equal(calls.length,1);
  assert.equal(calls[0].signal.aborted,false);
  const preview={eid_in:2,rev:3,playlist_out:"p",url_out:"a",seconds:5,intro:0,
    envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]};
  calls[0].finish(preview);
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(list.firstChild.pairButton["aria-pressed"],"true");
  assert.ok(!timers.has(250));
  assert.equal(calls.length,1);
});

test("An album never presents a manual handoff as its own transition",async()=>{
  for(const smart_mix of [false,true]){
    const tracks=["a","b","c"].map(url=>({url,title:url}));
    const now={...tracks[1],playlist_id:"p",kind:"playlist",eid:2,elapsed:1};
    const data={"/api/state":{instance:4,rev:1,active:"p",crossfade_seconds:5,now,transition_rev:3,
      active_transition:{status:"mixing"},queue:[],notices:[]},
      "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix}]},
      "/api/harmonic":{state:"idle"},"/api/cmd":{ok:true,preview:{
        eid_in:2,rev:3,url_out:"m",seconds:5,envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]}}};
    const {get,run,timers,posts}=await page("panel",data);
    await run("openPlaylist('p')");
    await new Promise(resolve=>setImmediate(resolve));
    const rail=get("pair-rail");
    if(smart_mix){
      assert.match(rail.lastChild.children[1].firstChild.textContent,/вне плейлиста/);
    }else{
      assert.ok(rail.classList.contains("hidden"));
    }
    assert.equal(timers.has(250),false);
    assert.deepEqual(posts.map(p=>p.cmd),["transition_preview"]);
  }
});

test("The album follows the on-air overlap clock through pause and a cancelled seek",async()=>{
  for(const smart_mix of [false,true]){
    const tracks=["a","b","c"].map(url=>({url,title:url,duration:90}));
    const now={...tracks[1],playlist_id:"p",kind:"playlist",eid:2,elapsed:12.4,playing:true};
    const report={eid_in:2,rev:3,playlist_out:"p",url_out:"a",seconds:5,intro:5.5,
      envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]};
    const active_transition={status:"mixing",ready:true,cursor:{elapsed:.25,span:5,advance:.05}};
    const data={"/api/state":{instance:4,rev:1,active:"p",crossfade_seconds:5,now,transition_rev:3,
      active_transition,queue:[],notices:[]},
      "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix}]},
      "/api/harmonic":{state:"idle"},"/api/cmd":{ok:true,preview:report}};
    const {get,run}=await page("panel",data);
    await run("openPlaylist('p')");
    await new Promise(resolve=>setImmediate(resolve));
    const chart=()=>get("pair-rail").lastChild.children[1];
    assert.ok(chart().classList.contains("pair-chart"));
    const cursor=chart().lastChild;
    const at=p=>assert.ok(Math.abs(parseFloat(cursor.style.left)-p)<.001,cursor.style.left);
    at(6);
    run("MixPreview.clock(12.5,true)");
    at(8);
    run("S.paused=true;S.active_transition.status='mixing_paused';MixPreview.state(S);MixPreview.clock(30,false)");
    at(6);
    run("S.paused=false;S.active_transition.status='mixing';MixPreview.state(S);seekTo=30;frame();seekTo=null");
    assert.equal(chart().lastChild,cursor);
    at(6);
    // At 990 ms the envelope has caught up with a 40 ms late start.
    // The timer must still show the actual time on the device.
    run("S.active_transition.cursor={elapsed:.99,span:5.04,advance:.04};MixPreview.clock(S.now.elapsed,false)");
    at(100*1.03/5.04);
    const time=get("pair-rail").lastChild.children.find(el=>el.classList.contains("pair-controls")).firstChild;
    assert.equal(time.textContent,"0:00 / 0:05");
    run("S.active_transition.cursor.elapsed=1.01;MixPreview.clock(S.now.elapsed,false)");
    assert.equal(time.textContent,"0:01 / 0:05");
    run("S.now.eid=3;MixPreview.state(S)");
    await new Promise(resolve=>setImmediate(resolve));
    if(smart_mix)assert.ok(chart().classList.contains("pair-wait"));
    else assert.ok(get("pair-rail").classList.contains("hidden"));
  }
});

test("The on-air overlap stays visible on B only for its actual playback occurrence",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url,mix_bpm:124}));
  const now={...tracks[1],playlist_id:"p",kind:"playlist",eid:2,elapsed:6};
  const report={eid_in:2,rev:3,playlist_out:"p",url_out:"a",title_out:"Updated title",seconds:5,intro:5.5,
    envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]};
  const data={"/api/state":{instance:4,rev:1,now,transition_rev:3,active_transition:{status:"mixing"},queue:[],notices:[]},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":{ok:true,preview:report}};
  const {get,run}=await page("panel",data);
  await run("openPlaylist('p')");
  await new Promise(resolve=>setImmediate(resolve));
  const list=get("pl-tracks");
  assert.equal(list.firstChild.pairButton["aria-pressed"],"true");
  run("S.paused=true;S.active_transition.status='mixing_paused';MixPreview.state(S)");
  assert.equal(list.firstChild.pairButton["aria-pressed"],"true");
  // A seek discards the overlap without changing the song ID or the historical report.
  run("S.now.elapsed=6.1;S.active_transition.status='paused';MixPreview.state(S)");
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(list.children[1].pairButton["aria-pressed"],"true");
  run("S.paused=false;S.active_transition.status='mixing';MixPreview.state(S)");
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(list.firstChild.pairButton["aria-pressed"],"true");
  run("MixPreview.clock(10.49)");
  assert.equal(list.firstChild.pairButton["aria-pressed"],"true");
  run("MixPreview.clock(10.5)");
  assert.equal(list.children[1].pairButton["aria-pressed"],"true");
  run("S.now.elapsed=6;S.active_transition.status='prepared';MixPreview.state(S)");
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(list.children[1].pairButton["aria-pressed"],"true");
  run("S.now.eid=3;S.active_transition.status='mixing';MixPreview.state(S)");
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(list.children[1].pairButton["aria-pressed"],"true");
  run("lib.lists[0].smart_mix=false;renderLists()");
  assert.equal(list.firstChild.pairButton,null);
  assert.ok(get("pair-rail").classList.contains("hidden"));
});

test("An album follows the actual plan immediately without starting a second source lookup",async()=>{
  for(const smart_mix of [false,true]){
    const tracks=["a","b","b"].map((url,i)=>({url,title:url,row_id:"id"+i,duration:90}));
    const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:2,elapsed:46,playing:true};
    const plan={key:"waiting",ready:false,status:"pending",playlist_in:"p",url_in:"b",row_in:"id1"};
    const data={"/api/state":{instance:4,rev:1,now,active:"p",queue:[],personal_queue:[{eid:3,deferred:true}],
      notices:[],upcoming:[tracks[1]],crossfade_seconds:5,active_transition:plan},
      "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix}]},
      "/api/harmonic":{state:"idle"}};
    const calls=[];
    const {get,run,timers}=await page("panel",data,{innerWidth:1600,fetch:async(url,opt)=>{
      if(url!=="/api/cmd")return {ok:true,json:async()=>data[url]};
      return new Promise(send=>calls.push({body:JSON.parse(opt.body),signal:opt.signal,
        finish:transition=>send({ok:true,json:async()=>({ok:true,transition})})}));
    }});
    await run("openPlaylist('p')");
    assert.equal(calls.length,0);
    const brief=()=>mixReportText(get("pair-rail").firstChild);
    assert.match(brief(),/Ожидаем расчёт сведения/);
    run("Object.assign(S.active_transition,{key:'ready',ready:true,plan_revision:'pair:7'});MixPreview.state(S);MixPreview.state(S)");
    assert.deepEqual(calls.map(c=>c.body),[{cmd:"active_transition",instance:4,key:"ready"}]);
    run("Object.assign(S.active_transition,{key:'other',row_in:'id2'});MixPreview.state(S)");
    assert.ok(calls[0].signal.aborted);
    run("Object.assign(S.active_transition,{key:'new',row_in:'id1',plan_revision:'pair:8'});MixPreview.state(S)");
    const preview={seconds:4,envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]};
    calls[1].finish({key:"new",join:75,preview:{...preview,provisional:smart_mix}});
    calls[0].finish({key:"ready",join:61,preview});
    await new Promise(resolve=>setImmediate(resolve));
    const rail=get("pair-rail");
    assert.ok(rail.lastChild.children[1].classList.contains("pair-chart"));
    assert.match(brief(),smart_mix?/По буферу · 4 с/:/Схема готова · 4 с/);
    if(smart_mix)assert.match(mixReportText(rail.lastChild),/Предварительный расчёт по буферу/);
    assert.doesNotMatch(brief(),/Ожидаем/);
    assert.equal(rail.firstChild["aria-describedby"],"pair-brief");
    rail.firstChild.onclick();
    assert.ok(rail.classList.contains("expanded"));
    rail.children[1].lastChild.onclick();
    assert.ok(!rail.classList.contains("expanded"));
    run("MixPreview.clock(77)");
    assert.match(rail.lastChild.children[3].firstChild.textContent,/0:02/);
    run("S.active_transition.key='paused';S.paused=true;MixPreview.state(S)");
    assert.equal(calls.length,2);
    assert.ok(!timers.has(4500));
    assert.ok(!timers.has(15000));
    assert.ok(calls.every(c=>c.body.cmd==="active_transition"));
    assert.equal(!!get("pl-tracks").firstChild.pairButton,smart_mix);
  }
});

test("album graphs show the musical cue on the overlap clock and keep it separate from the start",async()=>{
  for(const [smart_mix,lang,cue_at,entry_section,dj_strategy] of [
    [false,"ru",20,"drop","relay"],[true,"en",19,"lead_cue","phrase"],
    [true,"ru",25,"drop","harmonic"],[false,"en",18,"phrase",null]
  ]){
    const tracks=["a","b"].map(url=>({url,title:url,duration:90}));
    const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:2,elapsed:46,playing:true};
    const plan={key:"ready",ready:true,status:"prepared",plan_revision:"a:b",playlist_in:"p",url_in:"b"};
    const preview={seconds:4,before:3,after:2,join:83,intro:18,outro:3,cue_at,entry_section,dj_strategy,
      rhythmic_exit:true,envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]};
    const data={"/api/state":{instance:4,rev:1,now,lang,active:"p",queue:[],crossfade_seconds:5,notices:[],active_transition:plan},
      "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix}]},
      "/api/harmonic":{state:"idle"},"/api/cmd":{ok:true,transition:{...plan,preview}}};
    const {get,run,posts}=await page("panel",data);
    run(`const originalCreate=document.createElement, cueMarks=[];
      document.createElement=tag=>{
        const el=originalCreate(tag);
        if(tag==="canvas")el.getContext=()=>({
          fillRect(x,y,w){if(this.fillStyle==="#d8ffbc")cueMarks.push((x+w/2)/el.width);},
          beginPath(){},lineTo(){},stroke(){}
        });
        return el;
      }`);
    await run("openPlaylist('p')");
    await new Promise(resolve=>setImmediate(resolve));
    const text=mixReportText(get("pair-rail").lastChild);
    assert.deepEqual(posts.map(p=>p.cmd),["active_transition"]);
    assert.match(text,lang==="ru"?/Вход с 18 с.*выход по ритму до затухания, конец −3 с/:/Starts at 18 s.*beat exit before fade, outro −3 s/);
    if(cue_at===20)assert.match(text,/Дроп \/ вступление баса · 0:20\.0.*передача ритма/);
    if(cue_at===19)assert.match(text,/Likely vocal entrance · 0:19\.0.*phrase-aware mix/);
    if(cue_at===18)assert.match(text,/Musical phrase · 0:18\.0/);
    if(cue_at===25){
      assert.match(text,/уменьшение конфликта мелодий/);
      assert.doesNotMatch(text,/Музыкальная точка|Дроп/);
      assert.equal(run("cueMarks.length"),0);
    }else{
      const expected=.11+.78*(cue_at-18)/4;
      assert.ok(run("cueMarks.length")>0);
      assert.ok(Math.abs(run("cueMarks[0]")-expected)<1e-6);
    }
    const chart=get("pair-rail").lastChild.children[1];
    run("S.active_transition={...S.active_transition,key:'live',status:'live',join:82.5};MixPreview.state(S);MixPreview.clock(83.5)");
    const shown=()=>mixReportText(get("pair-rail").lastChild.firstChild);
    assert.match(shown(),lang==="ru"?/Сведение с 1:22/:/Mix at 1:22/);
    assert.match(get("pair-rail").lastChild.children[3].firstChild.textContent,/0:04/);
    const cursor=chart.lastChild.style.left;
    const updated=[{...tracks[0],artist:"A revised"},{...tracks[1],title:"New title",mix_key:"9A"}];
    data["/api/library"]={rev:2,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks:updated,smart_mix}]};
    await run("loadLibrary()");
    assert.equal(get("pair-rail").lastChild.children[1],chart);
    assert.equal(chart.lastChild.style.left,cursor);
    assert.match(mixReportText(get("pair-rail").firstChild),/New title/);
    assert.match(mixReportText(get("pair-rail").lastChild.children[2]),/9A/);
    run("S.active_transition.join=80;MixPreview.state(S);MixPreview.clock(83.5)");
    assert.match(shown(),/A revised/);
    assert.match(shown(),lang==="ru"?/Сведение с 1:20/:/Mix at 1:20/);
    assert.match(get("pair-rail").lastChild.children[3].firstChild.textContent,/0:06/);
    assert.equal(get("pair-rail").lastChild.children[1],chart);
    assert.equal(posts.length,1);
  }
});

test("album and player use one plan across tabs and skip writes for unrelated library edits",async()=>{
  const tracks=Array.from({length:500},(_,i)=>({row_id:"r"+i,url:"u"+i,title:"Song "+i,duration:90}));
  const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:2,elapsed:46,playing:true};
  const plan={key:"ready",ready:true,status:"prepared",plan_revision:"a:b",title_out:"Song 0",title_in:"Song 1",
    playlist_in:"p",url_in:"u1",row_in:"r1"};
  const preview={seconds:4,join:86,title_out:"Song 0",title_in:"Song 1",envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]};
  const data={"/api/state":{instance:4,rev:1,now,active:"p",queue:[],crossfade_seconds:5,notices:[],active_transition:plan},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix:true},{id:"q",name:"Other",tracks:[]}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":{ok:true,transition:{...plan,preview}}};
  const tick=()=>new Promise(resolve=>setImmediate(resolve));
  const {get,run,posts}=await page("panel",data,{innerWidth:1600});
  const reads=()=>posts.filter(c=>c.cmd==="active_transition").length;
  await get("mix-graph-toggle").onclick();await tick();
  await run("openPlaylist('p')");await tick();
  assert.equal(reads(),1);
  assert.ok(get("pair-rail").lastChild.children[1].classList.contains("pair-chart"));
  const list=get("pl-tracks"),first=list.firstChild;
  let writes=0;
  for(const row of list.children){
    const original=row.pairButton.setAttribute;
    row.pairButton.setAttribute=function(...args){writes++;return original.apply(this,args);};
  }
  const lib=data["/api/library"]=JSON.parse(JSON.stringify(data["/api/library"]));
  lib.rev++;
  lib.lists[1].name="Edited";
  await run("loadLibrary()");
  assert.equal(writes,0);
  assert.equal(list.firstChild,first);
  await run("go('now');Studio.currentGraph(S)");await tick();
  assert.equal(reads(),1);
  data["/api/cmd"].transition={...plan,key:"ready2",plan_revision:"a:b:2",preview};
  await run("S.active_transition={...S.active_transition,key:'ready2',plan_revision:'a:b:2'};Studio.currentGraph(S)");
  assert.equal(reads(),2);
});

test("a delayed album retry follows a paused key and releases a hung shared request",async()=>{
  for(const hang of [false,true]){
    const tracks=["a","b"].map(url=>({url,title:url,duration:90}));
    const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:7,elapsed:20,playing:true};
    const plan={key:"ab",ready:true,status:"prepared",plan_revision:"pair:1",title_out:"a",title_in:"b",
      playlist_in:"p",url_in:"b"};
    const preview={seconds:4,join:86,title_out:"a",title_in:"b",envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]};
    const data={"/api/state":{instance:5,rev:1,now,active:"p",queue:[],crossfade_seconds:5,notices:[],active_transition:plan},
      "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks}]},
      "/api/harmonic":{state:"idle"}};
    const calls=[];
    const turn=()=>new Promise(resolve=>setImmediate(resolve));
    const {get,run,timers}=await page("panel",data,{fetch:async(url,opt)=>{
      if(url!=="/api/cmd")return {ok:true,json:async()=>data[url]};
      const {cmd,key}=JSON.parse(opt.body);
      calls.push({cmd,key,signal:opt.signal});
      if(calls.length===1){
        if(!hang)return {ok:false,status:503};
        return new Promise((_,fail)=>opt.signal.addEventListener("abort",()=>fail(new Error("aborted"))));
      }
      return {ok:true,json:async()=>({ok:true,transition:{...plan,key,preview}})};
    }});
    await run("openPlaylist('p')");await turn();
    if(hang){
      assert.ok(timers.has(5000));
      timers.get(5000)();await turn();
      assert.ok(calls[0].signal.aborted);
    }
    run("S.paused=true;S.active_transition={...S.active_transition,key:'pause',status:'paused'};MixPreview.state(S)");
    timers.get(1000)();await turn();
    assert.deepEqual(calls.map(c=>[c.cmd,c.key]),[["active_transition","ab"],["active_transition","pause"]]);
    assert.ok(get("pair-rail").lastChild.children[1].classList.contains("pair-chart"));
    assert.ok(!timers.has(5000));
  }
});

test("a pending album graph follows the listener back to Now Playing",async()=>{
  const tracks=["a","b"].map(url=>({url,title:url,duration:90}));
  const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:7,elapsed:20,playing:true};
  const plan={key:"ab",ready:true,status:"prepared",plan_revision:"pair:1",title_out:"a",title_in:"b",
    playlist_in:"p",url_in:"b"};
  const preview={seconds:4,join:86,title_out:"a",title_in:"b",envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]};
  let done;
  const data={"/api/state":{instance:5,rev:1,now,active:"p",queue:[],crossfade_seconds:5,notices:[],active_transition:plan},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":new Promise(r=>done=r)};
  const turn=()=>new Promise(resolve=>setImmediate(resolve));
  const {get,run,posts}=await page("panel",data);
  await run("openPlaylist('p')");await turn();
  run("go('now')");
  const open=get("mix-graph-toggle").onclick();await turn();
  done({ok:true,transition:{...plan,preview}});
  await open;await turn();
  assert.equal(posts.filter(c=>c.cmd==="active_transition").length,1);
  assert.ok(get("active-transition-panel").children[1].classList.contains("active-mix-chart"));
});

test("the album joins a pending player graph and ignores an unrelated paused overlap",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url,duration:90}));
  const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:7,elapsed:20,playing:true};
  const plan={key:"ab",ready:true,status:"prepared",plan_revision:"pair:1",title_out:"a",title_in:"b",
    playlist_in:"p",url_in:"b"};
  const preview={seconds:4,join:86,title_out:"a",title_in:"b",envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]};
  let done;
  const data={"/api/state":{instance:5,rev:1,now,active:"p",queue:[],crossfade_seconds:5,notices:[],active_transition:plan},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":new Promise(r=>done=r)};
  const turn=()=>new Promise(resolve=>setImmediate(resolve));
  const {get,run,posts,timers}=await page("panel",data);
  const started=get("mix-graph-toggle").onclick();await turn();
  await run("openPlaylist('p')");await turn();
  assert.equal(posts.filter(c=>c.cmd==="active_transition").length,1);
  done({ok:true,transition:{...plan,preview}});
  await started;await turn();
  const rail=get("pair-rail");
  assert.ok(rail.lastChild.children[1].classList.contains("pair-chart"));
  // The actual overlap no longer has the upcoming row fields.
  await run("S.active_transition={...S.active_transition,key:'mix',status:'mixing',playlist_in:undefined,url_in:undefined};go('now');Studio.currentGraph(S)");
  assert.equal(posts.filter(c=>c.cmd==="active_transition").length,1);
  data["/api/cmd"]={ok:true,preview};
  run("S.now.playlist_id='q';S.active='q';S.active_transition={status:'prepared'}");
  await run("openPlaylist('p')");await turn();
  await timers.get(250)();await turn();
  assert.ok(rail.lastChild.children[1].classList.contains("pair-chart"));
  const drawing=rail.lastChild;
  run("S.paused=true;S.transition_rev=4;S.active_transition.status='mixing_paused';MixPreview.state(S)");
  assert.equal(rail.lastChild,drawing);
  assert.ok(rail.lastChild.children[1].classList.contains("pair-chart"));
});

test("replacing a playlist URL under the same row ID updates its play action",async()=>{
  const tracks=["a","b","b"].map((url,i)=>({url,title:"Recording",row_id:"r"+i,duration:90}));
  const data={"/api/state":{instance:7,rev:1,queue:[],notices:[]},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":{ok:true}};
  const {get,run,posts}=await page("panel",data);
  await run("openPlaylist('p')");
  const lib=data["/api/library"]=JSON.parse(JSON.stringify(data["/api/library"]));
  lib.rev++;
  lib.lists[0].tracks[1].url="replaced";
  await run("loadLibrary()");
  const row=get("pl-tracks").children[1];
  assert.equal(row.dataset.url,"replaced");
  await row.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"pl_play",instance:7,id:"p",url:"replaced",row_id:"r1"});
});

test("A slow audition cannot hide a new album plan or restore one after seeking",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url,duration:90}));
  const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:2,elapsed:46,playing:true};
  const plan={key:"waiting",ready:false,status:"no_overlap",reason:"repeat",playlist_in:"p",url_in:"b"};
  const data={"/api/state":{instance:4,rev:1,now,active:"p",queue:[],notices:[],crossfade_seconds:5,active_transition:plan},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"}};
  const calls=[],step=()=>new Promise(resolve=>setImmediate(resolve));
  const {get,run}=await page("panel",data,{fetch:async(url,opt)=>{
    if(url!=="/api/cmd")return {ok:true,json:async()=>data[url]};
    return new Promise(send=>calls.push({body:JSON.parse(opt.body),finish:value=>send({ok:true,json:async()=>value})}));
  }});
  await run("openPlaylist('p')");
  const rail=get("pair-rail"),list=get("pl-tracks");
  assert.match(rail.lastChild.children[1].firstChild.textContent,/Повтор трека/);
  list.firstChild.pairButton.onclick();
  run("Object.assign(S.now,{url:'c',eid:3});Object.assign(S.active_transition,{url_in:'a',key:'new',ready:true,status:'prepared',audition:false});MixPreview.state(S)");
  calls[0].finish({ok:false,error:"obsolete"});await step();
  assert.equal(calls[1].body.key,"new");
  const preview={seconds:4,join:76,envelope:[[1,0,1,0,0,1],[0,1,0,1,0,0]]};
  calls[1].finish({ok:true,transition:{key:"new",preview}});await step();
  assert.equal(list.lastChild.pairButton["aria-pressed"],"true");
  list.lastChild.pairButton.onclick();
  run("S.now.eid=4;S.active_transition.audition=true;MixPreview.state(S)");
  calls[2].finish({ok:true,eid:4,preview});await step();
  run("Object.assign(S.active_transition,{key:'seek',audition:false});MixPreview.state(S)");
  assert.equal(calls[3].body.key,"seek");
  assert.ok(!list.lastChild.pairButton.classList.contains("listening"));
});

test("A passive album preview stays local even if no playback descriptor is available",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url}));
  const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:2,elapsed:46,playing:true};
  const data={"/api/state":{instance:4,rev:1,now,active:"p",queue:[],notices:[],upcoming:[tracks[1]],crossfade_seconds:5},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"X",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":{ok:false,pending:true}};
  tracks[1].thumbnail="https://example.test/album.jpg";
  const {posts,run,timers,get}=await page("panel",data,{innerWidth:1600});
  await run("openPlaylist('p')");
  const incoming=()=>get("pair-rail").lastChild.children[2].firstChild;
  const cover=incoming();
  await timers.get(250)();
  assert.ok(incoming()===cover);
  assert.equal(posts.at(-1).auto,true);
  assert.ok(!timers.has(4500));
  assert.ok(!timers.has(15000));
});

test("Smart mix distinguishes a measured zero from a missing outro",async()=>{
  const {run}=await page("panel",{});
  const facts=run("Studio.mixFacts({mix_bpm:123,mix_intro:0.6,mix_outro:0})");
  assert.equal(facts.lastChild.firstChild.textContent,"Конец");
  assert.equal(facts.lastChild.lastChild.firstChild,"0 с");
  assert.equal(run("Studio.mixFacts({})"),null);
  assert.equal(run("Studio.mixFacts({mix_intro:-1,mix_key:'?'})"),null);
  assert.equal(run("Studio.mixFacts({mix_bpm:98})").firstChild.lastChild.firstChild,"98 BPM");
  const partial=run("Studio.mixFacts({mix_intro:0})");
  assert.equal(partial.firstChild.lastChild.firstChild,"0 с");
  assert.equal(partial.lastChild.lastChild.firstChild,"—");
  assert.match(partial.lastChild.title,/Нет данных/);
});

test("Smart mix refreshes the same playlist, labels the measurements and restores its order",async()=>{
  const tracks=[{url:"a",title:"A"},{url:"b",title:"B",mix_bpm:113,mix_key:"8A",mix_intro:1.8,mix_outro:3.2}];
  const library=on=>({rev:on?4:3,active:"x",blacklist:[],lists:[{id:"x",name:"Live",smart_mix:on,tracks:on?[...tracks].reverse():tracks}]});
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":library(false),"/api/harmonic":{state:"idle"},
    "/api/cmd":{ok:true,state:"running",pid:"x",job:4,total:2,processed:0}};
  const {get,run,timers,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const toggle=()=>get("mix-order").firstChild.firstChild;
  const list=get("pl-tracks");
  const initialRow=list.lastChild;
  assert.ok(!list.lastChild.classList.contains("analyzed"));
  await toggle().onclick();
  data["/api/library"]=library(true);
  data["/api/harmonic"]={state:"done",job:4,pid:"x",result_pid:"x"};
  timers.get(100)();await wait();
  assert.equal(run("viewPl"),"x");
  assert.equal(toggle()["aria-checked"],"true");
  assert.ok(get("pl-shuffle").classList.contains("hidden"));
  assert.equal(list.firstChild.dataset.url,"b");
  assert.equal(list.firstChild,initialRow);
  assert.equal(list.firstChild.lastChild.children.length,1);
  assert.ok(!list.lastChild.classList.contains("analyzed") && list.lastChild.pairButton);
  const facts=list.firstChild.children[2];
  assert.equal(facts.firstChild.lastChild.firstChild,"113 BPM");
  assert.equal(facts.children[1].lastChild.firstChild,"Ля минор");
  assert.equal(facts.children[1].lastChild.lastChild.textContent,"8A");
  assert.equal(facts.children[2].lastChild.firstChild,"1,8 с");
  assert.equal(facts.children[3].lastChild.firstChild,"3,2 с");
  list.onkeydown({altKey:true,key:"ArrowDown",target:list.firstChild});
  assert.equal(posts.length,1);
  run("PanelI18n.setLanguage('en');renderLists()");
  await wait();
  assert.equal(toggle().children[1].textContent,"Smart mix");
  assert.equal(list.firstChild.children[2].children[1].lastChild.firstChild,"A minor");
  assert.equal(list.firstChild.children[2].children[2].lastChild.firstChild,"1.8 s");
  data["/api/cmd"]={ok:true};
  data["/api/library"]=library(false);
  await toggle().onclick();await wait();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_off",instance:22,pid:"x"});
  assert.equal(toggle()["aria-checked"],"false");
  assert.ok(!get("pl-shuffle").classList.contains("hidden"));
  assert.equal(list.firstChild.dataset.url,"a");
  assert.ok(!list.lastChild.classList.contains("analyzed"));
  assert.ok(!timers.has(1000));
});

test("Smart mix moves only visible rows in both directions on a 1000-song playlist",async()=>{
  const tracks=Array.from({length:1000},(_,i)=>({url:String(i),title:String(i)}));
  const shifted=tracks.slice();
  [shifted[500],shifted[501],shifted[502],shifted[980]]=[tracks[501],tracks[500],tracks[980],tracks[502]];
  const library=on=>({rev:on?2:1,active:"x",blacklist:[],lists:[{id:"x",name:"Live",smart_mix:on,tracks:on?shifted:tracks}]});
  const data={"/api/state":{instance:22,rev:1,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":library(false),"/api/harmonic":{state:"idle"}};
  let reduced=false,measured=0,cancelled=0,height=64;
  const {get,run}=await page("panel",data,{matchMedia:()=>({matches:reduced})});
  await run("openPlaylist('x')");
  const list=get("pl-tracks"),main=get("content"),motions=[];
  main.scrollTop=500*64;
  main.getBoundingClientRect=()=>({top:0,bottom:400,height:400});
  get("mini").getBoundingClientRect=()=>({height:0});
  get("dock-nav").getBoundingClientRect=()=>({height:80,top:320});
  function instrument(){
    list.children.forEach((row,i)=>{
      row.getBoundingClientRect=()=>{
        measured++;
        const top=i*height-main.scrollTop;
        return {top,bottom:top+height,height};
      };
      row.animate=(frames,options)=>{
        motions.push([row.dataset.url,frames[0].translate,options.duration]);
        return {cancel(){cancelled++;}};
      };
    });
  }
  instrument();
  const original=list.replaceChildren;
  let nextHeight=height;
  list.replaceChildren=function(...children){
    original.apply(this,children);
    main.scrollTop=0;
    height=nextHeight;
    instrument();
  };
  for(const on of [true,false]){
    data["/api/library"]=library(on);
    await run("loadLibrary()");
    assert.equal(main.scrollTop,500*64);
    assert.ok(measured<=34,"Binary search and visible rows only: "+measured);
    assert.deepEqual(motions,[[on?"501":"500","0 64px",280],[on?"500":"501","0 -64px",280],[on?"980":"502","0 20px",280]]);
    measured=0;motions.length=0;
  }
  assert.equal(cancelled,3);
  main.scrollTop+=5;main.onscroll();
  assert.equal(cancelled,6);
  // The Auto button adds a line even without measurements. Reuse off-screen rows
  // when a reorder brings a different set of songs into view.
  list.clientWidth=588;
  const before=list.children[900], cover=before.firstChild;
  nextHeight=98;
  data["/api/library"]=library(true);
  data["/api/library"].lists[0].tracks=tracks.slice(400).concat(tracks.slice(0,400));
  await run("loadLibrary()");
  assert.equal(main.scrollTop,500*98+5);
  assert.ok(list.children[500]===before && before.firstChild===cover);
  assert.equal(before.pairIndex,500);
  assert.ok(before.pairButton);
  assert.deepEqual(motions.map(m=>m[0]),["900","901","902","903"]);
  assert.ok(measured<=36);
  measured=0;motions.length=0;
  reduced=true;
  data["/api/library"]=library(false);
  await run("loadLibrary()");
  assert.equal(measured,0);
  assert.equal(motions.length,0);
  assert.equal(main.scrollTop,500*98+5);
  assert.ok(list.children[900]===before && before.firstChild===cover);
  assert.equal(before.pairButton,null);
  assert.ok(!before.classList.contains("analyzed"));
  assert.equal(before.lastChild.children.length,2);
});

test("broadcast updates skip hidden orders and refresh once on return", async () => {
  const state={instance:42,rev:1,hist:2,notices:[],queue:[],airtime_rev:1};
  const history={instance:42,rev:2,library_rev:1,items:Array.from({length:200},(_,i)=>({id:i,title:"Song "+i}))};
  const {get,run,tick}=await page("panel",{"/api/state":state,"/api/history":history,
    "/api/cmd":{instance:42,ok:true,sessions:[]}});
  await run("tab='hist';loadHistory()");
  await get("air-tab").onclick();
  run("let count=0; const original=read; read=path=>{if(path==='/api/history')count++;return original(path)}");
  for(let i=0;i<10;i++){
    history.library_rev=++state.rev;
    await tick();
    await new Promise(resolve=>setImmediate(resolve));
  }
  assert.equal(run("count"),0);
  await get("orders-tab").onclick();
  assert.equal(run("count"),1);
  assert.equal(run("histLibraryRev"),state.rev);
  assert.equal(get("hist-list").children.length,200);
});

test("history updates hearts when only the library changes and sends the displayed revision", async () => {
  const row = {id:24, title:"Song", url:"https://example.test/music", liked:true};
  const data = {"/api/state":{instance:2, rev:1, hist:8, queue:[], notices:[]},
    "/api/history":{instance:2, rev:8, library_rev:1, items:[row]}, "/api/cmd":{ok:true}};
  const {get, run, tick, posts} = await page("panel", data);
  await run("tab='hist'; loadHistory()");
  const heart = () => get("hist-list").firstChild.lastChild;
  assert.ok(heart().classList.contains("on"));
  data["/api/history"] = {...data["/api/history"], library_rev:2, items:[{...row, liked:false}]};
  data["/api/state"].rev = 2;
  await tick();
  await new Promise(resolve => setImmediate(resolve));
  assert.ok(!heart().classList.contains("on"));
  await heart().onclick();
  assert.deepEqual(posts, [{cmd:"hist_like", hid:24, instance:2, library_rev:2}]);
});

test("removing the searched playlist clears its controls before opening its successor", async () => {
  const lists=["a","b"].map(id=>({id,name:id,tracks:[]}));
  const data={"/api/state":{instance:7,rev:1,notices:[],queue:[]},
    "/api/library":{rev:1,active:"b",lists,blacklist:[]},
    "/api/cmd":{ok:true,instance:7,search_id:"old",results:[{title:"Track",url:"old"}]}};
  const {get,run}=await page("panel",data);
  await run("openPlaylist('a')");
  get("pl-url").value="Track";
  await run("search('Track')");
  assert.ok(get("pl-found").children.length);
  data["/api/library"]={rev:2,active:"b",lists:lists.slice(1),blacklist:[]};
  await run("loadLibrary()");
  await run("openPlaylist('b')");
  assert.equal(run("viewPl"),"b");
  assert.equal(get("pl-found").children.length,0);
  assert.equal(get("pl-url").value,"");
});

test("switching playlists releases a pending search and ignores its late result after returning", async () => {
  const lists=["a","b"].map(id=>({id,name:id,tracks:[]}));
  const {get,run}=await page("panel",{"/api/state":{instance:7,rev:1,notices:[],queue:[]},
    "/api/library":{rev:1,active:"a",lists,blacklist:[]}});
  await run("openPlaylist('a')");
  run(`const pendingSearch=[], defaultFetch=fetch;
    fetch=(url,options)=>url==="/api/cmd" ? new Promise(resolve=>pendingSearch.push({
      signal:options.signal,finish:title=>resolve({ok:true,json:async()=>({ok:true,instance:7,search_id:title,results:[{title,url:title}]})})
    })) : defaultFetch(url,options)`);
  get("pl-url").value="Old";
  const old=get("pl-add").onclick();
  assert.equal(get("pl-add").disabled,true);
  await run("openPlaylist('b')");
  assert.equal(get("pl-add").disabled,false);
  await run("openPlaylist('a')");
  get("pl-url").value="New";
  const current=get("pl-add").onclick();
  run("pendingSearch[0].finish('Old')");
  await old;
  assert.equal(get("pl-add").disabled,true);
  assert.equal(get("pl-found").children.length,0);
  assert.equal(run("pendingSearch[0].signal.aborted"),true);
  run("pendingSearch[1].finish('New')");
  await current;
  assert.equal(get("pl-add").disabled,false);
  assert.ok(get("pl-found").children.length);
});

test("a playlist search result reuses the server lookup and reports newly blocked songs", async () => {
  const track = {url:"https://www.youtube.com/watch?v=abcdefghijk", title:"Track", artist:"Singer"};
  const data = {"/api/state":{instance:7, rev:1, notices:[], queue:[]},
    "/api/library":{rev:1, active:"p", lists:[{id:"p", name:"Mix", tracks:[]}], blacklist:[]},
    "/api/cmd":{ok:true, instance:7, search_id:"lookup", results:[track]}};
  const {get, run, posts} = await page("panel", data);
  await run("search('Singer Track')");
  data["/api/cmd"] = {ok:true, added:0, banned:1};
  const add = get("pl-found").firstChild.lastChild;
  await add.onclick();
  assert.deepEqual(posts, [{cmd:"pl_search", q:"Singer Track"},
    {cmd:"pl_add", id:"p", url:track.url, instance:7, search_id:"lookup"}]);
  assert.match(get("pl-status").textContent, /чёрном списке/);
  assert.equal(add.disabled, false);
});

test("opening a playlist only browses, and the playing source uses its ID even with duplicate names", async () => {
  const song = {url:"https://example.test/a", title:"A"};
  const lists = ["a","b"].map(id => ({id, name:"Mix", tracks:[song]}));
  const state = {instance:5, rev:7, notices:[], queue:[], active:"a",
    now:{kind:"playlist", playlist:"Mix", playlist_id:"b", eid:9, ...song}};
  const {get, posts, run} = await page("panel", {"/api/state":state,
    "/api/library":{instance:5, rev:7, active:"a", lists, blacklist:[]}, "/api/cmd":{ok:true}});
  run("let libraryReads = 0; const readFromPage = read; read = path => { if (path === '/api/library') libraryReads++; return readFromPage(path); }");
  get("pl-chips").firstChild.onclick();
  assert.equal(run("viewPl"),"a");
  get("np-origin").onclick();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(run("viewPl"),"b");
  assert.equal(run("libraryReads"),0);
  assert.equal(posts.length,0);
  assert.equal(get("pl-background").classList.contains("hidden"),false);
  await get("pl-background").onclick();
  assert.deepEqual(posts,[{cmd:"pl_select",instance:5,id:"b"}]);
  assert.equal(run("tab"),"lists");
  await get("pl-listen").onclick();
  assert.deepEqual(posts[1],{cmd:"pl_play",instance:5,id:"b",url:song.url,row_id:null});
  assert.equal(run("tab"),"now");
});

test("dock additions send only a link, a search selection or a saved track identity", async () => {
  const track = {url:"https://example.test/music.wav", title:"Test", artist:"Singer"};
  const state = {instance:5, rev:1, notices:[], queue:[], active:"a", upcoming:[track]};
  const data = {"/api/state":state, "/api/cmd":{ok:true}};
  const {get, posts, tick} = await page("panel",data);
  get("q-add").onclick();
  assert.equal(get("menu").open,true);
  get("q-url").value = track.url;
  await get("q-submit").onclick();
  assert.equal(get("q-url").value,"");
  data["/api/cmd"] = {ok:true, instance:5, search_id:"cached", results:[track]};
  get("q-url").value = "Singer";
  await get("q-submit").onclick();
  data["/api/cmd"] = {ok:true};
  await get("q-found").firstChild.lastChild.onclick();
  get("dismiss").onclick();
  get("upcoming").firstChild.children[1].onclick();
  await get("menu-items").children[1].onclick();
  assert.deepEqual(posts,[
    {cmd:"q_add",instance:5,url:track.url},
    {cmd:"pl_search",q:"Singer"},
    {cmd:"q_add",instance:5,url:track.url,search_id:"cached"},
    {cmd:"q_add",instance:5,id:"a",url:track.url,row_id:null}
  ]);
  state.personal_queue = [{kind:"manual",eid:8,title:"Test",refundable:false}];
  await tick();
  const trash = get("personal-queue").firstChild.lastChild.firstChild;
  assert.equal(trash.firstChild.firstChild.href,"#i-trash");
  assert.equal(get("q-label").textContent,"Заказы зрителей");
  assert.equal(get("q-count").textContent,0);
  assert.equal(get("personal-count").textContent,1);
  assert.ok(get("q-clear").classList.contains("hidden"));
  await trash.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"remove",instance:5,eid:8});
});

test("clearing requests confirms a snapshot and leaves personal songs and new arrivals alone",async()=>{
  const state={instance:5,rev:0,notices:[],queue:[{eid:1,kind:"order",refundable:true,title:"Twitch"},
    {eid:2,kind:"donation",title:"Paid"}], personal_queue:[{eid:3,kind:"manual",title:"Mine"}]};
  const {get,tick,posts}=await page("panel",{"/api/state":state,"/api/cmd":{ok:true,removed:2}});
  const clear=get("q-clear"), menu=get("menu-items");
  assert.ok(!clear.classList.contains("hidden"));
  clear.onclick();
  assert.match(menu.firstChild.textContent,/Twitch/);
  assert.match(menu.firstChild.textContent,/донаты/);
  menu.lastChild.onclick();
  assert.equal(posts.length,0);
  clear.onclick();
  state.queue.push({eid:4,kind:"test",title:"New"});
  await tick();
  await menu.children[1].onclick();
  assert.deepEqual(posts,[{cmd:"clear_orders",instance:5,eids:[1,2]}]);
  const trash=get("queue").children[1].lastChild.firstChild;
  assert.equal(trash.firstChild.firstChild.href,"#i-trash");
  trash.onclick();
  assert.match(menu.firstChild.lastChild,/без возврата денег/);
  assert.equal(posts.length,1);
  await menu.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"remove",instance:5,eid:2});
});

test("selecting a middle album cover keeps the old queue playable on hold",async()=>{
  const tracks=["a","b","c"].map(url=>({url,title:url,row_id:"album-"+url}));
  const old={eid:8,title:"Old",kind:"manual"};
  const state={instance:4,rev:1,notices:[],queue:[],personal_queue:[old],active:"p",upcoming:[tracks[0]]};
  const library={rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Album",tracks}]};
  const {get,posts,run,tick}=await page("panel",{"/api/state":state,"/api/library":library,"/api/cmd":{ok:true}});
  await run("openPlaylist('p')");
  await get("pl-tracks").children[1].firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"pl_play",instance:4,id:"p",url:"b",row_id:"album-b"});
  state.now={...tracks[1],playlist_id:"p",kind:"playlist",eid:9,playing:true};
  state.upcoming=[tracks[2]];
  state.personal_queue=[{...old,eid:10,title:"New"},{...old,deferred:true}];
  await tick();
  const personal=get("personal-queue"), held=personal.lastChild;
  assert.equal(held.dataset.deferred,"true");
  assert.match(held.children[2].lastChild.textContent,/Отложено/);
  assert.equal(personal.firstChild.dataset.deferred,undefined);
  await run('moveRow($("personal-queue"),$("personal-queue").lastChild,$("personal-queue").firstChild,false)');
  assert.equal(posts.length,1);
  await held.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"play_now",instance:4,eid:8});
});

test("personal queue moves target the other song by entry ID",async()=>{
  const state={instance:3,rev:0,notices:[],queue:[{eid:1,kind:"order",title:"Twitch"}],
    personal_queue:[2,3].map(eid=>({eid,kind:"manual",title:String(eid)}))};
  const {get,posts}=await page("panel",{"/api/state":state,"/api/cmd":{ok:true}});
  get("personal-queue").firstChild.children[1].onclick();
  await get("menu-items").children[1].onclick();
  assert.deepEqual(posts,[{cmd:"q_move",instance:3,eid:2,target:3,after:true}]);
});

test("upcoming drag sends the visible window, undo uses the new order, restart cancels a stale drag", async () => {
  const tracks = ["E","F","A","B"].map(url => ({url,title:url}));
  const state = {instance:4, rev:0, notices:[], queue:[], active:"p", upcoming:tracks};
  const data = {"/api/state":state,"/api/cmd":{ok:true}};
  const {get, posts, tick} = await page("panel",data);
  const list = get("upcoming");
  function drag() {
    list.onpointerdown({button:0, clientY:0, target:list.firstChild});
    list.onpointermove({clientY:100});
  }
  drag();
  state.upcoming = [...tracks.slice(1),tracks[0]];
  list.onpointerup({});
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(posts[0],{cmd:"pl_move",id:"p",url:"E",target:"B",after:true,instance:4,upcoming:["E","F","A","B"]});
  get("toasts").lastChild.lastChild.onclick();
  assert.deepEqual(posts[1],{cmd:"pl_move",id:"p",url:"E",target:"F",after:false,instance:4,upcoming:["F","A","B","E"]});
  await new Promise(resolve => setImmediate(resolve));
  drag();
  data["/api/state"] = {...state,instance:5};
  await tick();
  list.onpointerup({});
  assert.equal(posts.length,2);
  assert.equal(get("upcoming").firstChild.dataset.instance,5);
});

test("row menu survives a new arrival and rejects a vanished drag target", async () => {
  const song = eid => ({eid,title:String(eid)});
  const state = {instance:5, rev:0, queue:[1,2,3].map(song), notices:[]};
  const data = {"/api/state":state,"/api/cmd":{ok:true}};
  const {get, posts, tick} = await page("panel",data);
  const list = get("queue");
  list.firstChild.children[1].onclick();
  data["/api/state"] = {...state,queue:[1,2,3,4].map(song)};
  await tick();
  await get("menu-items").children[1].onclick();
  assert.deepEqual(posts,[{cmd:"q_move",instance:5,eid:1,target:2,after:true}]);
  await new Promise(resolve => setImmediate(resolve));
  list.firstChild.children[1].onclick();
  data["/api/state"] = {...state,queue:[1,3,4].map(song)};
  await tick();
  await get("menu-items").children[1].onclick();
  assert.equal(posts.length,1);
  assert.match(get("toasts").lastChild.textContent,/изменилась/);
});

test("autosave serializes changed fields, flushes typing and keeps failed edits", async () => {
  const state = {instance:5, rev:0, queue:[], notices:[]};
  const prefs = {instance:5, devices:[], music_sites:["youtube.com"], music_proxy:"", client_id:"old"};
  const data = {"/api/state":state,"/api/settings":prefs};
  const {get,run,posts,timers} = await page("panel",data,{URL});
  await run("loadSettings()");
  const theme = get("s-widget-theme"), proxy = get("s-proxy"), likes = get("s-likes");
  let done;
  data["/api/settings"] = new Promise(resolve => done=resolve);
  theme.value="orbit";
  const first = theme.onchange();
  theme.value="panorama"; theme.onchange();
  theme.value="deck"; theme.onchange();
  likes.value="25"; likes.oninput();
  likes.value="120"; likes.oninput();
  assert.equal(posts.length,1);
  data["/api/settings"]={ok:true};
  done({ok:true});
  await first;
  assert.equal(theme.value,"deck");
  assert.deepEqual(posts,[{instance:5,widget_theme:"orbit"},{instance:5,widget_theme:"deck"}]);
  await timers.get(500)();
  await likes.onchange();
  assert.deepEqual(posts.slice(2),[{instance:5,music_min_likes:120}]);
  assert.equal(get("toasts").children.length,0);
  proxy.value="https://invalid";proxy.oninput();
  await run("flushEdits()");
  assert.equal(posts.length,3);
  assert.equal(proxy["aria-invalid"],"true");
  assert.match(get("error-music_proxy").textContent,/http/);
  data["/api/settings"]={ok:false,error:"Диск заполнен"};
  proxy.value="http://localhost:9000";proxy.oninput();
  await run("flushEdits()");
  assert.equal(get("s-status").textContent,"Диск заполнен");
  assert.ok(!get("s-status-retry").classList.contains("hidden"));
  await run("loadSettings()");
  assert.equal(proxy.value,"http://localhost:9000");
  data["/api/settings"]={ok:true};
  await get("s-status-retry").onclick();
  assert.ok(get("s-status-retry").classList.contains("hidden"));
  assert.equal(posts.at(-1).music_proxy,"http://localhost:9000");
  proxy.value="";proxy.oninput();
  await run("flushEdits()");
  assert.equal(proxy["aria-invalid"],undefined);
  assert.equal(get("error-music_proxy").textContent,"");
  assert.deepEqual(posts.at(-1),{instance:5,music_proxy:""});
  likes.value="44";likes.oninput();
  await run("applyState({...S,instance:6})");
  await run("flushEdits()");
  assert.equal(posts.length,6);
});

test("client IDs are masked, explicitly saved and existing rewards autosave without creating a new reward", async () => {
  const state = {instance:5, rev:0, queue:[], notices:[]};
  const twitch = {client_id:"old-id", login:"streamer", busy:false, rewards:[]};
  const {get,run,posts,timers} = await page("panel",{
    "/api/state":state,"/api/twitch":twitch,"/api/settings":{ok:true},"/api/cmd":{ok:true}
  });
  await run("loadTwitch()");
  const cid = get("tw-client-id");
  get("tw-reveal").onclick();
  assert.equal(cid.type,"text");
  cid.onblur();
  assert.equal(cid.type,"password");
  cid.value="test-id";
  cid.oninput();
  await cid.onchange();
  await run("flushEdits()");
  await get("tw-login").onclick();
  assert.equal(posts.length,0);
  assert.ok(!get("tw-id-change").classList.contains("hidden"));
  assert.equal(get("tw-login").disabled,true);
  await get("tw-id-apply").onclick();
  assert.deepEqual(posts[0],{instance:5,client_id:"test-id"});
  assert.equal(get("tw-client-id").value,"test-id");
  get("tw-title").oninput();
  assert.equal(posts.length,1);
  get("tw-form").scrollIntoView=()=>{};
  run('editReward({id:"r9",title:"A",cost:9,cooldown:30,prompt:"old"})');
  get("tw-title").value="New title";get("tw-title").oninput();
  get("tw-cost").value="55";get("tw-cost").oninput();
  assert.equal(posts.length,1);
  await timers.get(700)();
  assert.deepEqual(posts[1],{cmd:"tw_update",instance:5,rid:"r9",title:"New title",cost:55,cooldown:30,prompt:"old"});
  await get("tw-cancel").onclick();
  assert.equal(posts.length,2);
});

test("a prepared transition does not show network loading and a long wait does", async () => {
  const state = {instance:1, rev:0, queue:[], notices:[], now:{eid:1,playing:true,title:"One"}};
  const {get,tick,timers} = await page("panel",{"/api/state":state});
  state.now={eid:2,title:"Two",loading:true,cached:true};
  await tick();
  assert.notEqual(get("state").textContent,"Загрузка…");
  timers.get(180)();
  assert.equal(get("state").textContent,"Запуск из кэша");
  assert.ok(!get("np-bar").classList.contains("loading"));
  state.now={eid:3,title:"Three",loading:true};
  await tick();
  timers.get(180)();
  assert.equal(get("state").textContent,"Загрузка…");
  state.now.loading=false;state.now.playing=true;
  await tick();
  assert.equal(get("state").textContent,"Сейчас играет");
});

test("stereo lights follow the correct side, release smoothly and keep mono centered", async () => {
  const state = {music_glow:true,instance:1,widget:"cover",now:{eid:1,session:1,title:"A",playing:true}};
  const {get,run} = await page("widget",{"/api/state":state});
  const draw=run("drawLevels");
  let t=0;
  const sample=(l,r)=>draw([-14,-26,-30,-24,-39,l,r],t+=17);
  const levels=()=>["bass-light","melody-light"].map(id=>+get(id).style.opacity);
  for (let i=0;i<30;i++) sample(-8,-120);
  const peak=levels();
  assert.ok(peak[0]>.1 && peak[0]<=.23 && peak[1]===0);
  sample(-120,-8);
  assert.ok(Math.abs(levels()[0]-peak[0])<.003 && levels()[1]>0 && levels()[1]<.003);
  for (let i=0;i<80;i++) {
    const last=levels();
    sample(-120,-8);
    assert.ok(levels().every((v,j)=>v<=.23 && Math.abs(v-last[j])<.009));
  }
  assert.ok(levels()[0]===0 && levels()[1]>.1);
  for (let i=0;i<90;i++) sample(-15,-15);
  assert.equal(levels()[0],levels()[1]);
  draw([1,2],t+=17);
  assert.deepEqual(levels(),[0,0]);
});

test("snare and cymbal transients move their outside bars under a louder bass", async () => {
  for (const [band,index] of [[3,0],[4,5]]) {
    const {run}=await page("widget",{"/api/state":{instance:1,widget:"mini",now:{eid:1,playing:true,title:"A"}}});
    const draw=run("drawLevels"), bars=run("bars[0]");
    const h=()=>parseFloat(bars[index].style.height);
    const db=[-10,-24,-23,-39,-39];
    for(let i=0;i<100;i++)draw(db,i*17);
    const before=h();
    db[band]=-29;draw(db,1700);
    const rise=h();
    assert.ok(rise>before+5 && rise<before+15);
    db[band]=-39;
    for(let i=1;i<=3;i++)draw(db,1700+17*i);
    assert.ok(h()>before+20 && h()>rise);
    for(let i=4;i<=25;i++)draw(db,1700+17*i);
    assert.ok(h()<before+2);
  }
});

test("cover opens the current entry and Jam adds only the remaining choices in one request", async () => {
  const state={instance:7,rev:0,notices:[],queue:[]};
  const data={"/api/state":state,"/api/cmd":{ok:true}};
  const {get,posts,tick}=await page("panel",data);
  assert.equal(get("np-open").disabled,true);
  assert.ok(get("b-jam").classList.contains("hidden"));
  state.now={eid:4,url:"javascript:alert(1)",title:"Seed"};
  await tick();
  await get("np-open").onclick();
  assert.equal(posts.length,0);
  state.now.url="https://youtu.be/abcdefghijk";
  await tick();
  assert.equal(get("np-open").disabled,false);
  await get("np-open").onclick();
  assert.deepEqual(posts.shift(),{cmd:"open_track",instance:7,eid:4});
  const results=["A","B","C"].map(title=>({title,url:"https://soundcloud.com/test/"+title}));
  data["/api/cmd"]={ok:true,instance:7,search_id:"mix",results};
  await get("b-jam").onclick();
  assert.deepEqual(posts.shift(),{cmd:"jam",instance:7,eid:4});
  assert.equal(get("jam-seed").textContent,"Seed");
  const rows=get("jam-found").children, all=get("jam-all");
  assert.equal(rows.length,3);
  assert.equal(rows[1].lastChild.firstChild.firstChild.href,"#i-plus");
  data["/api/cmd"]={ok:true,added:[results[1].url]};
  await rows[1].lastChild.onclick();
  assert.deepEqual(posts.shift(),{cmd:"jam_add",instance:7,search_id:"mix",urls:[results[1].url]});
  assert.equal(rows[1].lastChild.disabled,true);
  assert.equal(rows[1].lastChild.firstChild.firstChild.href,"#i-check");
  data["/api/cmd"]={ok:true,added:[results[0].url],skipped:[results[2].url]};
  await Promise.all([all.onclick(),all.onclick()]);
  assert.deepEqual(posts,[{cmd:"jam_add",instance:7,search_id:"mix",urls:[results[0].url,results[2].url]}]);
  assert.equal(all.disabled,true);
  assert.equal(get("jam-status").textContent,"В очереди 3 из 3");
  state.lang="en";
  await tick();
  assert.equal(get("menu-title").textContent,"Similar tracks");
  assert.equal(get("jam-status").textContent,"Queued 3 of 3");
  get("menu").close(); get("menu").onclose();
  assert.equal(get("jam-found").children.length,0);
  assert.equal(all.onclick,null);
});

test("Jam keeps a separate selection for a playlist and the temporary queue across fifty rows",async()=>{
  const state={instance:9,rev:0,notices:[],queue:[],now:{eid:7,title:"Seed",url:"https://youtu.be/abcdefghijk"}};
  const results=Array.from({length:50},(_,n)=>({title:"Song "+n,url:"https://soundcloud.com/test/"+n}));
  const urls=results.map(t=>t.url);
  const data={"/api/state":state,"/api/cmd":{ok:true,instance:9,search_id:"mix",playlists:[{id:"p",name:"Chill"}],queued:[urls[0]],results}};
  const {get,posts}=await page("panel",data);
  await get("b-jam").onclick();
  const target=get("jam-target"),all=get("jam-all"),first=get("jam-found").firstChild.lastChild;
  assert.equal(target.children[1].textContent,"Chill");
  assert.ok(first.disabled);
  assert.equal(get("jam-found").children.length,50);
  target.value="p"; target.onchange();
  assert.equal(first.disabled,false);
  assert.equal(all.lastChild,"Добавить все в плейлист");
  data["/api/cmd"]={ok:true,added:urls};
  await all.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"jam_add",instance:9,search_id:"mix",playlist_id:"p",urls});
  assert.equal(get("jam-status").textContent,"В плейлисте 50 из 50");
  target.value=""; target.onchange();
  assert.equal(get("jam-status").textContent,"В очереди 1 из 50");
  assert.equal(all.disabled,false);
  target.value="p"; target.onchange();
  assert.equal(all.disabled,true);
});

test("late Endless Jam start leaves the next dialog and its pending button alone", async () => {
  const state={instance:1,rev:0,notices:[],queue:[],now:{eid:8,title:"Seed",url:"https://youtu.be/abcdefghijk"}};
  const {get,run}=await page("panel",{"/api/state":state,
    "/api/cmd":{ok:true,instance:1,search_id:"new",results:[{title:"Song",url:"A"}]}});
  await get("b-jam").onclick();
  run("const oldFetch=fetch;let done;fetch=()=>new Promise(resolve=>{done=resolve})");
  const first=get("jam-loop").onclick();
  get("menu").close();get("menu").onclose();
  run("fetch=oldFetch");
  await get("b-jam").onclick();
  get("jam-loop").disabled=true;
  run("done({ok:true,json:async()=>({ok:true})})");
  await first;
  assert.equal(get("menu").open,true);
  assert.equal(get("jam-loop").disabled,true);
});

test("a late Jam cannot overwrite a newer search and failed additions can be retried", async () => {
  const state={instance:1,rev:0,notices:[],queue:[],now:{eid:8,title:"Seed",url:"https://youtu.be/abcdefghijk"}};
  const data={"/api/state":state,"/api/cmd":{ok:true,instance:1,search_id:"new",results:[{title:"New",url:"A"},{title:"Second",url:"B"}]}};
  const {get,posts,run}=await page("panel",data);
  run("const oldFetch=fetch; let done,oldSignal; fetch=(_,o)=>new Promise(resolve=>{done=resolve;oldSignal=o.signal})");
  const first=get("b-jam").onclick();
  get("menu").close(); get("menu").onclose();
  assert.ok(run("oldSignal.aborted"));
  run("fetch=oldFetch");
  await get("b-jam").onclick();
  run("done({ok:true,json:async()=>({ok:false,error:'Old'})})");
  await first;
  assert.equal(get("jam-found").children.length,2);
  data["/api/cmd"]={ok:false,added:["A"],error:"Full"};
  await get("jam-all").onclick();
  assert.match(get("jam-status").textContent,/Full/);
  assert.equal(get("jam-all").disabled,false);
  await get("jam-all").onclick();
  assert.deepEqual(posts.at(-1).urls,["B"]);
});

function artworkClient(extra = {}) {
  const calls = [], images = [], revoked = [];
  let blobs = 0;
  class Image {
    naturalWidth = 1280;
    set src(value) { images.push(value); this.url=value; }
    get src() { return this.url; }
    async decode() {}
  }
  const context = vm.createContext({
    AbortController, setTimeout, clearTimeout, queueMicrotask, Image,
    URL:{createObjectURL:()=>"blob:"+(++blobs), revokeObjectURL:url=>revoked.push(url)},
    document:{querySelectorAll:()=>[]},
    async fetch(path, options) {
      calls.push({path,options});
      return {ok:true,blob:async()=>({type:"image/jpeg",size:8976})};
    }, ...extra
  });
  const cache=vm.runInContext(readFileSync(join(__dirname,"../web/artwork.js"),"utf8")+"\nArtwork",context);
  return {cache, calls, images, revoked, Image};
}

test("panel, OBS, desktop and accepted requests use local artwork, including on failure", async () => {
  const url = "https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg";
  for (const name of ["panel","widget","desktop"]) {
    const {cache, calls, images, Image, revoked} = artworkClient();
    const state = {instance:7,proxy_revision:1,orders_seq:0,rev:0,widget:"cover",widget_theme:"island",
      notices:[],queue:[],paused:false,now:{eid:3,session:1,title:"A",playing:true,elapsed:1,thumbnail:url}};
    const desktop = name==="desktop";
    const globals = {Artwork:cache,Image};
    if (desktop) Object.assign(globals,{location:{hash:"",search:"?desktop=1"},URLSearchParams,window:{}});
    const {get,run,tick} = await page(desktop?"widget":name,{"/api/state":state,"/api/widget-state?desktop=true":state},globals);
    await cache.get(url).done;
    assert.equal(calls.length,1);
    const cover = () => name==="panel" ? get("np-cover").src : get("clipbox").style.backgroundImage;
    assert.match(cover(),/blob:1/);
    if (name==="panel") {
      for (const id of ["mini-art","widget-art"]) assert.equal(get(id).src,"blob:1");
    } else {
      run('receive({seq:1,id:2,user:"Viewer",status:"accepted",title:"New",thumbnail:"https://i1.sndcdn.com/art.jpg"})');
      await cache.get("https://i1.sndcdn.com/art.jpg").done;
      await new Promise(resolve=>setImmediate(resolve));
      if (!desktop) assert.match(get("n-cover").src,/^blob:/);
    }
    const before = calls.length;
    state.proxy_revision++;
    await tick();
    await new Promise(resolve=>setImmediate(resolve));
    assert.ok(revoked.includes("blob:1"));
    assert.ok(calls.length > before);
    assert.doesNotMatch(cover(),/blob:1\b/);
    for (const {path,options} of calls) {
      assert.equal(path,"/api/artwork");
      assert.equal(options.method,"POST");
      assert.equal(options.headers["X-Luma"],"1");
      assert.equal(options.credentials,"omit");
      assert.deepEqual(Object.keys(JSON.parse(options.body)),["url"]);
    }
    assert.ok(images.every(src=>src.startsWith("blob:")));
    cache.suspend();
  }
  const requests=[];
  const {cache,images,Image}=artworkClient({fetch:async (path,options)=>{
    requests.push(path);
    return {ok:false,status:407};
  }});
  const state={instance:1,orders_seq:0,widget:"cover",now:{eid:1,playing:true,title:"One",thumbnail:url}};
  const {get,run}=await page("widget",{"/api/state":state},{Artwork:cache,Image});
  run('receive({seq:1,id:2,user:"Viewer",status:"accepted",title:"New",thumbnail:"'+url+'"})');
  await cache.get(url).done;
  assert.ok(requests.length>0 && requests.every(path=>path==="/api/artwork"));
  assert.deepEqual(images,[]);
  assert.equal(get("n-cover").src,undefined);
  assert.doesNotMatch(get("clipbox").style.backgroundImage || "",/https?:/);
  cache.suspend();
});

test("a missing artwork bundle cannot turn a widget cover into a direct remote request",async()=>{
  const images=[];
  class Image { constructor(){images.push(this);} }
  const state={instance:1,widget:"cover",orders_seq:0,now:{eid:3,playing:true,title:"One",thumbnail:"https://i1.sndcdn.com/song.jpg"}};
  const {get,run}=await page("widget",{"/api/state":state},{Image});
  run('receive({seq:1,id:2,user:"Viewer",status:"accepted",title:"New",thumbnail:"//i1.sndcdn.com/cover.jpg"})');
  run('receive({seq:2,id:3,user:"Viewer",status:"accepted",title:"Next",thumbnail:"https://i1.sndcdn.com/queued.jpg"})');
  assert.deepEqual(images,[]);
  assert.equal(get("n-cover").src,undefined);
  assert.doesNotMatch(get("clipbox").style.backgroundImage || "",/sndcdn/);
});

test("a missed cover recovers on the same song and rapid skips release pending dock work",async()=>{
  let time=0, calls=0;
  const {cache,Image}=artworkClient({Date:{now:()=>time},fetch:async()=>{
    calls++;
    return {ok:calls>1,blob:async()=>({type:"image/jpeg",size:21})};
  }});
  const thumbnail="https://i1.sndcdn.com/demo.jpg";
  const state={instance:1,proxy_revision:1,widget:"cover",orders_seq:0,now:{eid:3,playing:true,title:"One",thumbnail}};
  const {get,tick}=await page("widget",{"/api/state":state},{Artwork:cache,Image});
  await cache.get(thumbnail).done;
  assert.equal(calls,1);
  time=19999;
  await tick();
  assert.equal(calls,1);
  time++;
  await tick();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(calls,2);
  assert.match(get("clipbox").style.backgroundImage,/blob:/);
  cache.suspend();
  const pending=[];
  const dock=artworkClient({fetch(path,{signal,body}){
    pending.push({url:JSON.parse(body).url,signal});
    return new Promise((resolve,reject)=>signal.addEventListener("abort",()=>reject(Error("abort"))));
  }}).cache;
  dock.warm({now:{thumbnail:"a"},cover_preload:["b","c","d","e","f"]});
  assert.equal(pending.length,2);
  dock.warm({now:{thumbnail:"z"},cover_preload:[]});
  assert.deepEqual(pending.map(x=>[x.url,x.signal.aborted]),[["a",true],["b",true],["z",false]]);
  dock.suspend();
});

test("visible playlist rows leave room for playback and release each temporary URL",async()=>{
  let see;
  const jobs=[], rows=[];
  const {cache,revoked}=artworkClient({
    document:{querySelectorAll:()=>rows},
    IntersectionObserver:class {constructor(fn){see=fn;} observe(){} unobserve(){}},
    fetch(path,options) {
      return new Promise(resolve=>jobs.push({
        path,src:JSON.parse(options.body).url,signal:options.signal,
        finish:()=>resolve({ok:true,blob:async()=>({type:"image/png",size:20})})
      }));
    }
  });
  cache.warm({instance:1,proxy_revision:0});
  const {run}=await page("panel",{"/api/state":{instance:1,proxy_revision:0,rev:0,queue:[],notices:[]}},{Artwork:cache});
  for (let i=0;i<20;i++) {
    const img=run('art("https://i.ytimg.com/row'+i+'.jpg")');
    Object.assign(img,{isConnected:true,decode:async()=>{}});
    rows.push(img);
  }
  assert.equal(jobs.length,0);
  see(rows.map(target=>({target,isIntersecting:true})));
  assert.equal(jobs.length,2);
  assert.equal(rows[0].src,undefined);
  const now=cache.get("https://i1.sndcdn.com/current.jpg");
  jobs[0].finish();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(jobs[2].src,"https://i1.sndcdn.com/current.jpg");
  assert.equal(rows[0].src,"blob:1");
  assert.deepEqual(revoked,["blob:1"]);
  see(rows.slice(1).map(target=>({target,isIntersecting:false})));
  assert.ok(jobs[1].signal.aborted);
  jobs[1].finish();
  jobs[2].finish();
  await now.done;
  assert.equal(jobs.length,3);
  assert.equal(rows[1].src,undefined);
  assert.ok(jobs.every(job=>job.path==="/api/artwork"));
  cache.warm({instance:1,proxy_revision:1});
  see([{target:rows[1],isIntersecting:true}]);
  jobs.at(-1).finish();
  await new Promise(resolve=>setImmediate(resolve));
  assert.match(rows[1].src,/^blob:/);
  cache.suspend();
});

test("album rows reuse a pending playback cover without occupying the second slot",async()=>{
  const src="https://i.ytimg.com/vi/abcdefghijk/mqdefault.jpg";
  const high=src.replace("mqdefault","maxresdefault"),other="https://i.scdn.co/image/b";
  const requests=[];
  let see,release;
  const {cache,Image}=artworkClient({
    IntersectionObserver:class {constructor(fn){see=fn;} observe(){} unobserve(){}},
    fetch:async(path,{body})=>{
      const {url}=JSON.parse(body);
      requests.push(url);
      if(url===high)await new Promise(resolve=>{release=resolve;});
      return {ok:true,blob:async()=>({type:"image/jpeg",size:8976})};
    }
  });
  const hot=cache.get(src);
  const rows=[src.replace("mqdefault","hqdefault"),src,src,other].map(url=>{
    const row=Object.assign(new Image(),{isConnected:true});
    cache.tile(row,url,false);
    return row;
  });
  see(rows.map(target=>({target,isIntersecting:true})));
  await new Promise(resolve=>setImmediate(resolve));
  see([{target:rows[2],isIntersecting:false}]);
  const before=rows.map(row=>row.src);
  release();await hot.done;
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(requests,[high,other]);
  assert.match(before[3],/^blob:/);
  assert.equal(rows[0].src,hot.url);
  assert.equal(rows[1].src,hot.url);
  assert.equal(rows[2].src,undefined);
});

test("a visible row can fetch its original cover after a skipped song releases it",async()=>{
  const src="https://i.ytimg.com/vi/abcdefghijk/mqdefault.jpg";
  const requests=[];
  let see;
  const {cache,Image}=artworkClient({
    IntersectionObserver:class {constructor(fn){see=fn;} observe(){} unobserve(){}},
    fetch:async(path,{body,signal})=>{
      const {url}=JSON.parse(body);
      requests.push(url);
      if(url!==src)await new Promise(resolve=>signal.addEventListener("abort",resolve));
      return {ok:true,blob:async()=>({type:"image/jpeg",size:8976})};
    }
  });
  const image=Object.assign(new Image(),{isConnected:true});
  cache.warm({now:{thumbnail:src}});
  cache.tile(image,src,false);
  see([{target:image,isIntersecting:true}]);
  assert.equal(requests.length,1);
  cache.warm({});
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(requests,[src.replace("mqdefault","maxresdefault"),src]);
  assert.match(image.src,/^blob:/);
});

test("a paused album thumbnail waits for another visible visit after the deadline",async()=>{
  let see,now=0,calls=0;
  const watched=new Set();
  const {cache}=artworkClient({Date:{now:()=>now},IntersectionObserver:class {
    constructor(fn){see=fn;} observe(image){watched.add(image);} unobserve(image){watched.delete(image);}
  },fetch:async()=>{
    calls++;
    if(now<60000)return {ok:false,status:429,headers:{get:()=>"60"}};
    return {ok:true,blob:async()=>({type:"image/jpeg",size:8976})};
  }});
  const image=Object.assign(element(),{isConnected:true,decode:async()=>{}});
  cache.tile(image,"https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg",false);
  const visit=async()=>{
    assert.ok(watched.has(image));
    for(const isIntersecting of [false,true])see([{target:image,isIntersecting}]);
    await new Promise(resolve=>setImmediate(resolve));
  };
  await visit();now=59999;await visit();
  assert.equal(calls,1);
  now=60000;await visit();
  assert.equal(calls,2);
  assert.equal(image.src,"blob:1");
  assert.ok(!watched.has(image));
});

test("a throttled YouTube cover stops resolution fallbacks until the local retry time",async()=>{
  for (const status of [429,503]){
    let now=1000;
    const calls=[];
    const {cache}=artworkClient({Date:{now:()=>now},fetch:async(path,{body})=>{
      assert.equal(path,"/api/artwork");
      const {url}=JSON.parse(body);
      calls.push(url);
      if(now<61000&&url.includes("ytimg.com"))
        return {ok:false,status,headers:{get:k=>k.toLowerCase()==="retry-after"?"60":null}};
      return {ok:true,blob:async()=>({type:"image/jpeg",size:8976})};
    }});
    const src="https://i.ytimg.com/vi/abcdefghijk/mqdefault.jpg";
    const first=cache.get(src);
    await first.done;
    assert.deepEqual(calls,[src.replace("mqdefault","maxresdefault")]);
    now=60999;
    assert.equal(cache.get(src.replace("mqdefault","hqdefault")),first);
    await cache.get("https://i.scdn.co/image/a").done;
    assert.equal(calls.length,2);
    now=61000;
    await cache.get(src).done;
    assert.equal(calls.length,3);
    assert.ok(cache.get(src).url);
  }
});

test("artwork cache reuses decoded covers by video, falls back on 404 and releases old blobs", async () => {
  const requests=[],revoked=[];
  let n=0;
  const context=vm.createContext({
    AbortController, setTimeout, clearTimeout,
    Image:class { naturalWidth=1280; async decode() {} },
    URL:{createObjectURL:()=>"blob:"+(++n), revokeObjectURL:url=>revoked.push(url)},
    async fetch(path,{body}) {
      const {url}=JSON.parse(body);
      requests.push(url);
      return {ok:!/\/missing0001\/(?:maxres|sddefault)/.test(url),blob:async()=>({type:"image/jpeg",size:8976})};
    }
  });
  const cache=vm.runInContext(readFileSync(join(__dirname,"../web/artwork.js"),"utf8")+"\nArtwork",context);
  const src="https://i.ytimg.com/vi/abcdefghijk/mqdefault.jpg";
  cache.warm({cover_preload:[src]});
  const hot=cache.get(src.replace("mqdefault","hqdefault"));
  await hot.done;
  assert.equal(hot.url,"blob:1");
  assert.deepEqual(requests,[src.replace("mqdefault","maxresdefault")]);
  await cache.get(src.replace("abcdefghijk","missing0001")).done;
  assert.match(requests.at(-2),/sddefault.jpg$/);
  assert.match(requests.at(-1),/hqdefault.jpg$/);
  cache.warm({}); // Playback ended. Every cover can now be evicted.
  for(let i=0;i<11;i++)await cache.get("https://example.test/cover"+i+".jpg").done;
  assert.deepEqual(revoked,["blob:1"]);
  await cache.get("https://i1.sndcdn.com/artworks-123-large.jpg").done;
  assert.match(requests.at(-1),/-t1080x1080\.jpg$/);
  await cache.get("https://i1.sndcdn.com/artworks-456-t1500x1500.jpg").done;
  assert.match(requests.at(-1),/-t1500x1500\.jpg$/);
});

test("turning off a widget releases its warm artwork even while audio keeps playing", async () => {
  const state={instance:1,widget:"cover",now:{eid:3,playing:true,title:"Song"},cover_preload:["next"]};
  const warm=[];
  const {tick}=await page("widget",{"/api/state":state},{Artwork:{warm:s=>warm.push(s.cover_preload || [])}});
  state.widget="off";
  await tick(); await tick();
  state.widget="cover";
  await tick();
  assert.deepEqual(warm.map(v=>Array.from(v)),[["next"],[],["next"]]);
});

test("viewer preloads one cover, cancels displaced lookahead and releases all pending images on suspension",async()=>{
  const calls=[];
  const context=vm.createContext({
    AbortController, setTimeout, clearTimeout, Image:class {},
    fetch(path,{body,signal}){
      const {url}=JSON.parse(body);
      calls.push({url,signal});
      return new Promise((resolve,reject)=>signal.addEventListener("abort",()=>reject(Error("abort"))));
    }
  });
  const cache=vm.runInContext(readFileSync(join(__dirname,"../web/artwork.js"),"utf8")+"\nArtwork",context);
  const s={now:{thumbnail:"now",playing:true},cover_preload:["next","later","last"]};
  cache.warm(s,true); cache.warm(s,true);
  assert.deepEqual(calls.map(c=>c.url),["now","next"]);
  s.cover_preload.shift(); cache.warm(s,true);
  assert.deepEqual(calls.map(c=>c.signal.aborted),[false,true,false]);
  s.now.playing=false; cache.warm(s,true);
  assert.ok(calls[2].signal.aborted);
  cache.suspend();
  assert.ok(calls.every(c=>c.signal.aborted));
  cache.warm(s,true);
  assert.equal(calls.length,4);
  cache.suspend();
});

test("suspending a custom theme releases the design without loading another stylesheet",()=>{
  const styles=[];
  let destroyed=0, href;
  const link=Object.defineProperty(element(),"href",{get(){return href;},set(v){styles.push(v);href=v;}});
  const context=vm.createContext({
    document:{documentElement:element(),createElement:tag=>tag==="link"?link:element()},
    matchMedia:()=>({matches:false}),
    ResizeObserver:class {observe(){}},
    WidgetDesigns:{variants:{deck:"deck",cat:"cat"},mountDesign(host,frame,video,name){
      return {name,material(){},destroy(){destroyed++;}};
    }}
  });
  const w=vm.runInContext(readFileSync(join(__dirname,"../web/widget-themes.js"),"utf8")+"\nWidgetThemes",context);
  const api=w.mount({attachShadow:()=>element()});
  api.select("deck");
  api.select("island");
  assert.equal(destroyed,1);
  api.select("deck");
  api.select("cat");
  assert.deepEqual(styles,["/widget-designs.css"]);
});

test("pending Deck and Jelly covers belong to visible slots even if prefetch stops on pause",()=>{
  const pending=new Map();
  const context=vm.createContext({
    AbortController, setTimeout, clearTimeout, Image:class {},
    fetch(path,{body,signal}){
      const {url}=JSON.parse(body);
      pending.set(url,signal);
      return new Promise((resolve,reject)=>signal.addEventListener("abort",()=>reject(Error("abort"))));
    }
  });
  const cache=vm.runInContext(readFileSync(join(__dirname,"../web/artwork.js"),"utf8")+"\nArtwork",context);
  const s={widget_theme:"deck",now:{playing:true},cover_preload:["a"],poster_cards:[{thumbnail:"a"},{thumbnail:"b"}]};
  cache.warm(s,true);
  assert.equal(pending.size,1);
  const first=cache.get("a"),second=cache.get("b");
  s.now.playing=false;
  s.cover_preload=[];
  cache.warm(s,true);
  for(let i=0;i<14;i++) cache.get("tile"+i);
  assert.equal(cache.get("a"),first);
  assert.equal(cache.get("b"),second);
  assert.ok(!first.controller.signal.aborted && !second.controller.signal.aborted);
  s.widget_theme="jelly";
  cache.warm(s,true);
  assert.ok(!first.controller.signal.aborted && second.controller.signal.aborted);
  cache.warm({},true);
  assert.ok(first.controller.signal.aborted);
  cache.suspend();
});

test("playlist browsing preserves playback artwork and releases cold images without refetching", async () => {
  const requests=[], revoked=[];
  let blobs=0, finish;
  const slow=new Promise(resolve=>finish=resolve);
  const context=vm.createContext({
    AbortController, setTimeout, clearTimeout,
    Image:class { naturalWidth=1280; async decode() { this.decoded=true; } },
    URL:{createObjectURL:()=>"blob:"+(++blobs), revokeObjectURL:url=>revoked.push(url)},
    async fetch(path,{body}) {
      const {url}=JSON.parse(body);
      requests.push(url);
      return {ok:true, blob:async()=>{
        if (url.endsWith("slow")) await slow;
        return {type:"image/jpeg",size:8976};
      }};
    }
  });
  const cache=vm.runInContext(readFileSync(join(__dirname,"../web/artwork.js"),"utf8")+"\nArtwork",context);
  const src=i=>"https://example.test/"+i;
  const state={now:{thumbnail:src(0)},cover_preload:[1,2,3,4,5].map(src)};
  cache.warm(state);
  const hot=[0,1,2,3,4,5].map(i=>cache.get(src(i)));
  await Promise.all(hot.map(entry=>entry.done));
  const pending=cache.get(src("slow"));
  const tiles=[];
  for(let i=6;i<30;i++) {
    const tile=cache.get(src(i));
    await tile.done;
    tiles.push(tile);
  }
  finish();
  await pending.done;
  assert.equal(blobs,30); // No decode of the evicted late response.
  assert.equal(revoked.length,18);
  cache.warm(state);
  assert.ok(hot.every((entry,i)=>entry.image && !revoked.includes(entry.url) && cache.get(src(i))===entry));
  assert.ok(tiles.every(entry=>!entry.image));
  const restored=cache.get(src(29));
  await restored.done;
  assert.equal(restored.image.src,"blob:30");
  assert.equal(restored.image.decoded,true);
  assert.equal(requests.length,31);
  // A new priority track must not displace the five covers still in the new lookahead.
  for(let i=24;i<30;i++) cache.get(src(i));
  cache.warm({now:{thumbnail:src(30)},cover_preload:[0,1,2,3,4].map(src)});
  await cache.get(src(30)).done;
  assert.equal(requests.length,32);
  cache.warm({});
  assert.ok(hot.every(entry=>!entry.image));
});

test("palette interpolates from the visible color across interrupted transitions and respects the switch", async () => {
  let frame;
  const {run,get}=await page("widget",{"/api/state":{instance:1,widget:"cover"}},{
    performance:{now:()=>0},requestAnimationFrame:cb=>{frame=cb;return 1},cancelAnimationFrame:()=>{frame=null}
  });
  const tint=()=>run("document.documentElement.style['--tint']");
  run("setTint([255,0,0],[255,0,0]);setTint([0,0,255],[0,0,255],.75,true)");
  assert.equal(tint(),"rgb(255,0,0)");
  frame(390);
  assert.equal(tint(),"rgb(180,0,180)");
  run("setTint([0,255,0],[0,255,0],.75,true)");
  frame(0);assert.equal(tint(),"rgb(180,0,180)");
  frame(780);assert.equal(tint(),"rgb(0,255,0)");
  get("island").classList.remove("cover-motion");
  run("setTint([255,0,0],[255,0,0],.75,true)");
  assert.equal(tint(),"rgb(255,0,0)");
  assert.equal(frame,null);
});

test("late artwork updates the dock without rewinding playback time", async () => {
  let ready, now=100;
  const entry={done:new Promise(resolve=>ready=resolve),preview:""};
  const state={instance:1,rev:0,queue:[],notices:[],now:{eid:1,playing:true,title:"One",elapsed:8,thumbnail:"one"}};
  const {get,run}=await page("panel",{"/api/state":state},{
    Artwork:{get:()=>entry,warm(){}},performance:{now:()=>now}
  });
  const start=run("at");
  now+=750;
  entry.url="blob:one";
  ready();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(get("np-cover").src,"blob:one");
  assert.equal(run("at"),start);
});

test("Twitch refresh repair keeps the secret out of settings and clears the field", async () => {
  const twitch={client_id:"client",login:"",busy:false,rewards:[],secret_required:true,client_issue:"Twitch требует Client Secret"};
  const state={instance:4,rev:0,queue:[],notices:[],twitch};
  const {get,posts,run}=await page("panel",{"/api/state":state,"/api/twitch":twitch,"/api/cmd":{ok:true}});
  await run("loadTwitch()");
  assert.match(get("tw-who").textContent,/Client Secret/);
  assert.equal(get("tw-login").disabled,false);
  assert.ok(!get("tw-secret-settings").classList.contains("hidden"));
  get("tw-secret").value="local-only";
  await run("loadTwitch()");
  assert.equal(get("tw-secret").value,"local-only");
  await get("tw-login").onclick();
  assert.equal(get("tw-secret").value,"");
  assert.deepEqual(posts,[{cmd:"tw_login",instance:4,client_id:"client",client_secret:"local-only"}]);
  twitch.secret_required=false;
  twitch.client_issue=null;
  await run("loadTwitch()");
  assert.ok(get("tw-secret-settings").classList.contains("hidden"));
  await get("tw-login").onclick();
  assert.deepEqual(posts[1],{cmd:"tw_login",instance:4,client_id:"client"});
});

test("an ineligible channel offers a local order and an explicit retry", async () => {
  const twitch={login:"channel",online:false,points_unavailable:true,rewards:[]};
  const state={instance:4,rev:0,queue:[],notices:[],twitch};
  const {get,posts,run}=await page("panel",{"/api/state":state,"/api/twitch":twitch,"/api/cmd":{ok:true}});
  await run("loadTwitch()");
  assert.match(get("tw-who").textContent,/Баллы канала недоступны/);
  assert.ok(get("tw-form").classList.contains("hidden"));
  assert.ok(!get("tw-test").classList.contains("hidden"));
  assert.equal(posts.length,0);
  get("tw-test-query").value="  artist song  ";
  await get("tw-test-send").onclick();
  assert.deepEqual(posts[0],{cmd:"test_order",instance:4,text:"artist song"});
  assert.equal(get("tw-test-query").value,"");
  await get("tw-recheck").onclick();
  assert.deepEqual(posts[1],{cmd:"tw_retry_points",instance:4});
  twitch.points_unavailable=false;
  twitch.online=true;
  await run("loadTwitch()");
  assert.ok(get("tw-test").classList.contains("hidden"));
  assert.ok(!get("tw-form").classList.contains("hidden"));
});

test("a kick and a treble attack move opposite highlights over steady loud audio", async () => {
  const {run,get}=await page("widget",{"/api/state":{music_glow:true,instance:1,widget:"mini",now:{eid:1,playing:true,title:"A"}}});
  const draw=run("drawLevels"), halo=get("halo").style;
  let t=0;
  const sample=(bass,high)=>draw([bass,-23,-24,high,-31,-8,-8],t+=17);
  for(let i=0;i<80;i++)sample(-19,-29);
  const x=key=>parseFloat(halo.getPropertyValue(key));
  const l=x("--lx"), r=x("--rx"), dim=+halo.opacity;
  sample(-10,-29);
  assert.ok(+halo.opacity < dim+.003 && x("--lx")>l+.8 && Math.abs(x("--rx")-r)<.2);
  sample(-19,-19);
  assert.ok(x("--rx")<r-.5);
  for(let i=0;i<8;i++)sample(-19,-29);
  assert.ok(dim>.38 && dim<.5);
  assert.ok(+halo.opacity > dim+.014 && +halo.opacity < dim+.032);
  for(let i=0;i<90;i++)sample(-19,-29);
  assert.ok(Math.abs(+halo.opacity-dim)<.007);
});

test("the dock marks a delayed selection without hiding or replacing the playing song", async () => {
  const song={eid:2,title:"Second",kind:"manual",artist:"B"};
  const playlist={title:"Third",artist:"C",url:"https://example.test/3"};
  const state={instance:1,rev:0,queue:[],personal_queue:[song],active:"abc",upcoming:[playlist],notices:[],
    now:{eid:1,playing:true,title:"First",artist:"A",elapsed:6,duration:50}};
  const {get,tick}=await page("panel",{"/api/state":state});
  state.pending=song;
  await tick();
  const row=get("personal-queue").children[0];
  assert.ok(row.classList.contains("switching"));
  assert.equal(get("np-title").textContent,"First");
  assert.match(get("state").textContent,/Включаю.*Second/);
  assert.match(get("mini-artist").textContent,/Second/);
  assert.ok(!get("np-bar").classList.contains("loading"));
  state.pending={...playlist,eid:3,playlist_id:"abc"};
  await tick();
  assert.ok(!row.classList.contains("switching"));
  assert.ok(get("upcoming").children[0].classList.contains("switching"));
  assert.match(get("state").textContent,/Third/);
  state.pending=null;
  await tick();
  assert.equal(get("state").textContent,"Сейчас играет");
  assert.equal(get("mini-artist").textContent,"A");
  assert.ok(!get("upcoming").children[0].classList.contains("switching"));
});

test("music light is opt-in even on a legacy snapshot",async()=>{
  const {get,run}=await page("widget",{"/api/state":{instance:1,widget:"mini",now:{eid:2,playing:true,title:"A"}}});
  for(let i=0;i<30;i++)run("drawLevels([-10,-19,-22,-20,-26,-8,-9],"+(i*17)+")");
  assert.equal(+get("halo").style.opacity,0);
  assert.ok(!get("island").classList.contains("music-glow"));
});

test("seeking into loud music learns the new spectrum without a six-bar flash", async () => {
  const state={instance:1,widget:"mini",now:{eid:3,session:1,title:"A",playing:true}};
  const {run,tick}=await page("widget",{"/api/state":state});
  const bars=run("bars[0]"), draw=run("drawLevels");
  let time=0;
  for (const step of [17,33,66]) {
    draw([-42,-48,-44,-47,-54],time+=step);
    state.now.session++;
    await tick();
    for(const level of [-60,-44,-27,...Array(18).fill(-14)]) {
      draw([level,level-4,level-12,level-16,level-25],time+=step);
      const h=Array.from(bars,b=>parseFloat(b.style.height));
      assert.ok(Math.max(...h)<77, h.join(","));
    }
    assert.ok(parseFloat(bars[2].style.height)>43);
  }
});

test("loud peaks brighten the accented bar and decay before the next beat",async()=>{
  const {run,get}=await page("widget",{"/api/state":{instance:1,widget:"mini",music_glow:false,
    now:{eid:2,session:1,title:"A",playing:true}}});
  const draw=run("drawLevels"), bars=run("bars");
  let t=0;
  function bass(db) {
    draw([db,-24,-23,-28,-29,-14,-13],t+=17);
    const height=Array.from(bars[0],b=>parseFloat(b.style.height));
    const shine=bars.map(group=>Array.from(group,b=>+b.style.getPropertyValue("--shine")));
    assert.deepEqual(shine[0],shine[1]);
    assert.equal(+get("halo").style.opacity,0);
    return {h:height[2],brightness:shine[0][2],edge:shine[0][0]};
  }
  for(let i=0;i<80;i++)bass(-19);
  const rest=bass(-19);
  const hit=Array.from({length:15},(_,i)=>bass(i<3?-5:-19));
  const top=hit.reduce((a,b)=>a.h>b.h?a:b);
  assert.ok(top.h>rest.h+24 && top.brightness>rest.brightness+.15);
  assert.ok(top.brightness>top.edge+.25);
  const i=hit.indexOf(top);
  assert.ok(hit[i+1].h>rest.h+10);
  assert.ok(hit[i+4].h<rest.h+(top.h-rest.h)*.5);
  draw([],t+=17);
  assert.ok(bars.every(group=>group.every(bar=>bar.style.getPropertyValue("--shine")==="")));
});

test("canvas setup saves only the changed preference and clears a pasted OBS password",async()=>{
  const state={instance:7,widget:"mini",queue:[],notices:[],obs_canvas:false};
  const prefs={ok:true,instance:7,devices:[],music_sites:[],obs_port:4455};
  const {get,posts,run}=await page("panel",{"/api/state":state,"/api/settings":prefs});
  await run("loadSettings()");
  const box=get("s-obs-canvas"), port=get("s-obs-port"), secret=get("s-obs-password");
  assert.ok(get("obs-link").classList.contains("hidden"));
  assert.equal(port.value,"4455");
  box.checked=true;
  await box.onchange();
  assert.ok(!get("obs-setup").open);
  assert.deepEqual(posts.at(-1),{instance:7,obs_canvas:true});
  port.value="65536";
  await port.onchange();
  assert.equal(posts.length,1);
  port.value="4456";
  await port.onchange();
  assert.deepEqual(posts.at(-1),{instance:7,obs_port:4456});
  secret.value="test-key";
  secret.oninput({inputType:"insertFromPaste"});
  await run("drainEdits()");
  assert.equal(secret.value,"");
  assert.deepEqual(posts.at(-1),{instance:7,obs_password:"test-key",expected_obs_port:4456});
  run("obsStatus('ready')");
  assert.equal(get("obs-setup").open,false);
  await get("obs-forget").onclick();
  assert.deepEqual(posts.at(-1),{instance:7,obs_password:"",expected_obs_port:4456});
});

test("stop list and Twitch sheets leave the dock and settings scroll position in place", async () => {
  const {get,run,tick} = await page("panel",{
    "/api/state":{instance:1,rev:1,queue:[],notices:[],twitch:{login:"host"}},
    "/api/settings":{instance:1,devices:[],music_sites:[]},
    "/api/twitch":{login:"host",rewards:[]},
    "/api/library":{instance:1,rev:1,lists:[],blacklist:["first"]}
  });
  run("go('set')");
  const content=get("content"), sheet=get("pref-sheet");
  content.scrollTop=451;
  for (const name of ["tw","ban"]) {
    run("go('"+name+"')");
    await tick();
    assert.equal(run("tab"),"set");
    assert.equal(sheet.open,true);
    assert.equal(sheet.dataset.view,name);
    assert.equal(get("t-"+name).classList.contains("hidden"),false);
    get("sheet-back").onclick();
    sheet.onclose();
    assert.equal(sheet.open,false);
    assert.equal(content.scrollTop,451);
  }
  assert.equal(get("s-banned").textContent,"1");
});

test("donation settings autosave valid currency rows and allow a blank prefix without exposing keys", async()=>{
  const state={instance:8,rev:0,queue:[],notices:[]};
  const prefs={instance:8,music_sites:["youtube.com"],devices:[],donation_rules:{
    enabled:true,priority:true,mode:"link_or_command",command:"!трек",ranges:[{currency:"RUB",min:"100",max:"200"}]}};
  const data={"/api/state":state,"/api/settings":prefs,"/api/donations":{ok:true,instance:8,sources:{},query:"Song"}};
  const {get,run,posts}=await page("panel",data);
  await run("loadSettings()");
  data["/api/settings"]={ok:true};
  get("open-donations").onclick();
  assert.equal(get("pref-sheet").dataset.view,"paid");
  assert.equal(get("paid-enable").checked,true);
  get("paid-command").value="";
  await get("paid-command").onchange();
  assert.equal(posts[0].donation_rules.command,"");
  assert.match(get("paid-hint").textContent,/любое непустое/);
  get("paid-mode").value="command";
  await get("paid-mode").onchange();
  assert.match(get("paid-error").textContent,/команду/);
  assert.equal(posts.length,1);
  get("paid-mode").value="link";
  await get("paid-mode").onchange();
  await get("currency-add").onclick();
  const usd=get("paid-ranges").lastChild.children;
  assert.equal(usd[0].value,"USD");
  usd[1].value="1,99";usd[1].oninput();await usd[1].onchange();
  assert.equal(posts.at(-1).donation_rules.ranges[1].min,"1.99");
  usd[2].value="1";usd[2].oninput();await usd[2].onchange();
  assert.match(get("paid-error").textContent,/границу/);
  usd[2].value="2";usd[2].oninput();await usd[2].onchange();
  get("test-tab").onclick();
  await get("try-paid").onclick();
  assert.equal(posts.at(-1).action,"preview");
  assert.match(get("sample-result").textContent,/Song/);
  get("feed-tab").onclick();
  run("providerFields.get('donatex').field.value='fake-key'");
  get("sheet-back").onclick();get("pref-sheet").onclose();
  assert.equal(run("providerFields.get('donatex').field.value"),"");
  assert.ok(!JSON.stringify(posts).includes("fake-key"));
});

test("donation checks explain the result and only an explicit test queues a validated track", async()=>{
  const state={instance:8,rev:0,queue:[],notices:[]};
  const data={"/api/state":state,"/api/settings":{instance:8,devices:[],music_sites:["youtube.com"],donation_rules:{
    enabled:false,priority:true,mode:"link_or_command",command:"!трек",ranges:[{currency:"RUB",min:"21",max:""}]}},
    "/api/donations":{ok:true,query:"Кино — Кукушка"},"/api/cmd":{ok:true}};
  const {get,run,posts}=await page("panel",data);
  await run("loadSettings()");
  get("open-donations").onclick();
  get("test-tab").onclick();
  const result=get("sample-result"), send=get("queue-paid");
  await get("try-paid").onclick();
  assert.equal(posts.length,1);
  assert.equal(posts[0].action,"preview");
  assert.match(result.textContent,/Кино — Кукушка/);
  assert.match(result.textContent,/не добавлен/);
  data["/api/donations"]={ok:false,error:"Сумма вне диапазона"};
  await send.onclick();
  assert.equal(posts.length,2);
  assert.match(result.textContent,/Сумма вне диапазона/);
  assert.ok(result.classList.contains("error"));
  data["/api/donations"]={ok:true,query:"Кино — Кукушка"};
  const request=send.onclick();
  assert.ok(send.disabled && get("try-paid").disabled);
  assert.ok(result.textContent.includes("Проверяю"));
  await send.onclick();
  await request;
  assert.deepEqual(posts.map(p=>p.action || p.cmd),["preview","preview","preview","test_order"]);
  assert.deepEqual(posts.at(-1),{cmd:"test_order",instance:8,text:"Кино — Кукушка"});
  assert.match(result.textContent,/очеред/);
  assert.ok(!result.classList.contains("error") && !send.disabled);
  data["/api/cmd"]={ok:false,error:"Слишком длинный трек"};
  await send.onclick();
  assert.match(result.textContent,/Слишком длинный трек/);
  assert.ok(result.classList.contains("error"));
  const stale=send.onclick();
  get("sample-text").oninput();
  await stale;
  assert.equal(posts.at(-1).action,"preview");
  assert.equal(result.textContent,"");
});

test("healthy OBS connections use header badges and recover their setup prompts when offline", async()=>{
  const {get,run}=await page("panel",{"/api/state":{instance:5,rev:0,queue:[],notices:[]}});
  const hidden=id=>get(id).classList.contains("hidden");
  run('updateBridge({bridge:{online:true,api:true,shader:true,glass:true,audio:true,receiving:true}})');
  for(const name of ["audio","widget"]){
    assert.ok(hidden(name+"-notice"));
    assert.ok(!hidden(name+"-ready"));
  }
  run('updateBridge({obs_status:"missing",bridge:{online:true,api:true,audio:true,receiving:false}})');
  for(const name of ["audio","widget"]){
    assert.ok(!hidden(name+"-notice"));
    assert.ok(hidden(name+"-ready"));
  }
  assert.equal(get("bridge-install").textContent,"Добавить виджет");
  assert.equal(get("bridge-audio").textContent,"Проверить");
});

test("donation storage failures and recovery are visible in both dock languages", async()=>{
  for (const lang of ["en","ru"]) {
    const source={saved:true,status:"online",unsaved:true};
    const feeds={instance:8,ok:true,receipts_ready:false,sources:{donatex:source}};
    const {run,get}=await page("panel",{
      "/api/state":{instance:8,lang,language:lang,rev:0,queue:[],notices:[]},
      "/api/settings":{instance:8,lang,language:lang,music_sites:[],devices:[]},
      "/api/donations":feeds
    });
    await run("loadSettings()");
    get("open-donations").onclick();get("feed-tab").onclick();
    await run("refreshFeeds()");
    const dx=run("providerFields.get('donatex')");
    const warning=get("feed-warning");
    assert.equal(run("tr(STATUS.interrupted)"),lang==="en"?"Interrupted":"прерван");
    assert.match(warning.textContent,/donation-receipts\.json/);
    assert.ok(!warning.classList.contains("hidden"));
    assert.equal(dx.status.textContent,lang==="en"?"Requests paused":"Приём приостановлен");
    assert.ok(!dx.status.classList.contains("online"));
    feeds.receipts_ready=true;
    feeds.history_blocked=true;
    await run("refreshFeeds()");
    assert.match(warning.textContent,lang==="en"?/history files/:/файлы истории/);
    feeds.history_blocked=false;
    await run("refreshFeeds()");
    assert.ok(warning.classList.contains("hidden"));
    assert.match(dx.result.textContent,lang==="en"?/retry saving/:/Повторю сохранение/);
    assert.ok(!dx.status.classList.contains("online"));
    source.unsaved=false;
    await run("refreshFeeds()");
    assert.ok(dx.status.classList.contains("online"));
    assert.equal(dx.result.textContent,"");
  }
});

test("DonatePay groups RU and EU with separate keys, Donatello accepts a widget link",async()=>{
  for (const lang of ["ru","en"]) {
    const sources={donatepay_ru:{status:"off",saved:false},donatepay_eu:{status:"off",saved:false},donatello:{status:"off",saved:false}};
    const {get,run,posts}=await page("panel",{
      "/api/state":{instance:5,lang,language:lang,rev:0,queue:[],notices:[]},
      "/api/settings":{instance:5,lang,language:lang,music_sites:[],devices:[]},
      "/api/donations":{instance:5,ok:true,sources}
    });
    await run("loadSettings()");
    get("open-donations").onclick();get("feed-tab").onclick();
    await run("refreshFeeds()");
    assert.equal(run("payGroup.children.length"),4);
    assert.equal(get("feed-list").children.filter(el=>el===run("payGroup")).length,1);
    for (const [provider,url] of [["donatepay_ru","https://donatepay.ru/page/api"],["donatepay_eu","https://donatepay.eu/page/api"],["donatello","https://donatello.to/panel/doc-api"]]) {
      const source=sources[provider], controls=run("providerFields.get('"+provider+"')");
      const {field,connect,status,result,disconnect,form}=controls;
      assert.equal(field.type,"password");
      assert.match(field.placeholder,lang==="en"?/API key/:/Ключ API/);
      assert.equal(run("providers.find(row=>row[0]==='"+provider+"')[4]"),url);
      const token=provider==="donatello"?"https://donatello.to/widget/abc/token/test-secret":"test-"+provider;
      field.value=" "+token+" ";
      await connect.onclick();
      assert.deepEqual(posts.at(-1),{instance:5,action:"connect",provider,token});
      assert.equal(field.value,"");
      source.saved=true;
      source.status="invalid_key";
      await run("refreshFeeds()");
      assert.ok(form.classList.contains("hidden"));
      assert.match(result.textContent,lang==="en"?/Access denied/:/отклонил доступ/);
      source.status="limited";
      await run("refreshFeeds()");
      assert.match(result.textContent,lang==="en"?/retry automatically/:/автоматически/);
      assert.ok(!status.classList.contains("online"));
      source.status="fallback";
      await run("refreshFeeds()");
      assert.match(result.textContent,lang==="en"?/trying to reconnect/:/подключиться заново/);
      if(provider==="donatello"){
        source.status="polling";
        await run("refreshFeeds()");
        assert.equal(status.textContent,lang==="en"?"API polling":"Проверка по API");
        assert.match(result.textContent,/WebSocket.*15/);
        assert.ok(!status.classList.contains("online"));
      }
      source.status="online";
      await run("refreshFeeds()");
      assert.ok(status.classList.contains("online"));
      if(provider==="donatello")assert.equal(status.textContent,"WebSocket");
      if(provider.startsWith("donatepay_"))assert.ok(run("payStatus.textContent").includes(provider.slice(-2).toUpperCase()));
      assert.equal(result.textContent,"");
      source.saved=false;
      source.status="off";
      await disconnect.onclick();
      assert.deepEqual(posts.at(-1),{instance:5,action:"disconnect",provider});
      assert.ok(!form.classList.contains("hidden"));
    }
  }
});

test("DonateX shows the player's own callback and keeps OAuth and personal keys separate", async()=>{
  const url="http://127.0.0.1:6166/donations/donatex";
  const {run,get,posts}=await page("panel",{
    "/api/state":{instance:8,rev:0,queue:[],notices:[]},
    "/api/settings":{instance:8,music_sites:[],devices:[],donation_rules:{
      enabled:false,priority:true,mode:"link",command:"",ranges:[{currency:"RUB",min:"1",max:""}]}},
    "/api/donations":{instance:8,ok:true,donatex_redirect:url,sources:{donatex:{status:"off",saved:false}}}
  });
  await run("loadSettings()");
  get("open-donations").onclick();get("feed-tab").onclick();
  await run("refreshFeeds()");
  const dx=run("providerFields.get('donatex')");
  assert.equal(dx.address.textContent,url);
  const tests=run("dxTests");
  assert.equal(tests.checked,false);
  tests.checked=true;
  await tests.onchange();
  assert.equal(posts.at(-1).donation_rules.donatex_tests,true);
  assert.equal(posts.at(-1).donation_rules.enabled,false);
  await run("refreshFeeds()");
  assert.equal(tests.checked,true);
  tests.checked=false;
  await tests.onchange();
  assert.equal(posts.at(-1).donation_rules.donatex_tests,false);
  assert.equal(dx.connect.textContent,"Войти в DonateX");
  dx.field.value="client-123";
  await dx.connect.onclick();
  assert.deepEqual(posts.at(-1),{instance:8,action:"oauth",provider:"donatex",client_id:"client-123"});
  assert.match(dx.result.textContent,/ID2051.+Оповещения и вебхуки/);
  assert.match(dx.result.textContent,/ID2052.+Client ID/);
  assert.equal(dx.field.value,"client-123");
  dx.alternate.onclick();
  assert.equal(dx.result.textContent,"");
  assert.equal(dx.field.value,"");
  dx.field.value="mock-personal-key";
  await dx.connect.onclick();
  assert.deepEqual(posts.at(-1),{instance:8,action:"connect",provider:"donatex",token:"mock-personal-key"});
  assert.equal(dx.field.value,"");
});

test("dedicated login callback clears the URL and sends only the correct provider's parameters",async()=>{
  const html=readFileSync(join(__dirname,"../web/donation-auth.html"),"utf8");
  const script=html.match(/<script>([\s\S]*?)<\/script>/)[1];
  for(const [pathname,expected] of [
    ["/donations/donatex",{provider:"donatex",action:"callback",state:"a",code:"one-time-code"}],
    ["/donations/auth",{provider:"donationalerts",action:"callback",state:"b",token:"access"}]
  ]){
    for (const lang of ["en","ru"]) {
      const sequence=[],status=element();
      await vm.runInNewContext(script,{
        document:{documentElement:{lang},querySelector:()=>status},URLSearchParams,
        location:{pathname,search:"?state=a&code=one-time-code",hash:"#access_token=access&state=b"},
        history:{replaceState:(state,title,path)=>sequence.push(path)},
        fetch:async(path,opts)=>{
          assert.equal(path,"/api/donations");
          sequence.push(JSON.parse(opts.body));
          return {json:async()=>({ok:true})};
        }
      });
      assert.deepEqual(sequence,[pathname,expected]);
      assert.match(status.textContent,lang==="en" ? /Access granted/ : /Доступ получен/);
    }
  }
});

test("stream selector confirms Bridge and leaves both Windows device selectors available",async()=>{
  const state={instance:5,widget:"mini",queue:[],notices:[],bridge:{installed:true,online:true,api:true}};
  const prefs={instance:5,device_self:"Phones",device_stream:"Speakers",devices:["Phones","Speakers"],music_sites:[]};
  const {get,run,posts}=await page("panel",{"/api/state":state,"/api/settings":prefs});
  await run("loadSettings()");
  const stream=get("s-dev-stream");
  assert.equal(stream.value,"Speakers");
  assert.equal(get("s-dev-self").value,"Phones");
  assert.ok(!get("s-dev-self").children.some(c=>c.value==="CP Player Bridge"));
  assert.ok(stream.children.some(c=>c.value==="CP Player Bridge"));
  stream.value="CP Player Bridge";
  await stream.onchange();
  assert.equal(stream.value,"Speakers");
  assert.equal(get("menu").open,true);
  assert.deepEqual(posts,[]);
  get("menu").close();
  stream.value="";
  await stream.onchange();
  assert.deepEqual(posts,[{instance:5,device_stream:""}]);
});

test("glass and OBS source setup wait for confirmation and recheck the player instance",async()=>{
  const state={instance:7,widget:"mini",widget_theme:"ticket",queue:[],notices:[]};
  const prefs={ok:true,instance:7,devices:[],music_sites:[],widget_theme:"ticket"};
  const {get,posts,run,tick}=await page("panel",{"/api/state":state,"/api/settings":prefs,"/api/cmd":{ok:true}});
  await run("loadSettings()");
  const select=get("s-widget-theme"), items=get("menu-items");
  select.value="glass";
  await select.onchange();
  assert.equal(select.value,"ticket");
  assert.equal(items.children[2].textContent,"Установить Bridge");
  assert.deepEqual(posts,[]);
  await items.children[2].onclick();
  assert.deepEqual(posts.at(-1),{cmd:"bridge_install",instance:7,confirmed:true,canvas:false});
  get("menu").close();
  state.bridge={installed:true,online:true,api:true};
  state.obs_status="missing";
  await tick();
  get("bridge-install").onclick();
  assert.equal(items.children[2].textContent,"Добавить в OBS");
  await items.children[2].onclick();
  assert.equal(posts.at(-1).cmd,"bridge_widget");
  get("menu").close();
  get("bridge-audio").onclick();
  assert.match(items.children[1].textContent,/дублироваться/);
  assert.equal(posts.length,2);
  await items.children[2].onclick();
  assert.equal(posts.at(-1).cmd,"bridge_audio");
  get("menu").close();
  get("bridge-audio").onclick();
  const old=items.children[2];
  await run("S={...S,instance:8}");
  await old.onclick();
  assert.equal(posts.length,3);
});

test("a widget detected during setup cancels a stale add prompt and never reports a duplicate as failure",async()=>{
  const state={instance:7,widget:"mini",widget_theme:"island",queue:[],notices:[],
    obs_status:"missing",bridge:{installed:true,online:true,api:true,shader:true,glass:false}};
  const {get,posts,tick}=await page("panel",{"/api/state":state,"/api/cmd":{ok:true,existing:true}});
  get("bridge-install").onclick();
  assert.ok(get("menu").open);
  state.obs_status="ready";
  state.bridge.glass=true;
  await tick();
  assert.equal(get("menu").open,false);
  assert.deepEqual(posts,[]);
  state.obs_status="missing";
  state.bridge.glass=false;
  await tick();
  get("bridge-install").onclick();
  // The scene can change between the click and the next state event.
  state.obs_status="ready";
  state.bridge.glass=true;
  await get("menu-items").children[2].onclick();
  assert.equal(get("menu-title").textContent,"Виджет найден");
  assert.match(get("menu-items").children[0].textContent,/Положение виджета сохранено/);
  assert.equal(posts.length,1);
});

test("mist is independent of Bridge and keeps the existing clip when switching island finishes",async()=>{
  const state={instance:7,widget:"clip",widget_theme:"mist",music_glow:true,
    now:{eid:3,session:1,elapsed:12,clip:true,playing:true,title:"Song",duration:95}};
  const {get,tick}=await page("widget",{"/api/state":state});
  const island=get("island"),src=get("video").src;
  assert.ok(src);
  for(const name of ["mist","glass","mist","island"]){
    state.widget_theme=name;
    state.glass_active=true;
    state.now.elapsed+=1;
    await tick();
    assert.equal(get("video").src,src);
    assert.equal(island.classList.contains("mist"),name==="mist");
    assert.equal(island.classList.contains("glass"),name==="glass");
    assert.equal(island.dataset.state,"clip");
  }
});

test("a second expand slider drag owns the timer until it finishes",async()=>{
  const state={instance:8,rev:0,notices:[],queue:[],expand:5};
  const {get,timers,tick}=await page("panel",{"/api/state":state,"/api/cmd":{ok:true}});
  const target=get("w-expand");
  target.value="9";target.oninput({target});target.onchange({target});
  target.value="12";target.oninput({target});
  timers.get(800)?.();
  await tick();
  assert.equal(+target.value,12);
  target.onchange({target});timers.get(800)();
  await tick();
  assert.equal(+target.value,5);
});

test("compact Pulse Glass follows the real filter status",async()=>{
  const state={instance:8,rev:0,notices:[],queue:[],widget:"mini",widget_theme:"pulse_glass",glass_active:false};
  const choices=[];
  const WidgetThemes={mount:host=>({
    select(name,glass=true){if(host.id==="theme-preview")choices.push([name,glass]);return true},
    tint(){},render(){},progress(){},art(){},lights(){},sound(){}
  })};
  const {tick}=await page("panel",{"/api/state":state},{WidgetThemes});
  for(const on of [false,true,false]){
    state.glass_active=on;
    await tick();
    assert.deepEqual(choices.at(-1),["pulse_glass",on]);
  }
});

test("glass falls back until the native filter renders",async()=>{
  const state={instance:7,widget:"mini",widget_theme:"glass",now:{eid:3,playing:true,title:"Song",duration:95}};
  const {get,tick}=await page("widget",{"/api/state":state});
  for (const active of [false,true,false]) {
    state.glass_active=active;
    await tick();
    assert.equal(get("island").classList.contains("glass"),active);
  }
});

test("widget applies canvas anchor to the visible area and resets when OBS disconnects", async()=>{
  const state={instance:1,widget:"mini",now:{eid:3,playing:true,title:"Song",duration:95},
    canvas:{1:{x:[0,1,0],y:[0,1,1]},2:{x:[0,1,1],y:[0,1,0]}}};
  for (const scale of [1,2]) {
    const {get,tick}=await page("widget",{"/api/state":state},{innerWidth:500*scale,innerHeight:440*scale,
      location:{search:"?scale="+scale},URLSearchParams});
    const v=get("viewport");
    assert.equal(v.style["--ax"],scale===1?"0%":"100%");
    assert.equal(v.style["--ay"],scale===1?"100%":"0%");
    assert.equal(v.style.width,"500px");
    const canvas=state.canvas;
    state.canvas=null;
    await tick();
    assert.equal(v.style,undefined);
    state.canvas=canvas;
  }
});

test("the dock gallery cycles only the hovered or focused tile after a dwell", async () => {
  const state={instance:17,rev:0,queue:[],notices:[],widget:"off",now:{eid:1,title:"Track",clip:true}};
  const motion={matches:false};
  const layouts=[];
  const WidgetThemes={mount:host=>({
    select(){}, art(){}, progress(){}, sound(){},
    render(layout){ if (host.id!=="theme-preview") layouts.push(layout); }
  })};
  const {get,run,timers,posts}=await page("panel",{"/api/state":state},{WidgetThemes,matchMedia:()=>motion});
  get("s-widget-theme").options=[{value:"island",textContent:"Островок"},{value:"deck",textContent:"Колода"}];
  get("designs").onclick();
  const [island,deck]=get("widget-gallery").children;
  const sample=island.firstChild.firstChild.firstChild;
  const hover=tile=>tile.onpointermove({pointerType:"mouse",clientX:5,clientY:5});
  const fire=ms=>{
    const callback=timers.get(ms);
    timers.delete(ms);
    callback();
  };
  assert.equal(sample.dataset.layout,"compact");
  assert.equal(layouts.at(-1),"compact");
  hover(deck);
  const dwell=timers.get(650);
  hover(deck);
  assert.equal(timers.get(650),dwell);
  assert.equal(layouts.at(-1),"compact");
  fire(650);
  assert.equal(layouts.at(-1),"expanded");
  run("refreshGallery()");
  assert.equal(layouts.at(-1),"expanded");
  fire(2200);
  assert.equal(layouts.at(-1),"clip");
  assert.equal(sample.dataset.layout,"compact");
  fire(2200);
  assert.equal(layouts.at(-1),"compact");
  fire(2200);
  hover(island);
  assert.equal(layouts.at(-1),"compact");
  assert.ok(!timers.has(2200));
  island.onpointerleave();
  assert.ok(!timers.has(650));
  run("S.now.clip=false");
  island.matches=selector=>selector===":focus-visible";
  island.onfocus();
  fire(650);
  assert.equal(sample.dataset.layout,"expanded");
  fire(2200);
  assert.equal(sample.dataset.layout,"compact");
  island.onblur();
  motion.matches=true;
  hover(deck);
  assert.ok(!timers.has(650) && !timers.has(2200));
  assert.deepEqual(posts,[]);
});

test("the dock gallery previews every design without saving on hover or changing mode", async () => {
  const state = {instance:17,rev:0,queue:[],notices:[],widget:"off",widget_theme:"island"};
  const data = {"/api/state":state,"/api/settings":{ok:true}};
  const mounted = [];
  const WidgetThemes = {mount(host) {
    return {select(name){if (host.id!=="theme-preview") mounted.push(name);}, render(){}, progress(){}, art(){}, sound(){}};
  }};
  const {get,posts,run,tick} = await page("panel",data,{WidgetThemes});
  const select = get("s-widget-theme"), gallery = get("widget-gallery");
  const source = readFileSync(join(__dirname,"../web/panel.html"),"utf8");
  const options = source.split('id="s-widget-theme">')[1].split("</select>")[0];
  select.options = Array.from(options.matchAll(/<option value="(\w+)">([^<]+)<\/option>/g),
    ([,value,textContent])=>({value,textContent}));
  get("preview").onclick();
  assert.equal(gallery.parentElement,get("studio-pages"));
  assert.equal(run("galleryButton"),get("designs"));
  assert.equal(get("designs")["aria-expanded"],"true");
  assert.equal(gallery.children.length,21);
  const family = ["island","mist","glass"];
  assert.deepEqual(select.options.slice(0,3).map(option=>option.value),family);
  assert.deepEqual(gallery.children.slice(0,3).map(tile=>tile.dataset.design),family);
  const [,mist,glass] = gallery.children;
  const xp = gallery.children.find(tile=>tile.dataset.design==="xp");
  assert.equal(mist["aria-label"],"Дымка");
  assert.equal(xp["aria-label"],"Windows XP");
  assert.ok(!mist.classList.contains("locked") && !xp.classList.contains("locked"));
  assert.ok(glass.classList.contains("locked"));
  glass.onclick();
  assert.ok(get("menu").open);
  assert.equal(get("menu-title").textContent,"Жидкое стекло");
  assert.match(get("menu-items").children[1].textContent,/закрыть OBS/);
  assert.deepEqual(posts,[]);
  get("menu").close();
  assert.deepEqual(mounted,["panorama","orbit","ticket","cassette","xp",
    "deck","snapshot","turntable","garden","jelly","cat","pulse","pulse_mist","pulse_glass",
    "thorns","thorns_ink","shards","zine"]);
  const pulseGlass=gallery.children.find(tile=>tile.dataset.design==="pulse_glass");
  assert.ok(pulseGlass.classList.contains("locked"));
  assert.equal(pulseGlass["aria-label"],"Пульс · Стекло");
  const orbit=gallery.children.find(tile=>tile.dataset.design==="orbit");
  assert.equal(orbit["aria-label"],"Орбита");
  assert.equal(gallery.firstChild["aria-pressed"],"true");
  gallery.getBoundingClientRect=()=>({left:16,top:60,width:358,height:900});
  orbit.getBoundingClientRect=orbit.firstChild.getBoundingClientRect=()=>({left:16,top:300,width:175,height:120});
  orbit.onpointermove({pointerType:"mouse",clientX:16,clientY:420});
  assert.equal(orbit.style["--lift"],"1.45");
  assert.ok(parseFloat(orbit.style["--dx"])>0);
  assert.equal(orbit.style["--rx"],"-8.5deg");
  assert.equal(orbit.style["--ry"],"-11deg");
  orbit.onpointermove({pointerType:"mouse",clientX:191,clientY:300});
  assert.equal(orbit.style["--rx"],"8.5deg");
  assert.equal(orbit.style["--ry"],"11deg");
  orbit.onpointerleave();
  assert.equal(orbit.style["--rx"],"0deg");
  assert.equal(orbit.style["--ry"],"0deg");
  xp.getBoundingClientRect=()=>({left:199,top:60,width:175,height:120});
  xp.onpointermove({pointerType:"mouse",clientX:310,clientY:125});
  assert.ok(parseFloat(xp.style["--dx"])<0 && parseFloat(xp.style["--dy"])>0);
  xp.onpointerleave();
  orbit.onpointermove({pointerType:"touch",clientX:50,clientY:3});
  assert.ok(!orbit.classList.contains("inspecting"));
  get("designs").onclick();
  assert.equal(get("designs")["aria-expanded"],"false");
  assert.deepEqual(posts,[]);
  get("preview").onclick();
  await orbit.onclick();
  assert.deepEqual(posts,[{instance:17,widget_theme:"orbit"}]);
  assert.ok(gallery.classList.contains("hidden"));
  assert.equal(select.value,"orbit");
  state.widget_theme="orbit";
  await tick();
  get("s-designs").onclick();
  assert.equal(gallery.parentElement,get("set-pages"));
  assert.equal(orbit["aria-pressed"],"true");
  await orbit.onclick();
  assert.equal(posts.length,1);
  assert.equal(mounted.length,18);
  const deck=gallery.children.find(tile=>tile.dataset.design==="deck");
  const pulseMist=gallery.children.find(tile=>tile.dataset.design==="pulse_mist");
  const additions = ["thorns","thorns_ink","shards","zine"].map(name =>
    [gallery.children.find(tile=>tile.dataset.design===name),name]);
  assert.deepEqual(additions.map(([tile])=>tile["aria-label"]),["Шипы · Хром","Шипы · Тушь","Осколки","Самиздат"]);
  for (const [tile,theme] of [[mist,"mist"],[xp,"xp"],[deck,"deck"],[pulseMist,"pulse_mist"],...additions]) {
    get("designs").onclick();
    await tile.onclick();
    assert.deepEqual(posts.at(-1),{instance:17,widget_theme:theme});
    assert.equal(select.value,theme);
    assert.ok(!get("menu").open);
  }
  state.bridge={installed:true,online:true,api:true,glass:true};
  await tick();
  get("designs").onclick();
  await glass.onclick();
  assert.deepEqual(posts.at(-1),{instance:17,widget_theme:"glass"});
  get("designs").onclick();
  assert.ok(!pulseGlass.classList.contains("locked"));
  await pulseGlass.onclick();
  assert.deepEqual(posts.at(-1),{instance:17,widget_theme:"pulse_glass"});
  get("designs").onclick();
  data["/api/state"]={...state,instance:18};
  await tick();
  assert.ok(gallery.classList.contains("hidden"));
  assert.equal(run("galleryButton"),null);
});

test("a failed design change keeps the active choice and retries only the theme", async () => {
  const state = {instance:11,rev:0,queue:[],notices:[],widget:"clip",widget_theme:"panorama"};
  const data = {"/api/state":state,"/api/settings":{ok:false,error:"Диск заполнен"}};
  const {get,posts,run} = await page("panel",data);
  get("s-widget-theme").options=[{value:"island",textContent:"Островок"}];
  get("designs").onclick();
  await get("widget-gallery").firstChild.onclick();
  assert.equal(get("s-widget-theme").value,"panorama");
  assert.equal(get("s-status").textContent,"Диск заполнен");
  data["/api/settings"]={ok:true};
  await get("s-status-retry").onclick();
  assert.equal(get("s-widget-theme").value,"island");
  assert.equal(run("edits.size"),0);
  assert.deepEqual(posts,Array(2).fill({instance:11,widget_theme:"island"}));
});

test("fixed modes ignore the auto timer and only Clip plays a still video", async () => {
  const state = {instance:1,widget:"cover",expand:0,
    now:{eid:3,session:11,clip:true,playing:true,elapsed:90,title:"A"}};
  const {get,run,tick} = await page("widget", {"/api/state":state});
  for (const [mode,layout] of [["cover","expanded"],["mini","compact"],["clip","clip"]]) {
    state.widget = mode;
    await tick();
    run("progress()");
    assert.equal(get("island").dataset.state,layout);
    assert.equal(!!get("video").src,mode==="clip");
    assert.equal(run("probe"),null);
  }
  state.now.clip = false;
  await tick();
  assert.equal(get("island").dataset.state,"expanded");
  assert.ok(!get("video").src);
});

test("Auto ignores noise, a logo, a flash and an isolated cut, then closes the still stream", async () => {
  let ms = 0;
  const state = {instance:1,widget:"auto",expand:3,
    now:{eid:3,session:11,clip:true,playing:true,elapsed:0,title:"A"}};
  const {get,run,tick} = await page("widget", {"/api/state":state}, {performance:{now:()=>ms}});
  const video=get("video");
  video.readyState=2;
  run("document.createElement = () => ({getContext:()=>({drawImage(){},getImageData(){return {data:V.pixels}}})})");
  const sample = (i,value,logo=0) => {
    video.pixels = new Uint8Array(32*18*4).fill(value);
    video.pixels.fill(255,0,logo*4);
    video.currentTime = i*.5;
    ms = i*500;
    run("progress()");
    return get("island").dataset.state;
  };
  for (let i=0;i<=16;i++) {
    assert.equal(sample(i,i===3 ? 230 : 40+i%5,(i>=10 ? 200 : 0)+(i%2 ? 18 : 0)), i<6 ? "expanded" : "compact");
  }
  assert.ok(!video.src);
  await tick();
  assert.ok(!video.src);
  run("suspendWidget(); visibility()");
  await new Promise(resolve=>setImmediate(resolve));
  assert.ok(!video.src,"returning to this session must not retry a rejected still clip");
  state.instance++;
  await tick();
  assert.ok(video.src,"a new process may reuse the same track and session IDs");
  run("failClip()");
  state.widget="clip";
  await tick();
  assert.ok(video.src);
  assert.equal(get("island").dataset.state,"clip");
});

test("Auto keeps confirmed motion during seeks and handles stalls, orders and missing video", async () => {
  let ms=0;
  const state={instance:1,widget:"auto",expand:1,
    now:{eid:1,session:1,clip:true,playing:true,elapsed:0,title:"A"}};
  const {get,run,tick}=await page("widget",{"/api/state":state},{performance:{now:()=>ms}});
  const video=get("video"),form=()=>get("island").dataset.state;
  video.readyState=2;
  run(`const create=document.createElement;
    document.createElement=tag=>tag==="canvas"
      ? {getContext:()=>({drawImage(){},getImageData(){return {data:V.pixels}}})} : create(tag)`);
  const src=video.src;
  for(let i=0;i<5;i++){
    ms=i*500;
    video.currentTime=i*.5;
    video.pixels=new Uint8Array(32*18*4).fill(210,0,(i%2 ? 220 : 330)*4);
    run("progress()");
    assert.equal(form(),i<2?"expanded":i<3?"compact":"clip");
    assert.equal(video.src,src);
  }
  run('receive({seq:1,id:2,user:"alex",status:"received",title:"A"})');
  assert.equal(form(),"notice");
  run("clearNotices();render()");
  assert.equal(form(),"clip");
  run("suspendWidget(); visibility()");
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(form(),"clip","a previously verified running session resumes immediately");
  assert.equal(video.src,src);
  // A seek may include a non-playing snapshot, or skip straight to a new session.
  state.now.playing=false;
  await tick();
  assert.equal(form(),"clip");
  state.now.playing=true;
  state.now.session++;
  state.now.elapsed=28;
  await tick();
  assert.equal(form(),"clip");
  assert.match(video.src,/t=28/);
  state.now.session++;
  state.now.elapsed=31;
  await tick();
  assert.equal(form(),"clip");
  assert.match(video.src,/t=31/);
  state.paused=true;
  state.now.playing=false;
  await tick();
  assert.equal(form(),"compact");
  assert.ok(!video.src);
  state.paused=false;
  state.now.playing=true;
  state.now.session++;
  state.now.elapsed=42;
  await tick();
  assert.match(video.src,/t=42/);
  assert.equal(form(),"clip");
  state.now.eid++;
  state.now.session++;
  await tick();
  assert.equal(form(),"expanded");
  video.readyState=0;
  ms+=8100;
  run("progress()");
  await tick();
  assert.ok(!video.src);
  state.now.eid++;
  state.now.clip=false;
  await tick();
  assert.equal(form(),"expanded");
  state.expand=0;
  await tick();
  assert.equal(form(),"compact");
  state.expand=1;
  await tick();
  assert.equal(form(),"expanded");
  ms+=1200;
  run("progress()");
  assert.equal(form(),"compact");
  assert.ok(!video.src);
});

test("video recovery respects the buffered range containing the current frame", async () => {
  for (const widget of ["auto","clip"]) {
    let ms=0;
    const state={instance:1,widget,expand:8,
      now:{eid:3,session:11,clip:true,playing:true,elapsed:104.66,title:"A"}};
    const {get,run}=await page("widget",{"/api/state":state},{performance:{now:()=>ms}});
    const v=get("video"), src=v.src;
    let ahead=.23;
    Object.assign(v,{currentTime:8.9,readyState:2,playbackRate:1,
      buffered:{length:2,start:i=>i ? 16 : 0,end:i=>i ? 22 : v.currentTime+ahead}});
    ms=9740;
    run("syncClip()");
    assert.equal(v.playbackRate,1,"waiting for the next fragment");
    v.readyState=3;
    v.onplaying();
    assert.equal(v.playbackRate,1,"do not immediately exhaust the first partial fragment");
    ahead=.9;
    run("syncClip()");
    assert.ok(v.playbackRate>1 && v.playbackRate<=1.5);
    v.onwaiting();
    assert.equal(v.playbackRate,1);
    ahead=2.4;
    v.readyState=4;
    v.onplaying();
    assert.ok(v.playbackRate>1 && v.playbackRate<=2);
    for (let i=0;i<8;i++) {
      ms+=250; v.currentTime+=v.playbackRate*.25;
      run("syncClip()");
    }
    assert.ok(Math.abs(ms/1000-v.currentTime)<.035);
    assert.equal(v.playbackRate,1);
    assert.equal(v.src,src);
  }
});

test("a non-seekable clip follows the audio clock across stalls and seeks without reloading", async () => {
  let ms=0;
  const state={instance:1,widget:"clip",expand:8,
    now:{eid:3,session:11,clip:true,playing:true,elapsed:14.738,title:"A"}};
  const {get,run,tick}=await page("widget",{"/api/state":state},{performance:{now:()=>ms}});
  const v=get("video"), src=v.src;
  assert.match(src,/t=14\.738$/);
  Object.assign(v,{currentTime:0,readyState:4,playbackRate:1,
    buffered:{length:1,start:()=>0,end:()=>5}});
  ms=910;
  v.onplaying();
  assert.ok(v.playbackRate>1 && v.playbackRate<=2);
  for(let i=0;i<5;i++){
    ms+=250; v.currentTime+=v.playbackRate*.25;
    run("progress()");
  }
  assert.ok(Math.abs(ms/1000-v.currentTime)<.035);
  assert.equal(v.playbackRate,1);
  assert.equal(v.src,src);
  v.currentTime+=.08;
  run("progress()");
  assert.ok(v.playbackRate<1 && v.playbackRate>.6);
  v.currentTime=ms/1000+.32;
  run("progress()");
  assert.equal(v.playbackRate,.65);
  v.currentTime=ms/1000+1.6;
  run("progress()");
  assert.equal(v.playbackRate,.25);
  for(let i=0;i<8;i++){
    ms+=250; v.currentTime+=v.playbackRate*.25;
    run("progress()");
  }
  assert.ok(Math.abs(ms/1000-v.currentTime)<.25);
  assert.equal(v.src,src);
  state.now.session++;
  state.now.elapsed=5.45;
  await tick();
  assert.equal(v.playbackRate,1);
  assert.match(v.src,/t=5\.450$/);
  state.now.playing=false;
  await tick();
  v.onplaying();
  assert.ok(!v.src);
  assert.equal(v.playbackRate,1);
});

test("repeated 51 ms bass reversals settle without flattening the other bands",async()=>{
  const {run}=await page("widget",{"/api/state":{instance:1,widget:"mini"}});
  const meter=run("new MusicMeter()");
  const trace=Array.from({length:120},(_,i)=>
    meter.sample([i%6<3?-33:-7,-24,-23,-28,-29],i*17).wave);
  const last=trace.slice(-36), bass=last.map(w=>w[2]);
  assert.ok(Math.max(...bass)-Math.min(...bass)<.12);
  assert.ok(last.every(w=>Math.max(...w)-Math.min(...w)>.25));
  for(let i=120;i<140;i++)meter.sample(Array(5).fill(-100),i*17);
  assert.ok(meter.bars.every(bar=>bar.value<.01));
});

test("island keeps requesters separate from long artist names in playback and notices",async()=>{
  const artist="Очень длинное название группы ".repeat(5), user="Тест <3";
  const state={instance:1,widget:"cover",now:{eid:3,session:11,kind:"order",artist,user,
    playing:true,elapsed:0,title:"Song"}};
  const {get,run,tick}=await page("widget",{"/api/state":state});
  const credit=id=>get(id).firstChild.children.map(x=>x.textContent);
  assert.deepEqual(credit("sub"),[artist,"заказал",user]);
  run("notice")({id:42,status:"accepted",title:"Song",artist,user});
  assert.deepEqual(credit("n-sub"),[artist,"заказал",user]);
  state.now.artist="";
  await tick();
  assert.deepEqual(credit("sub"),["заказал",user]);
});

test("deck receives both cover slots even on queue-only updates during a notice",async()=>{
  const state={instance:1,widget_theme:"deck",widget:"cover",poster_cards:[
    {thumbnail:"one.jpg",request:false},{thumbnail:"two.jpg",request:false}],
    now:{eid:11,session:11,playing:true,title:"Current",duration:20,elapsed:1}};
  const frames=[];
  const WidgetThemes={mount(){return {
    select:()=>true,tint(){},art(){},progress(){},sound(){},
    render(view,n,playing,notice,fx,cards){frames.push({view,cards});}
  }}};
  const {run,tick}=await page("widget",{"/api/state":state},{WidgetThemes});
  assert.deepEqual(frames.at(-1),{view:"expanded",cards:state.poster_cards});
  run('receive({seq:1,id:2,user:"alex",status:"accepted",title:"A"})');
  state.poster_cards=[{thumbnail:"request.jpg",request:true},state.poster_cards[0]];
  await tick();
  assert.deepEqual(frames.at(-1),{view:"notice",cards:state.poster_cards});
  run("clearNotices();render()");
  assert.deepEqual(frames.at(-1),{view:"expanded",cards:state.poster_cards});
  state.paused=true;state.now.playing=false;
  state.poster_cards=[{thumbnail:"next.jpg",request:false}];
  await tick();
  assert.deepEqual(frames.at(-1),{view:"compact",cards:state.poster_cards});
  state.poster_cards=[];
  await tick();
  assert.deepEqual(frames.at(-1).cards,[]);
});

test("island retains the cover through loading and only animates a new song once visible",async()=>{
  const state={instance:1,widget:"cover",now:{eid:1,playing:true,title:"A",elapsed:1}};
  const {get,run,tick}=await page("widget",{"/api/state":state});
  const island=get("island");
  state.now={eid:2,playing:false,title:"B",elapsed:0};
  await tick();
  assert.equal(island.dataset.state,"expanded");
  run('receive({seq:1,id:2,user:"alex",status:"accepted",title:"B"})');
  state.now.playing=true;
  await tick();
  assert.ok(island.classList.contains("arrival"));
  assert.ok(!island.classList.contains("turn"));
  run("clearNotices();render()");
  assert.ok(island.classList.contains("turn"));
  island.classList.remove("turn");
  state.now.session=3;
  await tick();
  assert.ok(!island.classList.contains("turn"));
  state.cover_transition=false;
  state.now.eid++;
  await tick();
  assert.ok(!island.classList.contains("turn"));
});

test("stop list shows track titles, looks up missing names only on open and keeps the deletion key",async()=>{
  const entry="https://youtu.be/jirQpN2wr9A?si=123", known="https://soundcloud.com/artist/track";
  const data={"/api/state":{instance:5,rev:1,queue:[],notices:[]},
    "/api/library":{instance:5,rev:1,lists:[],blacklist:["AC/DC","слово*",known,entry],blacklist_titles:{[known]:"Known"}},
    "/api/cmd":{ok:true,title:"<Зомби апокалипсис>"}};
  const {get,posts,run}=await page("panel",data);
  const rows=get("bl-list"), label=i=>rows.children[i].children[1].firstChild;
  assert.equal(posts.length,0);
  assert.equal(label(0).textContent,"Видео YouTube · jirQpN2wr9A");
  run('openSheet("ban")');
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(posts,[{cmd:"bl_title",entry,instance:5}]);
  assert.equal(label(0).textContent,"<Зомби апокалипсис>");
  assert.equal(label(0).title,entry);
  assert.equal(label(1).textContent,"Known");
  assert.equal(label(2).textContent,"слово*");
  assert.equal(label(3).textContent,"AC/DC");
  run("renderBlacklist()");
  assert.equal(posts.length,1);
  await rows.firstChild.lastChild.firstChild.onclick();
  assert.equal(posts.at(-1).cmd,"bl_remove");
  assert.equal(posts.at(-1).entry,entry);
});

test("Bridge removal needs confirmation, can be cancelled while OBS runs and respects saved order preferences",async()=>{
  const state={instance:7,widget:"mini",widget_theme:"glass",queue:[],notices:[],bridge:{installed:true,online:true,api:true}};
  const prefs={ok:true,instance:7,devices:[],music_sites:[],widget_theme:"glass",bridge_present:true};
  const {get,posts,run}=await page("panel",{"/api/state":state,"/api/settings":prefs,"/api/cmd":{ok:true,pending:true}});
  await run("loadSettings()");
  assert.equal(get("s-first").checked,true);
  prefs.orders_first=false;
  await run("loadSettings()");
  assert.equal(get("s-first").checked,false);
  const remove=get("bridge-remove");
  assert.equal(remove.classList.contains("hidden"),false);
  remove.onclick();
  assert.equal(posts.length,0);
  const accept=get("menu-items").children[2];
  assert.equal(accept.textContent,"Удалить плагин");
  await accept.onclick();
  state.bridge_removing=true;
  assert.deepEqual(posts.at(-1),{cmd:"bridge_remove",instance:7,confirmed:true});
  run("updateBridge(S)");
  assert.equal(get("bridge-remove-text").textContent,"Отменить удаление Bridge");
  assert.equal(get("bridge-wait").classList.contains("hidden"),false);
  assert.equal(get("bridge-install").disabled,true);
  await remove.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"bridge_remove_cancel",instance:7,confirmed:true});
});

test("a late stop-list lookup cannot restore a removed rule or change a new row",async()=>{
  const entry="https://youtu.be/jirQpN2wr9A";
  const {get,run}=await page("panel",{
    "/api/state":{instance:5,rev:1,queue:[],notices:[]},
    "/api/library":{instance:5,rev:1,lists:[],blacklist:[entry]},
    "/api/cmd":{ok:true,title:"Removed track"}
  });
  run('openSheet("ban"); lib={blacklist:["слово"]}; renderBlacklist()');
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(get("bl-list").firstChild.children[1].firstChild.textContent,"слово");
  assert.equal(run("lib.blacklist_titles"),undefined);
});

test("switching languages keeps a live widget request, deadline and the viewer's text",async()=>{
  const title="Заказ получен", user="Плейлисты", artist="Сейчас";
  const state={instance:1,lang:"en",widget:"cover",now:{eid:3,session:11,kind:"order",artist,user,
    playing:true,elapsed:0,title}};
  const {get,run,tick}=await page("widget",{"/api/state":state});
  const credit=id=>get(id).firstChild.children.map(x=>x.textContent);
  assert.deepEqual(credit("sub"),[artist,"requested by",user]);
  run("notice")({id:42,status:"accepted",title,artist,user});
  assert.equal(get("n-label").textContent,"Track added");
  assert.deepEqual(credit("n-sub"),[artist,"requested by",user]);
  const deadline=run("noticeUntil");
  for (const lang of ["ru","en"]) {
    state.lang=lang;
    await tick();
    assert.equal(run("document.documentElement.lang"),lang);
    assert.equal(run("shownNotice.id"),42);
    assert.equal(run("noticeUntil"),deadline);
    assert.equal(get("n-title").textContent,title);
    assert.equal(get("n-label").textContent,lang==="en" ? "Track added" : "Добавлен трек");
    assert.deepEqual(credit("sub"),[artist,lang==="en" ? "requested by" : "заказал",user]);
  }
});

test("dock saves language alone and updates on another dock's change without discarding input",async()=>{
  const state={instance:4,widget:"mini",queue:[],notices:[],language:"auto",lang:"en",
    now:{eid:12,session:6,title:"Сейчас",artist:"Настройки",duration:20,playing:true,elapsed:1}};
  const prefs={ok:true,instance:4,devices:[],music_sites:[],language:"auto",lang:"en"};
  const {get,run,posts}=await page("panel",{"/api/state":state,"/api/settings":prefs});
  await run("loadSettings()");
  const selector=get("s-language");
  assert.equal(selector.value,"auto");
  assert.equal(get("np-title").textContent,"Сейчас");
  assert.equal(get("s-status").textContent,"Autosave");
  get("s-proxy").value="http://draft";
  selector.value="ru";
  await selector.onchange();
  assert.deepEqual(posts,[{instance:4,language:"ru"}]);
  for (const [language,lang] of [["ru","ru"],["auto","ru"],["en","en"]]) {
    Object.assign(state,{language,lang});
    run("applyState")(state);
    assert.equal(run("document.documentElement.lang"),lang);
    assert.equal(selector.value,language);
    assert.equal(get("s-status").textContent,lang==="en" ? "Autosave" : "Автосохранение");
    assert.equal(get("np-title").textContent,"Сейчас");
    assert.equal(get("s-proxy").value,"http://draft");
  }
  assert.equal(posts.length,1);
});

test("island variants distinguish pause from seeking and show an in-place rejection", async () => {
  for (const widget_theme of ["island","mist","glass"]) {
    const state = {instance:1,widget_theme,glass_active:true,widget:"mini",orders_seq:0,
      now:{eid:3,playing:true,title:"Song",duration:90,elapsed:12}};
    const {get,run,tick,timers} = await page("widget",{"/api/state":state});
    const island = get("island");
    const paused = () => island.classList.contains("paused");
    state.now.playing = false;
    await tick();
    assert.ok(!paused(), "a seek has no pause badge");
    state.paused = true;
    await tick();
    assert.ok(paused());
    assert.equal(island.dataset.state,"compact");
    state.paused = false;
    state.now.playing = true;
    await tick();
    assert.ok(!paused());
    const emit = run("receive"), card = get("n-card");
    emit({seq:1,id:2,status:"received"});
    assert.equal(card.dataset.status,"received");
    emit({seq:2,id:2,status:"rejected"});
    assert.equal(card.dataset.status,"rejected");
    assert.ok(!island.classList.contains("arrival"));
    timers.get(1800)();
    state.cover_transition = false;
    await tick();
    emit({seq:3,id:3,status:"accepted",title:"Song"});
    assert.equal(card.dataset.status,"accepted");
    assert.ok(!island.classList.contains("cover-motion"));
    assert.ok(!island.classList.contains("arrival"));
  }
});

test("Orbit, Ticket and Cassette animate only visible elements during compact orders", () => {
  const source = readFileSync(join(__dirname,"../web/widget-motion.js"),"utf8");
  const motion = vm.runInNewContext(source + "\nWidgetMotion");
  for (const theme of [1,2,3]) {
    for (const compact of [false,true]) {
      const active = [];
      const part = selector => ({animate(){active.push(selector);}});
      const root = {...element(),querySelector:part,querySelectorAll:s=>[part(s)]};
      root.classList.toggle("player",compact);
      motion.arrival(root,theme,{querySelector:s=>part("card "+s)});
      const accents = active.filter(s=>!s.startsWith("card "));
      if (compact) {
        assert.deepEqual(accents,[]);
        assert.equal(new Set(active).size,theme===3 ? 3 : 2);
      } else {
        assert.deepEqual(accents,[[".radial",".stub",".reel i"][theme-1]]);
      }
    }
  }
});

test("a same-size album edit refreshes the estimate once without losing the chosen scope",async()=>{
  const tracks=Array.from({length:60},(_,i)=>({url:String(i),duration:200}));
  const library=(rev,tracks)=>({rev,active:"x",blacklist:[],lists:[{id:"x",name:"Long",tracks}]});
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":library(3,tracks),"/api/harmonic":{state:"idle"},
    "/api/cmd":{ok:true,total:60,cached:60,new_scans:0}};
  const {get,run,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const controls=get("mix-order").firstChild;
  const draft=controls.lastChild.firstChild.lastChild.lastChild;
  data["/api/cmd"]={ok:true,total:14,cached:14,new_scans:0};
  draft.value="14";draft.onchange();await wait();
  assert.equal(posts.length,2);
  const cosmetic=tracks.map(t=>({...t,title:"new"}));
  data["/api/library"]=library(4,cosmetic);
  await run("loadLibrary()");await wait();
  assert.equal(posts.length,2);
  data["/api/cmd"]={ok:true,total:14,cached:13,new_scans:1,eta_low:2,eta_high:12};
  data["/api/library"]=library(5,[{url:"new",duration:30},...cosmetic.slice(1)]);
  await run("loadLibrary()");await wait();
  assert.equal(posts.length,3);
  assert.equal(posts.at(-1).cmd,"harmonic_plan");
  assert.equal(posts.at(-1).scope,"14");
  assert.equal(get("mix-order").firstChild.lastChild.firstChild.lastChild.lastChild,draft);
  assert.match(controls.lastChild.lastChild.textContent,/14 \/ 60.*1 нов/);
});

test("an edited scope waits until the other playlist's scan is gone",async()=>{
  const tracks=Array.from({length:120},(_,i)=>({url:String(i),duration:200}));
  const library=(rev,items)=>({rev,active:"x",blacklist:[],lists:[
    {id:"x",name:"Long",tracks:items},{id:"y",name:"Busy",tracks:[{url:"a"},{url:"b"}]}]});
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":library(3,tracks),"/api/harmonic":{state:"running",pid:"y",job:7,total:2,processed:1},
    "/api/cmd":{ok:true,total:100,cached:100,new_scans:0}};
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  assert.equal(posts.length,1);
  data["/api/library"]=library(4,[tracks.at(-1),...tracks.slice(0,-1)]);
  await run("loadLibrary()");await wait();
  assert.equal(posts.length,1);
  data["/api/harmonic"]={state:"idle"};
  data["/api/cmd"]={ok:true,total:100,cached:99,new_scans:1,eta_low:2,eta_high:12};
  timers.get(1000)();await wait();
  assert.deepEqual(posts.map(p=>p.cmd),["harmonic_plan","harmonic_plan"]);
  assert.match(get("mix-order").firstChild.lastChild.lastChild.textContent,/100 \/ 120.*1 нов/);
});

test("mix estimates keep keyboard focus on the new action unless the user moved",async()=>{
  const tracks=Array.from({length:60},(_,i)=>({url:String(i),duration:210}));
  const local={ok:true,total:60,new_scans:0,link_scans:1,deferred:1,can_mix_saved:true};
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Mixed",tracks}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":local};
  const {get,run,posts}=await page("panel",data);
  const doc=run("document"),create=doc.createElement;
  doc.createElement=tag=>{
    const el=create(tag);
    el.focus=()=>{doc.activeElement=el;};
    return el;
  };
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const controls=get("mix-order").firstChild,field=controls.lastChild,help=field.lastChild;
  const mode=field.firstChild.lastChild.firstChild;
  help.lastChild.focus();
  data["/api/cmd"]={ok:false,error:"offline"};
  await help.lastChild.onclick();await wait();
  assert.match(help.lastChild.textContent,/Повторить/);
  assert.ok(doc.activeElement===help.lastChild);
  data["/api/cmd"]=local;
  await help.lastChild.onclick();await wait();
  assert.ok(doc.activeElement===help.lastChild);
  let release;
  data["/api/cmd"]=new Promise(resolve=>{release=resolve;});
  const pending=help.lastChild.onclick();
  mode.focus();
  release({...local,new_scans:1,deferred:0,eta_low:2,eta_high:12});
  await pending;await wait();
  assert.ok(doc.activeElement===mode);
  assert.match(help.textContent,/1 нового замера · примерно 1 мин/);
  assert.ok(posts.every(p=>p.cmd==="harmonic_plan"));
  assert.deepEqual(posts.map(p=>!!p.scan_links),[false,true,false,true]);
});

test("a link estimate cannot enable unseen tracks while the library update is in flight",async()=>{
  const tracks=[{url:"first"},{url:"old"}];
  const library={rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Rows",tracks}]};
  const local={ok:true,total:2,new_scans:0,link_scans:1,deferred:1};
  const links={...local,new_scans:1,deferred:0,link_plan:"new",library_rev:4,eta_low:1,eta_high:4};
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":library,"/api/harmonic":{state:"idle"},"/api/cmd":local};
  const {get,run,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const root=get("mix-order"),controls=root.firstChild;
  root.lastChild.lastChild.onclick();await wait();
  const help=controls.lastChild.lastChild;
  let deliver;
  data["/api/library"]=new Promise(resolve=>{deliver=resolve;});
  data["/api/cmd"]=links;
  const reviewed=help.lastChild.onclick();await wait();
  assert.equal(controls.firstChild.disabled,true);
  assert.equal(run("lib.rev"),3);
  assert.equal(posts.length,2);
  const edited={...library,rev:4,lists:[{...library.lists[0],tracks:[tracks[0],{url:"new"}]}]};
  data["/api/cmd"]=local;
  deliver(edited);await reviewed;await wait();
  assert.equal(run("lib.lists[0].tracks[1].url"),"new");
  assert.deepEqual(posts.map(p=>!!p.scan_links),[false,true,false]);
  assert.match(help.lastChild.textContent,/Добавить анализ по ссылкам/);
  // A later position-only revision can keep the choice.
  data["/api/library"]={...edited,rev:5,lists:[{...edited.lists[0],tracks:[...edited.lists[0].tracks],pos:1}]};
  data["/api/cmd"]={...links,library_rev:5};
  await help.lastChild.onclick();await wait();
  assert.equal(run("lib.rev"),5);
  assert.equal(controls.firstChild.disabled,false);
  assert.match(help.lastChild.textContent,/Без анализа по ссылкам/);
  assert.equal(posts.length,4);
  assert.ok(posts.every(p=>p.cmd==="harmonic_plan"));
});

test("link analysis is optional, scoped to one draft and never starts from an estimate",async()=>{
  const tracks=Array.from({length:4},(_,i)=>({url:String(i),duration:240}));
  const local={ok:true,total:4,new_scans:0,link_scans:2,deferred:3,can_mix_saved:false};
  const linked={...local,new_scans:2,deferred:1,eta_low:4,eta_high:24,link_plan:"draft-4"};
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Mixed",tracks}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":local};
  const {get,run,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const root=get("mix-order"),controls=root.firstChild;
  assert.equal(posts.length,0);
  root.lastChild.lastChild.onclick();await wait();
  const field=controls.lastChild,help=field.lastChild;
  const mode=field.firstChild.lastChild.firstChild;
  assert.deepEqual(posts,[{cmd:"harmonic_plan",instance:22,pid:"x",scope:"all"}]);
  assert.match(help.lastChild.textContent,/ссылкам.*2/);
  assert.match(help.textContent,/мало замеров.*исходный порядок/);
  assert.doesNotMatch(help.textContent,/до 0/);
  assert.equal(controls.firstChild.disabled,false);
  data["/api/cmd"]=linked;
  const old=help.lastChild;
  await old.onclick();await wait();
  assert.equal(posts.at(-1).scan_links,true);
  assert.match(help.textContent,/2 нов.*при воспроизведении 1/);
  data["/api/cmd"]=local;
  mode.value="tracks";mode.onchange();await wait();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_plan",instance:22,pid:"x",scope:"4"});
  await old.onclick();await wait();
  assert.equal(posts.length,3);
  data["/api/cmd"]=linked;
  await help.lastChild.onclick();await wait();
  assert.equal(posts.at(-1).scan_links,true);
  data["/api/cmd"]=local;
  await help.lastChild.onclick();await wait();
  assert.equal(posts.at(-1).scan_links,undefined);
  data["/api/cmd"]=linked;
  await help.lastChild.onclick();await wait();
  assert.ok(posts.every(p=>p.cmd==="harmonic_plan"));
  data["/api/cmd"]={ok:false,plan_changed:true,error:"Check the changed tracks"};
  const library=data["/api/library"];
  delete data["/api/library"];
  const stale=controls.firstChild.onclick();
  data["/api/cmd"]=local;
  await stale;await wait();
  const rejected={cmd:"harmonic_start",instance:22,pid:"x",scope:"4",expected_total:4,scan_links:true,link_plan:"draft-4"};
  assert.deepEqual(posts.at(-1),rejected);
  assert.equal(controls.firstChild.disabled,true);
  assert.match(help.lastChild.textContent,/Повторить/);
  let deliver;
  data["/api/library"]=new Promise(resolve=>{deliver=resolve;});
  const retry=help.lastChild.onclick();await wait();
  assert.deepEqual(posts.at(-1),rejected);
  assert.equal(controls.firstChild.disabled,true);
  const updated=[...tracks];
  updated[2]={...tracks[2],url:"replacement"};
  deliver({...library,rev:4,lists:[{...library.lists[0],tracks:updated}]});
  await retry;await wait();
  assert.equal(run("lib.lists[0].tracks[2].url"),"replacement");
  assert.deepEqual(posts.at(-2),rejected);
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_plan",instance:22,pid:"x",scope:"4"});
  assert.match(root.lastChild.textContent,/Check the changed tracks/);
  assert.match(help.lastChild.textContent,/Добавить анализ по ссылкам/);
  data["/api/cmd"]={...linked,link_plan:"draft-5"};
  await help.lastChild.onclick();await wait();
  data["/api/cmd"]={ok:true,state:"running",pid:"x",job:8,total:4,processed:0};
  await controls.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_start",instance:22,pid:"x",scope:"4",expected_total:4,scan_links:true,link_plan:"draft-5"});
  data["/api/cmd"]={...local,state:"cancelled",pid:"x",job:8};
  await controls.lastChild.onclick();await wait();
  data["/api/cmd"]={ok:true,state:"running",pid:"x",job:9,total:4,processed:0};
  await controls.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_start",instance:22,pid:"x",scope:"4",expected_total:4});
});

for(const on of [false,true])test("start analysis is visible immediately and preserves Smart mix "+on,async()=>{
  const tracks=Array.from({length:500},(_,i)=>({url:String(i),duration:120,...(i<100?{mix_intro:0,mix_bpm:120}:{})}));
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Long",smart_mix:on,tracks}]},
    "/api/harmonic":{state:"idle"},
    "/api/cmd":{ok:true,total:500,cached:100,new_scans:0,link_scans:400,deferred:400}};
  const {get,run,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const host=get("mix-order"),controls=host.firstChild;
  assert.equal(controls.children[1].textContent,"Запустить анализ");
  assert.equal(posts.at(-1).scope,"all");
  assert.equal(controls.firstChild["aria-checked"],String(on));
  const help=controls.lastChild.lastChild;
  assert.match(help.textContent,/100/);
  data["/api/cmd"]={ok:true,total:500,cached:100,new_scans:400,link_scans:400,link_plan:"verified",eta_low:800,eta_high:4800};
  await help.lastChild.onclick();await wait();
  data["/api/cmd"]={ok:true,state:"running",pid:"x",job:8,total:500,processed:100};
  await controls.children[1].onclick();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_start",instance:22,pid:"x",scope:"all",expected_total:500,analysis_only:true,scan_links:true,link_plan:"verified"});
  data["/api/cmd"]={ok:true,state:"cancelled",pid:"x",job:8};
  await controls.lastChild.onclick();
  assert.ok(posts.every(p=>p.cmd!=="harmonic_off"));
  assert.equal(posts.at(-1).cmd,"harmonic_plan");
  assert.equal(posts.at(-1).scan_links,undefined);
});

test("a fast analysis with deferred rows leaves a visible result and can run again",async()=>{
  const tracks=[{url:"a",mix_intro:0},{url:"b"}];
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Short",tracks}]},
    "/api/harmonic":{state:"idle"},
    "/api/cmd":{ok:true,state:"running",pid:"x",job:8,total:2,processed:0,analysis_only:true}};
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const host=get("mix-order"),controls=host.firstChild;
  await controls.children[1].onclick();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_start",instance:22,pid:"x",analysis_only:true,expected_total:2});
  data["/api/harmonic"]={...data["/api/cmd"],state:"done",result_pid:"x",measured:1,deferred:1};
  timers.get(100)();await wait();
  assert.match(host.lastChild.textContent,/Готово 1 \/ 2.*воспроизведении.*1/);
  data["/api/library"]={...data["/api/library"],rev:4,lists:[{id:"x",name:"Short",tracks:[tracks[0],{url:"b",mix_intro:1}]}]};
  await run("loadLibrary()");await wait();
  assert.match(host.lastChild.textContent,/Готово 2 \/ 2/);
  assert.doesNotMatch(host.lastChild.textContent,/воспроизведении/);
  assert.equal(controls.firstChild["aria-checked"],"false");
  assert.equal(controls.children[1].disabled,false);
  await controls.children[1].onclick();
  assert.equal(posts.length,2);
});

test("unlimited analysis keeps the 120/427 meter, follows playback and cancels while waiting",async()=>{
  const tracks=Array.from({length:427},(_,i)=>({url:String(i),...(i<120?{mix_intro:0}:{})}));
  const library=(rev,tracks)=>({rev,active:"x",blacklist:[],lists:[{id:"x",name:"Album",tracks,smart_mix:true}]});
  const plan={ok:true,total:427,cached:120,new_scans:0,deferred:307};
  const job={ok:true,job:9,pid:"x",analysis_only:true,total:427,processed:427,deferred:307};
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[],crossfade_seconds:5},
    "/api/library":library(3,tracks),"/api/harmonic":{state:"idle"},"/api/cmd":plan};
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const root=get("mix-order"),controls=root.firstChild;
  assert.equal(posts.at(-1).scope,"all");
  data["/api/cmd"]={...job,state:"running"};
  await controls.children[1].onclick();
  const meter=controls.firstChild;
  assert.equal(meter.lastChild.value,120);
  data["/api/harmonic"]={...job,state:"waiting",result_pid:"x",measured:120};
  data["/api/cmd"]=plan;
  timers.get(100)();await wait();
  assert.equal(root.firstChild.firstChild,meter);
  assert.equal(meter.firstChild.lastChild.textContent,"28,1%");
  assert.match(root.children[1].textContent,/Ожидают аудио.*307/);
  assert.equal(controls.children[1].disabled,false);
  assert.equal(timers.has(1000),false);
  data["/api/library"]=library(4,tracks.map((t,i)=>i===120?{...t,mix_intro:0}:t));
  await run("loadLibrary()");await wait();
  assert.equal(meter.lastChild.value,121);
  assert.match(root.children[1].textContent,/306/);
  data["/api/cmd"]={...job,state:"cancelled"};
  await root.firstChild.lastChild.onclick();await wait();
  assert.equal(posts.at(-1).cmd,"harmonic_cancel");
  assert.equal(posts.at(-1).job,9);
  assert.equal(root.firstChild,controls);
  assert.match(root.lastChild.textContent,/отменён/);
});

test("large playlist estimates the chosen scope before starting",async()=>{
  const tracks=Array.from({length:500},(_,i)=>({url:String(i),duration:240}));
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Long",tracks}]},
    "/api/harmonic":{state:"idle"},
    "/api/cmd":{ok:true,total:100,cached:40,new_scans:60,eta_low:120,eta_high:720}};
  const {get,run,posts,timers}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const controls=get("mix-order").firstChild;
  const fields=controls.lastChild.firstChild.lastChild;
  const mode=fields.firstChild,scope=fields.lastChild;
  assert.equal(mode.value,"tracks");
  assert.equal(scope.value,"100");
  assert.equal(posts.at(-1).cmd,"harmonic_plan");
  assert.match(controls.lastChild.lastChild.textContent,/100 \/ 500/);
  data["/api/cmd"]={ok:true,total:73,cached:40,new_scans:33,eta_low:66,eta_high:396};
  scope.value="73";scope.oninput();
  const estimating=timers.get(250)();
  scope.onchange();
  await estimating;await wait();
  scope.onchange();await wait();
  assert.equal(posts.filter(p=>p.cmd==="harmonic_plan"&&p.scope==="73").length,1);
  assert.equal(posts.at(-1).scope,"73");
  assert.match(controls.lastChild.lastChild.textContent,/73 \/ 500/);
  scope.value="";scope.oninput();assert.equal(controls.firstChild.disabled,true);
  scope.onchange();
  assert.equal(controls.firstChild.disabled,true);
  data["/api/cmd"]={ok:false,error:"Fewer than two tracks fit this limit."};
  mode.value="hours";mode.onchange();await wait();
  assert.equal(controls.firstChild.disabled,true);
  assert.match(controls.lastChild.lastChild.textContent,/Fewer than two/);
  data["/api/cmd"]={ok:true,total:112,cached:40,new_scans:72,eta_low:144,eta_high:864};
  scope.value="7,5";scope.onchange();await wait();
  assert.equal(posts.at(-1).scope,"7.5h");
  assert.match(controls.lastChild.lastChild.textContent,/112 \/ 500/);
  assert.equal(controls.firstChild.disabled,false);
  data["/api/cmd"]={ok:true,total:500,cached:40,new_scans:460,eta_low:920,eta_high:5520};
  mode.value="all";mode.onchange();await wait();
  assert.equal(posts.at(-1).scope,"all");
  assert.ok(scope.classList.contains("hidden"));
  assert.match(controls.lastChild.lastChild.textContent,/500 \/ 500/);
  data["/api/cmd"]={ok:true,state:"running",pid:"x",job:8,total:500,processed:0};
  await controls.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_start",instance:22,pid:"x",scope:"all",expected_total:500});
});


test("player shows actual transition zones and clears stale markers",async()=>{
  const state={instance:22,rev:3,queue:[],notices:[],now:{eid:1,duration:100,elapsed:1,playing:true,
    transition:{entry:[0,1.5,0],exit:[91.7,100,2.1],blending:true}}};
  const {get,tick}=await page("panel",{"/api/state":state});
  assert.equal(parseFloat(get("np-entry-zone").style.width),1.5);
  assert.ok(Math.abs(parseFloat(get("np-exit-zone").style.left)-91.7)<1e-8);
  assert.match(get("np-entry-label").textContent,/1,5/);
  assert.match(get("np-exit-label").textContent,/6,2/);
  assert.match(get("np-exit-label").textContent,/\u22122,1/);
  assert.ok(Math.abs(parseFloat(get("np-exit-zone").style.getPropertyValue("--cut"))-2.1/8.3*100)<1e-8);
  assert.ok(!get("np-transition").classList.contains("hidden"));
  state.now={eid:2,duration:100,elapsed:0,playing:true};
  await tick();
  assert.ok(get("np-entry-zone").classList.contains("hidden"));
  assert.ok(get("np-exit-zone").classList.contains("hidden"));
  assert.ok(get("np-transition").classList.contains("hidden"));
});

test("manual transition slider is separate from the automatic duration",async()=>{
  const {host,get}=await transitionPanel(null);
  const automatic=host.firstChild.lastChild.lastChild;
  const manual=host.children[1].children[1].lastChild;
  assert.equal(Number(automatic.value),5000);
  assert.equal(Number(manual.value),1500);
  assert.equal(Number(manual.max),3000);
  manual.value=2300;manual.oninput();
  assert.equal(Number(automatic.value),5000);
  assert.equal(get("fade-badge").textContent,"5 \u0441");
  const checkbox=host.children[1].firstChild.firstChild;
  checkbox.checked=false;checkbox.onchange();
  assert.equal(host.children[1].children.length,2);
});

test("transition forecast stays visible and upgrades without preview requests",async()=>{
  const state={instance:22,rev:3,queue:[],notices:[],now:{eid:1,duration:180,elapsed:1,playing:true,
    transition:{entry:[0,4.5,1],exit:[168,180,0],exit_state:"estimate",blending:false}}};
  const {get,tick,posts}=await page("panel",{"/api/state":state});
  const exit=get("np-exit-zone"),entry=get("np-entry-zone"),label=get("np-exit-label");
  assert.ok(exit.classList.contains("estimate"));
  assert.match(label.textContent,/\u0434\u043e 12,0/);
  const oldWidth=entry.style.width;
  for(const time of [70,20]){
    state.now.elapsed=time;
    await tick();
    assert.ok(!exit.classList.contains("hidden"));
    assert.equal(entry.style.width,oldWidth);
  }
  state.now.transition.exit=[169,180,3];
  state.now.transition.exit_state="prepared";
  await tick();
  assert.ok(!exit.classList.contains("estimate"));
  assert.ok(!exit.classList.contains("hidden"));
  assert.match(label.textContent,/8,0.*\u22123,0/);
  state.now.transition.exit_state="live";
  await tick();
  assert.equal(entry.style.width,oldWidth);
  assert.ok(!posts.some(p=>["mix_preview","transition_preview","play_transition"].includes(p.cmd)));
});

test("volume card enables the real crossfade setting and discards disabled plans",async()=>{
  const pair={key:"same",title_out:"A",title_in:"B",status:"pending",ready:false};
  const state={instance:22,rev:3,queue:[],notices:[],crossfade_seconds:0,active_transition:pair};
  const data={"/api/state":state,"/api/settings":{ok:false,error:"Save failed"}};
  const {get,posts,tick}=await page("panel",data);
  const graph=get("active-transition-panel");
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await get("mix-graph-toggle").onclick();
  assert.equal(graph.firstChild.firstChild.textContent,"A");
  assert.equal(graph.lastChild.firstChild.textContent,"B");
  assert.match(mixReportText(graph),/Кроссфейд выключен/);
  assert.doesNotMatch(mixReportText(graph),/Ожидаем/);
  const enable=graph.children[1].firstChild.lastChild;
  assert.equal(enable.role,"switch");
  enable.checked=true;
  await enable.onchange();
  assert.ok(!enable.checked && !enable.getAttribute("aria-disabled"));
  assert.equal(get("toasts").lastChild.textContent,"Save failed");
  const body={instance:22,crossfade_seconds:5};
  assert.deepEqual(posts,[body]);
  data["/api/settings"]={ok:true};
  enable.checked=true;
  await enable.onchange();
  assert.deepEqual(posts,[body,body]);
  assert.match(mixReportText(graph),/Кроссфейд выключен/);
  state.crossfade_seconds=5;
  await tick();
  assert.match(mixReportText(graph),/Ожидаем расчёт/);
  assert.equal(get("fade-badge").textContent,"Авто");

  const preview={title_out:"A",title_in:"B",seconds:3,envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]};
  state.active_transition={...pair,key:"ready",ready:true,status:"prepared",plan_revision:"plan"};
  const result={ok:true,transition:{...state.active_transition,preview}};
  data["/api/cmd"]=result;
  await tick();await wait();
  assert.equal(graph.children[1].classList.contains("active-mix-chart"),true);
  state.crossfade_seconds=0;
  await tick();
  assert.match(mixReportText(graph),/Кроссфейд выключен/);
  assert.equal(posts.length,3);
  let release;
  data["/api/cmd"]=new Promise(resolve=>release=resolve);
  state.crossfade_seconds=8;
  await tick();await wait();
  assert.equal(posts.length,4);
  state.crossfade_seconds=0;
  await tick();
  release(result);await wait();
  assert.match(mixReportText(graph),/Кроссфейд выключен/);
});

test("volume card switches to the actual next crossfade and ignores stale reports",async()=>{
  const state={instance:22,rev:3,queue:[],notices:[],now:{eid:1,duration:180,title:"A"},
    active_transition:{key:"A-B-wait",status:"pending",title_out:"A",title_in:"B",ready:false}};
  const data={"/api/state":state};
  const {get,tick,posts,run}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  const graph=get("active-transition-panel"),button=get("mix-graph-toggle");
  assert.ok(!get("mixpanel").classList.contains("hidden"));
  await button.onclick();
  assert.ok(get("mixpanel").classList.contains("hidden"));
  assert.ok(!graph.classList.contains("hidden"));
  assert.equal(graph.firstChild.firstChild.textContent,"A");
  assert.equal(graph.lastChild.firstChild.textContent,"B");
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,0);
  state.active_transition={...state.active_transition,key:"A-B-files",reason:"files"};
  await tick();await wait();
  assert.match(mixReportText(graph.children[1]),/Ожидаем загрузку аудио/);
  state.active_transition={...state.active_transition,key:"A-B-gain",reason:"gain"};
  await tick();await wait();
  assert.match(mixReportText(graph.children[1]),/Измеряем громкость треков/);
  state.active_transition={...state.active_transition,key:"A-B-unavailable",status:"awaiting_live",reason:""};
  await tick();await wait();
  assert.match(mixReportText(graph.children[1]),/расчёт при переходе/);
  state.active_transition={...state.active_transition,key:"A-B-refused",reason:"source"};
  await tick();await wait();
  assert.match(mixReportText(graph.children[1]),/Не удалось загрузить аудио заранее/);
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,0);
  const preview={title_out:"A",title_in:"B",seconds:3,bpm_out:120,bpm_in:125,dj_strategy:"relay",bass_focus:true,
    envelope:[[1,0,1,0,0,0],[0,1,0,1,0,0]]};
  state.active_transition={...state.active_transition,key:"A-B-ready",status:"prepared",ready:true,plan_revision:"pair:1"};
  data["/api/cmd"]={ok:true,transition:{...state.active_transition,preview}};
  await tick();await wait();
  assert.equal(graph.children[0].firstChild.textContent,"A");
  assert.equal(graph.children[2].firstChild.textContent,"B");
  assert.match(mixReportText(graph.lastChild),/\u043f\u0435\u0440\u0435\u0434\u0430\u0447\u0430 \u0440\u0438\u0442\u043c\u0430/);
  assert.match(mixReportText(graph.lastChild),/\u0447\u0451\u0442\u043a\u0430\u044f \u0441\u043c\u0435\u043d\u0430 \u0431\u0430\u0441\u0430/);
  assert.match(mixReportText(graph.lastChild),/\u041f\u0440\u0435\u0434\u0432\u0430\u0440\u0438\u0442\u0435\u043b\u044c\u043d\u044b\u0439/);
  const requests=posts.filter(p=>p.cmd==="active_transition").length;
  state.active_transition={...state.active_transition,key:"A-B-live",status:"live"};
  data["/api/cmd"]={ok:false,error:"unexpected graph request"};
  await tick();await wait();
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,requests);
  assert.match(mixReportText(graph.lastChild),/\u041f\u043e\u0434\u0442\u0432\u0435\u0440\u0436\u0434/);
  state.active_transition={...state.active_transition,key:"A-B-paused",status:"paused"};
  await tick();await wait();
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,requests);
  assert.match(mixReportText(graph.lastChild),/\u041f\u043b\u0430\u043d \u043d\u0430 \u043f\u0430\u0443\u0437\u0435/);
  state.active_transition={...state.active_transition,key:"A-B-seek",status:"prepared"};
  await tick();await wait();
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,requests);
  assert.equal(graph.children[2].firstChild.textContent,"B");
  state.now.elapsed=10;await tick();await wait();
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,requests);
  state.now={eid:2,duration:180,title:"B",elapsed:2,playing:true};
  state.active_transition={...state.active_transition,key:"A-B-mixing",status:"mixing",cursor:{elapsed:1,span:4,advance:0}};
  await tick();await wait();
  assert.equal(graph.children[0].firstChild.textContent,"A");
  assert.equal(graph.children[2].firstChild.textContent,"B");
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,requests);
  let line=graph.children[1].children[1];
  assert.equal(line.style.transform,"translate3d(19.5000%,0,0)");
  run("Studio.clock(2.5,true)");
  assert.equal(line.style.transform,"translate3d(29.2500%,0,0)");
  // Individual animation frames change only the cursor, never fetch or
  // redraw the static plot.
  const canvas=graph.children[1].firstChild;
  for(let i=1;i<=30;i++)run("Studio.clock("+(2.5+i/60)+",true)");
  assert.equal(line.style.transform,"translate3d(39.0000%,0,0)");
  assert.equal(graph.children[1].firstChild,canvas);
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,requests);
  state.now.elapsed=3;state.now.playing=false;state.paused=true;
  state.active_transition={...state.active_transition,key:"A-B-mixing-paused",status:"mixing_paused",cursor:{elapsed:2,span:4,advance:0}};
  await tick();await wait();
  line=graph.children[1].children[1];
  run("Studio.clock(15,false)");
  assert.equal(line.style.transform,"translate3d(39.0000%,0,0)");
  state.paused=false;
  state.now={eid:2,duration:180,title:"B"};
  state.active_transition={key:"B-C-wait",status:"pending",title_out:"B",title_in:"C",ready:false};
  await tick();await wait();
  assert.equal(graph.firstChild.firstChild.textContent,"B");
  assert.equal(graph.lastChild.firstChild.textContent,"C");
  let release;
  state.active_transition={...state.active_transition,key:"B-C-ready",status:"prepared",ready:true};
  const old=state.active_transition;
  data["/api/cmd"]=new Promise(resolve=>release=resolve);
  await tick();await wait();
  state.now={eid:3,duration:180,title:"C"};
  state.active_transition={key:"C-D-ready",status:"prepared",title_out:"C",title_in:"D",ready:true};
  data["/api/cmd"]={ok:true,transition:{...state.active_transition,preview:{...preview,title_out:"C",title_in:"D"}}};
  await tick();await wait();
  assert.equal(graph.firstChild.firstChild.textContent,"C");
  release({ok:true,transition:{...old,preview:{...preview,title_out:"B",title_in:"C"}}});
  await wait();
  assert.equal(graph.firstChild.firstChild.textContent,"C");
  assert.equal(graph.children[2].firstChild.textContent,"D");
  state.active_transition={...state.active_transition,key:"C-D-retry",ready:true};
  data["/api/cmd"]={ok:false,error:"temporary error"};
  await tick();await wait();
  assert.equal(typeof graph.lastChild.onclick,"function");
  const failedRequests=posts.filter(p=>p.cmd==="active_transition").length;
  await tick();await wait();
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,failedRequests);
  data["/api/cmd"]={ok:true,transition:{...state.active_transition,preview:{...preview,title_out:"C",title_in:"D"}}};
  await graph.lastChild.onclick();
  assert.equal(graph.children[2].firstChild.textContent,"D");
  assert.ok(!posts.some(p=>["mix_preview","play_transition","transition_preview"].includes(p.cmd)));
  await button.onclick();
  assert.ok(graph.classList.contains("hidden"));
  assert.ok(!get("mixpanel").classList.contains("hidden"));
});

test("the fade settings shortcut opens the current graph on the player",async()=>{
  const {host,get,run,tick,posts,data}=await transitionPanel();
  const state={...data["/api/state"],active_transition:{key:"blocked",status:"no_overlap",
    reason:"repeat",title_out:"A",title_in:"A",ready:false}};
  data["/api/state"]=state;
  await tick();
  const shortcut=host.children[2].lastChild;
  assert.equal(typeof shortcut.onclick,"function");
  await shortcut.onclick();
  assert.equal(run("tab"),"now");
  assert.equal(run("sheet.open"),false);
  assert.ok(get("mixpanel").classList.contains("hidden"));
  assert.ok(!get("active-transition-panel").classList.contains("hidden"));
  assert.equal(get("active-transition-panel").firstChild.firstChild.textContent,"A");
  assert.equal(posts.filter(p=>p.cmd==="active_transition").length,0);
});

test("small playlists can opt into a custom scope and retry failed estimates",async()=>{
  const tracks=Array.from({length:12},(_,i)=>({url:String(i),duration:180}));
  const data={"/api/state":{instance:22,rev:3,queue:[],notices:[]},
    "/api/library":{rev:3,active:"x",blacklist:[],lists:[{id:"x",name:"Small",tracks}]},
    "/api/harmonic":{state:"idle"},"/api/cmd":{ok:false,error:"offline"}};
  const {get,run,posts}=await page("panel",data);
  const wait=()=>new Promise(resolve=>setImmediate(resolve));
  await run("openPlaylist('x')");await wait();
  const root=get("mix-order"),controls=root.firstChild;
  assert.equal(controls.children.length,2);
  assert.equal(posts.length,0);
  await root.lastChild.lastChild.onclick();await wait();
  assert.equal(posts.at(-1).scope,"all");
  assert.equal(controls.firstChild.disabled,true);
  data["/api/cmd"]={ok:true,total:12,new_scans:0,eta_low:0,eta_high:0};
  await controls.lastChild.lastChild.lastChild.onclick();await wait();
  assert.equal(controls.firstChild.disabled,false);
  const fields=controls.lastChild.firstChild.lastChild;
  data["/api/cmd"]={ok:true,total:12,new_scans:0,eta_low:0,eta_high:0};
  fields.firstChild.value="tracks";fields.firstChild.onchange();await wait();
  data["/api/cmd"]={ok:true,total:5,new_scans:0,eta_low:0,eta_high:0};
  fields.lastChild.value="5";fields.lastChild.onchange();await wait();
  assert.equal(posts.at(-1).scope,"5");
  data["/api/cmd"]={ok:true,state:"running",pid:"x",job:1,total:5,processed:0};
  await controls.firstChild.onclick();
  assert.deepEqual(posts.at(-1),{cmd:"harmonic_start",instance:22,pid:"x",scope:"5",expected_total:5});
});

test("Twitch rejects fractional reward fields and uses the displayed player and session for every write", async () => {
  const ref = {instance:7,session_id:9};
  const snapshot = {...ref,login:"A",client_id:"client",rewards:[]};
  const data = {"/api/state":{instance:7,rev:1,queue:[],notices:[]},
    "/api/twitch":snapshot,"/api/cmd":{ok:true}};
  const {get,run,posts} = await page("panel",data);
  await run("loadTwitch()");
  get("tw-title").value = "Song";
  for (const [cost,cd] of [["500.5","1"],["500","1.5"],["500","604801"],["0","1"],["","1"],["500",""]]) {
    get("tw-cost").value = cost;
    get("tw-cd").value = cd;
    await get("tw-save").onclick();
    assert.equal(posts.length,0);
    assert.match(get("toasts").lastChild.textContent,/Проверьте название/);
  }
  get("tw-cost").value = "500";
  get("tw-cd").value = "60";
  await get("tw-save").onclick();
  assert.deepEqual(posts[0],{cmd:"tw_create",...ref,title:"Song",cost:500,cooldown:60,prompt:""});
  data["/api/twitch"] = {...snapshot,instance:8,session_id:10,login:"B"};
  await run("loadTwitch()");
  assert.equal(run("tw.login"),"A");
  await get("tw-logout").onclick();
  assert.deepEqual(posts[1],{cmd:"tw_logout",...ref});
});

test("Twitch switches, removed rewards and failed edits leave the editor reusable", async () => {
  const reward = {id:"r",title:"Old",cost:500,cooldown:60,prompt:"private draft"};
  const data = {"/api/state":{instance:7,rev:1,queue:[],notices:[]},
    "/api/twitch":{instance:7,session_id:9,login:"A",rewards:[reward]},
    "/api/cmd":{ok:false,error:"Награда не найдена"}};
  const {get,run,posts,timers} = await page("panel",data);
  get("tw-form").scrollIntoView = () => {};
  const edit = () => {
    run("editReward(tw.rewards[0])");
    get("tw-title").value = "Changed";
    get("tw-title").oninput();
  };
  await run("loadTwitch()");
  edit();
  assert.ok(timers.has(700));
  data["/api/twitch"] = {...data["/api/twitch"],session_id:10,login:"B",rewards:[{...reward,id:"b"}]};
  await run("loadTwitch()");
  await run("flushEdits()");
  assert.equal(posts.length,0);
  assert.equal(timers.has(700),false);
  assert.equal(run("editRid"),null);
  assert.equal(get("tw-save").classList.contains("hidden"),false);
  assert.equal(get("tw-prompt").value,"");
  edit();
  await timers.get(700)();
  assert.equal(posts[0].rid,"b");
  assert.equal(posts[0].session_id,10);
  assert.equal(posts[0].instance,7);
  assert.equal(get("tw-cancel").textContent,"Отменить");
  const retry = get("reward-status-retry").onclick;
  await get("tw-cancel").onclick();
  assert.equal(get("tw-title")["aria-invalid"],undefined);
  assert.equal(run('edits.has("reward")'),false);
  await retry();
  assert.equal(posts.length,1);
  edit();
  data["/api/twitch"] = {...data["/api/twitch"],rewards:[]};
  await run("loadTwitch()");
  assert.equal(run("editRid"),null);
  assert.equal(run('edits.has("reward")'),false);
  assert.equal(get("tw-save").classList.contains("hidden"),false);
  assert.equal(posts.length,1);
});

test("a playlist row can preview related songs and add a single batch without starting Endless Jam",async()=>{
  const selected={url:"https://soundcloud.com/test/a",title:"A",row_id:"second",artist:"Solo"};
  const results=["B","C"].map(title=>({title,url:"https://soundcloud.com/test/"+title}));
  const data={"/api/state":{instance:7,rev:1,notices:[],queue:[],now:{eid:3,title:"Other"}},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Set",tracks:[{...selected,row_id:"first"},selected]}]},
    "/api/cmd":{ok:true,instance:7,search_id:"one",results}};
  const {get,posts,run}=await page("panel",data);
  await run("openPlaylist('p')");
  const list=get("pl-tracks");
  list.lastChild.children[1].onclick();
  const preview=get("menu-items").children.find(b=>b.lastChild==="Похожие треки");
  assert.ok(preview);
  await preview.onclick();
  assert.deepEqual(posts,[{cmd:"pl_jam",instance:7,id:"p",url:selected.url,row_id:"second",preview:true}]);
  assert.equal(get("jam-seed").textContent,"A · Solo");
  const urls=results.map(t=>t.url);
  data["/api/cmd"]={ok:true,added:urls};
  await get("jam-all").onclick();
  assert.deepEqual(posts[1],{cmd:"jam_add",instance:7,search_id:"one",urls});
  assert.equal(posts.length,2);
});

test("shuffle only targets the opened playlist on explicit click and keeps repeated import rows",async()=>{
  const tracks=["a","a","b","b"].map((url,i)=>({url,title:url,row_id:"row"+i}));
  const data={"/api/state":{instance:32,rev:1,notices:[],queue:[]},
    "/api/library":{rev:1,active:"x",blacklist:[],lists:[{id:"x",name:"Playing",tracks:[]},{id:"y",name:"Imported",tracks}]},
    "/api/cmd":{ok:true}};
  const {get,posts,run}=await page("panel",data);
  await run("openPlaylist('y')");
  const list=get("pl-tracks");
  assert.deepEqual(list.children.map(row=>row.dataset.url),["a","a","b","b"]);
  assert.equal(posts.length,0);
  await get("pl-shuffle").onclick();
  assert.deepEqual(posts,[{cmd:"pl_shuffle",instance:32,id:"y"}]);
  run("lib.lists[1].tracks = [0,2,1,3].map(i=>lib.lists[1].tracks[i]);renderLists()");
  assert.deepEqual(list.children.map(row=>row.dataset.url),["a","b","a","b"]);
  assert.equal(new Set(list.children).size,4);
  assert.equal(posts.length,1);
});

test("an adjacent repeat keeps both playlist rows without advertising or fetching an overlap",async()=>{
  const tracks=["a","a","b"].map((url,i)=>({url,title:url,row_id:"r"+i,duration:90}));
  const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:3,elapsed:20};
  const data={"/api/state":{instance:5,rev:1,active:"p",now,upcoming:[tracks[1]],queue:[],notices:[],crossfade_seconds:5},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Live",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"}};
  const commands=[];
  const {get,run,timers}=await page("panel",data,{fetch:async(url,opt)=>{
    if(url==="/api/cmd")commands.push(JSON.parse(opt.body));
    return {ok:true,json:async()=>data[url]};
  }});
  await run("openPlaylist('p')");
  const list=get("pl-tracks");
  assert.equal(list.children.length,3);
  assert.equal(list.firstChild.pairButton,null);
  assert.ok(list.children[1].pairButton);
  await timers.get(250)?.();
  assert.equal(commands.length,0);
  assert.match(get("pair-rail").lastChild.children[1].firstChild.textContent,/Повтор трека без сведения|Repeat without overlap/);
});

test("Auto recognizes a watch alias without merging rows or unrelated links",async()=>{
  const id="fixture0001", short="https://youtu.be/"+id;
  const urls=["https://www.youtube.com/watch?list=q&v="+id,short+"?t=2",
    "https://example.com/watch?v="+id,short,"https://youtu.be:8443/"+id,
    "https://youtube.com/watch?v=fixture0002&v="+id,"https://music.youtube.com/watch?v="+id];
  const tracks=urls.map((url,i)=>({url,title:"S"+i,row_id:"r"+i,duration:90}));
  const now={...tracks[0],playlist_id:"p",kind:"playlist",eid:3,elapsed:20};
  const data={"/api/state":{instance:5,rev:1,active:"p",now,upcoming:[tracks[1]],queue:[],notices:[],crossfade_seconds:5},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Live",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"}};
  const {get,run,timers,posts}=await page("panel",data);
  await run("openPlaylist('p')");
  const rows=get("pl-tracks").children;
  assert.equal(rows.length,tracks.length);
  assert.deepEqual(rows.map(row=>!!row.pairButton),[false,true,true,true,true,true,false]);
  assert.match(get("pl-mix-time").textContent,/10:05/);
  assert.match(get("pl-mix-time").title,/0 \/ 5/);
  assert.match(get("pair-rail").lastChild.children[1].firstChild.textContent,/Повтор трека без сведения|Repeat without overlap/);
  await timers.get(250)?.();
  assert.equal(posts.length,0);
});

test("Auto follows the exact repeated row and sends both occurrence IDs on click",async()=>{
  const tracks=["a","b","a","c"].map((url,i)=>({url,title:url,row_id:"r"+i,mix_bpm:120,duration:90}));
  const now={...tracks[2],playlist_id:"p",kind:"playlist",eid:3,elapsed:20};
  const data={"/api/state":{instance:5,rev:1,active:"p",now,upcoming:[tracks[3]],queue:[],notices:[],crossfade_seconds:5},
    "/api/library":{rev:1,active:"p",blacklist:[],lists:[{id:"p",name:"Live",tracks,smart_mix:true}]},
    "/api/harmonic":{state:"idle"}};
  const calls=[];
  const {get,run,timers}=await page("panel",data,{fetch:async(url,opt)=>{
    if(url!=="/api/cmd")return {ok:true,json:async()=>data[url]};
    calls.push(JSON.parse(opt.body));
    return {ok:true,json:async()=>({ok:false,pending:true})};
  }});
  await run("openPlaylist('p')");
  const list=get("pl-tracks");
  assert.equal(list.children[2].pairButton["aria-pressed"],"true");
  await timers.get(250)();
  assert.deepEqual(calls[0],{cmd:"mix_preview",pid:"p",instance:5,index:2,from:"a",to:"c",from_row:"r2",to_row:"r3",auto:true});
  list.firstChild.pairButton.onclick();
  assert.deepEqual(calls[1],{cmd:"play_transition",pid:"p",instance:5,index:0,from:"a",to:"b",from_row:"r0",to_row:"r1",auto:false});
});

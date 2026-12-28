"use strict";

const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");

function panel(handle) {
  function h(tag, props, ...children) {
    return {
      tag, value:"", children,
      append(...items) { this.children.push(...items); },
      replaceChildren(...items) { this.children = items; },
      setAttribute(k,v) { this[k] = v; },
      addEventListener(type, cb) { this["on"+type] = cb; },
      classList: {
        add(c) { this[c] = true; },
        toggle(c,on) { this[c] = on; }
      },
      showModal() { this.open = true; },
      close() { this.open = false; this.onclose?.(); },
      focus() {},
      ...props
    };
  }
  const ids = {}, calls = [], timers = new Map(), commits = [], notices = [], opened = [];
  const get = id => ids[id] ??= h("div");
  const ctx = vm.createContext({
    S:{instance:39}, viewPl:"mix", h, $:get, icon:name=>name,
    URL, URLSearchParams, trackUrl:s=>s, openPlaylist:async id=>{opened.push(id);},
    lib:{lists:[{id:"mix",name:"Live"},{id:"two",name:"Rock"}]},
    document:{documentElement:{}},
    statusText:(el,render) => el.textContent = render(), text:(id,v)=>get(id).textContent = v,
    resultRow:(track,btn,source) => h("li",{track},null,h("div",{},source),btn),
    finishPlaylistAdd:(...args)=>{ commits.push(args); }, toast:s=>notices.push(s), tick(){},
    post:async(path,data)=>{
      assert.equal(path,"/api/cmd");
      const cmd = JSON.parse(JSON.stringify(data));
      calls.push(cmd);
      return handle(cmd);
    },
    setTimeout(cb,ms) { timers.set(ms,cb); return ms; }, clearTimeout(id) { timers.delete(id); },
  });
  const run = script => vm.runInContext(script,ctx);
  for (const file of ["panel-i18n.js","spotify.js"]) run(readFileSync(join(__dirname,"../web",file),"utf8"));
  run("const tr=PanelI18n.text; Spotify.init()");
  const submit = (value,queue=false,url=value) => {
    get(queue ? "q-url" : "pl-url").value = value;
    return run("Spotify.submit")(value,url,queue);
  };
  return {ctx,get,calls,timers,commits,notices,opened,run,submit};
}

const id = "6rqhFgbbKwnb9MLmUQDhG6";
const track = "https://open.spotify.com/track/"+id;

test("Without a Client ID a text search offers Spotify in the browser or account setup", async () => {
  const p = panel(r=>r.cmd==="spotify_search" ? {ok:false,login_required:true} : {ok:true});
  assert.equal(p.submit("Every Time",false,null),undefined);
  await p.run("Spotify.searchOption")("Every Time").onclick();
  const [outside,inside] = p.get("pl-found").children[0].children;
  assert.ok(!p.get("spotify-login").open);
  await outside.onclick();
  assert.deepEqual(p.calls.at(-1),{cmd:"spotify_open_search",instance:39,q:"Every Time"});
  await inside.onclick();
  assert.equal(p.get("spotify-login").open,true);
});

test("A restricted Spotify account can still open a browser search without signing out", async () => {
  const p = panel(r=>r.cmd==="spotify_search" ? {ok:false,open_search:true,error:"Premium required"} : {ok:true});
  await p.get("q-sources").children[0].children[1].onclick();
  await p.submit("Radio",true,null);
  assert.match(p.get("q-status").textContent,/Premium required/);
  const actions = p.get("q-found").children[0].children;
  assert.equal(actions.length,1);
  await actions[0].onclick();
  assert.deepEqual(p.calls.at(-1),{cmd:"spotify_open_search",instance:39,q:"Radio"});
  assert.ok(!p.get("spotify-login").open);
});

test("Spotify track, album, playlist and URI work from the default input and leave ordinary links alone", async () => {
  for (const url of [track, "https://open.spotify.com/intl-ru/playlist/"+id+"?si=123",
    "https://open.spotify.com/album/"+id, "spotify:playlist:"+id,
    "https://open.spotify.com/playlist/"+id+"?from=/track/"+id]) {
    const p = panel(r=>r.cmd==="spotify_import" ? {ok:true,job:"job1"} :
      {ok:true,done:true,result:{ok:true,pid:"mix",added:2},skipped:1});
    assert.equal(p.submit("title",false,null),undefined);
    assert.equal(p.submit("https://open.spotify.com.example.org/playlist/"+id),undefined);
    await p.submit(url,false,url.startsWith("spotify:") ? null : url);
    if (url === track) {
      assert.deepEqual(p.calls[0],{cmd:"spotify_import",instance:39,url,id:"mix",queue:false});
      assert.deepEqual(p.commits,[[url,"mix",39,{ok:true,pid:"mix",added:2},1]]);
    } else {
      assert.equal(p.get("spotify-login").open,true);
      assert.equal(p.get("import-url").value,url);
      assert.equal(p.get("import-link-target").children[2].text,"Rock");
      p.get("import-link-target").value="two";
      await p.get("import-link").onclick();
      assert.deepEqual(p.calls.at(-2),{cmd:"spotify_import",instance:39,url,destination:"two",merge:false});
      assert.equal(p.opened.length,0);
    }
    assert.deepEqual(p.calls.at(-1),{cmd:"spotify_progress",instance:39,job:"job1"});
    assert.equal(p.submit("https://soundcloud.com/artist/title"),undefined);
    assert.equal(p.calls.length,url===track?2:3);
  }
});

test("Spotify metadata stays text, opening and queueing a result send only its identity", async () => {
  const song = {id,title:"<script>title</script>",artists:["a","b"],seconds:168,url:track};
  const p = panel(r=> {
    if (r.cmd==="spotify_search") return {ok:true,results:[song]};
    if (r.cmd==="spotify_import") return {ok:true,job:"job2"};
    if (r.job) return {ok:true,done:true,result:{ok:true}};
    return {ok:true};
  });
  await p.get("q-sources").children[0].children[1].onclick();
  await p.submit("title",true,null);
  const row = p.get("q-found").children[0];
  assert.equal(row.track.artist,"a, b");
  assert.equal(row.track.title,song.title);
  await row.children[1].children[0].onclick();
  await row.children[2].onclick();
  assert.deepEqual(p.calls.slice(1),[
    {cmd:"spotify_search",instance:39,q:"title"},
    {cmd:"spotify_open",instance:39,id},
    {cmd:"spotify_import",instance:39,url:track,queue:true},
    {cmd:"spotify_progress",instance:39,job:"job2"}
  ]);
  assert.equal(row.children[2].disabled,true);
  assert.equal(p.get("q-status").textContent,"Добавлено в очередь");
  assert.equal(p.get("q-url").value,"title");
});

test("a lost Spotify progress reply retries the same job without a second import", async () => {
  let polls = 0;
  const p = panel(r=>{
    if (r.cmd==="spotify_import") return {ok:true,job:"job3"};
    return ++polls===1 ? {ok:false,error:"offline"} :
      {ok:true,done:true,result:{ok:true,pid:"mix",added:1},skipped:0};
  });
  await p.submit(track);
  assert.equal(p.commits.length,0);
  assert.equal(p.get("pl-progress").classList.hidden,false);
  await p.submit(track);
  assert.equal(p.calls.length,2);
  await p.timers.get(900)();
  assert.deepEqual(p.calls.slice(1),[
    {cmd:"spotify_progress",instance:39,job:"job3"},
    {cmd:"spotify_progress",instance:39,job:"job3"}
  ]);
  assert.deepEqual(p.commits,[[track,"mix",39,{ok:true,pid:"mix",added:1},0]]);
  assert.equal(p.get("pl-progress").classList.hidden,true);
});

test("lost Spotify progress replies eventually report an unknown result and stop polling", async () => {
  const p = panel(r=>r.cmd==="spotify_import" ? {ok:true,job:"job4"} : {ok:false,error:"offline"});
  p.run("PanelI18n.setLanguage('en')");
  await p.submit(track);
  for (const delay of [900,1800,3600]) {
    const poll = p.timers.get(delay);
    p.timers.delete(delay);
    await poll();
  }
  assert.equal(p.timers.size,0);
  assert.equal(p.calls.length,5);
  assert.ok(p.calls.slice(1).every(r=>r.cmd==="spotify_progress" && r.job==="job4"));
  assert.equal(p.get("pl-progress").classList.hidden,true);
  assert.equal(p.commits.length,1);
  assert.equal(p.commits[0][3].ok,false);
  assert.match(p.commits[0][3].error,/Could not check the import status.*offline/);
});

test("a confirmed cancellation settles an import during a status outage", async () => {
  const p = panel(r=>{
    if (r.cmd==="spotify_import") return {ok:true,job:"job5"};
    if (r.cmd==="spotify_cancel") return {ok:true,done:true,result:{ok:false,error:"cancelled"}};
    return {ok:false,error:"offline"};
  });
  await p.submit(track);
  const late = p.timers.get(900);
  await p.get("pl-progress").children[1].onclick();
  await late();
  assert.equal(p.calls.length,3);
  assert.equal(p.commits.length,1);
  assert.equal(p.commits[0][3].error,"cancelled");
  assert.equal(p.get("pl-progress").classList.hidden,true);
});

test("An import can be cancelled by its job and cannot navigate away from another playlist", async () => {
  let cancelled = false;
  const p = panel(r=>{
    if (r.cmd==="spotify_import") return {ok:true,job:"job3"};
    if (r.cmd==="spotify_cancel") cancelled = true;
    return cancelled ? {ok:true,done:true,result:{ok:false,error:"cancelled"}} :
      {ok:true,done:false,total:7,processed:4,matched:3};
  });
  await p.submit(track);
  const progress = p.get("pl-progress");
  assert.equal(progress.children[0].children[1].value,4);
  await p.submit(track);
  assert.equal(p.calls.length,2);
  p.ctx.viewPl = "other";
  const pendingPoll = p.timers.get(900);
  await progress.children[1].onclick();
  assert.equal(p.timers.has(900),false);
  await pendingPoll();
  assert.equal(p.calls.length,3);
  assert.deepEqual(p.calls[2],{cmd:"spotify_cancel",instance:39,job:"job3"});
  assert.deepEqual(p.notices,["cancelled"]);
  assert.equal(progress.classList.hidden,true);
  assert.equal(p.commits.length,0);
});

test("Spotify sign-in opens on demand, polls while pending, and clears the public ID", async () => {
  let status = "off";
  const p = panel(r=>{
    if (r.cmd==="spotify_import") return {ok:false,login_required:true,error:"login"};
    if (r.cmd==="spotify_login") status = "pending";
    if (r.cmd==="spotify_logout") status = "off";
    return {ok:true,connected:status==="on",pending:status==="pending",redirect_uri:"http://127.0.0.1:48937/callback"};
  });
  p.run("PanelI18n.setLanguage('en')");
  await p.submit(track);
  assert.equal(p.get("spotify-login").open,true);
  assert.equal(p.get("spotify-redirect").textContent,"http://127.0.0.1:48937/callback");
  p.get("spotify-id").value = " fake-id ";
  await p.get("spotify-connect").onclick();
  assert.deepEqual(p.calls[2],{cmd:"spotify_login",instance:39,client_id:"fake-id"});
  assert.equal(p.get("spotify-id").value,"");
  assert.equal(p.get("spotify-status").textContent,"Approve access in your browser.");
  status = "on";
  await p.timers.get(1500)();
  assert.equal(p.get("import-ready").classList.hidden,false);
  assert.equal(p.get("spotify-ready").classList.hidden,false);
  assert.equal(p.get("pl-status").textContent,"Spotify is connected. Press + again.");
  await p.get("spotify-disconnect").onclick();
  assert.equal(p.get("spotify-setup").classList.hidden,false);
  assert.equal(p.get("pl-url").value,track);
});

test("A late response from a previous player cannot poll a job or change the current list", async () => {
  let finish;
  const p = panel(()=>new Promise(resolve=>{finish=resolve;}));
  const pending = p.submit(track);
  p.ctx.S = {instance:40};
  p.run("Spotify.reset()");
  finish({ok:true,job:"stale"});
  await pending;
  assert.equal(p.get("pl-add").disabled,false);
  assert.equal(p.calls.length,1);
  assert.equal(p.commits.length,0);
  assert.equal(p.timers.size,0);
});

const yaList = "https://music.yandex.ru/playlists/lk.0e318ec6-b624-4fa2-a73a-ce4e255acac2";
const liked = "https://open.spotify.com/collection/tracks";
test("Yandex links and one-click clipboard imports share progress without Spotify login",async()=>{
  for (const url of [yaList, "https://music.yandex.by/users/name/playlists/12?utm=share"]) {
    const p=panel(r=>r.cmd==="yandex_import" ? {ok:true,job:"job"}
      : r.cmd==="spotify_progress" ? {ok:true,done:true,result:{ok:true,pid:"new",added:3},skipped:1}
      : {ok:true,connected:false});
    assert.equal(p.submit("https://music.yandex.ru.example/playlist/1"),undefined);
    if(url===yaList) {
      await p.get("lists-import").onclick();
      p.ctx.navigator={clipboard:{readText:async()=>"  "+url+"  "}};
      await p.get("import-paste").onclick();
    } else {
      await p.submit(url);
      await p.get("import-link").onclick();
    }
    assert.equal(p.get("spotify-login").open,true);
    assert.deepEqual(p.calls.slice(-2),[
      {cmd:"yandex_import",instance:39,url,destination:null,merge:false},
      {cmd:"spotify_progress",instance:39,job:"job"}
    ]);
    assert.equal(p.commits.length,0);
    assert.equal(p.opened.length,0);
    assert.equal(p.get("import-results").children.length,1);
  }
});

test("Settings show the two independent connection badges before opening the chooser",async()=>{
  const p=panel(()=>({ok:true,connected:false}));
  p.run("Spotify.connections({yandex_connected:true,spotify_connected:false})");
  assert.equal(p.get("yandex-ready").classList.hidden,false);
  assert.equal(p.get("spotify-ready").classList.hidden,true);
  await p.get("spotify-settings").onclick();
  assert.equal(p.calls[0].cmd,"spotify_status");
  assert.equal(p.get("yandex-ready").classList.hidden,false);
  p.run("Spotify.reset()");
  assert.equal(p.get("yandex-ready").classList.hidden,true);
  const html=readFileSync(join(__dirname,"../web/panel.html"),"utf8");
  for (const name of ["spotify","yandex","import"]) {
    assert.ok(html.includes('class="bridge-ok hidden" id="'+name+'-ready" role="status"><svg aria-hidden="true"><use href="#i-check"/></svg>Подключён'));
  }
});

test("setup hyperlinks open fixed browser destinations from the dock",async()=>{
  const p=panel(()=>({ok:true}));
  for (const id of ["spotify-dashboard","yandex-guide","yandex-authorize"]) {
    let prevented=false;
    await p.get(id).onclick({preventDefault(){prevented=true;}});
    assert.ok(prevented);
    assert.deepEqual(p.calls.at(-1),{cmd:id.replace("-","_"),instance:39});
  }
});

test("Yandex setup accepts a redirect, clears the secret and imports Liked Songs",async()=>{
  let connected=false;
  const p=panel(r=>{
    if(r.cmd==="yandex_login")connected=true;
    if(r.cmd==="yandex_import")return {ok:true,job:"job"};
    if(r.job)return {ok:true,done:true,result:{ok:true,pid:"new",added:1}};
    return {ok:true,connected,lists:[]};
  });
  await p.get("yandex-settings").onclick();
  assert.equal(p.get("yandex-setup").classList.hidden,false);
  assert.equal(p.get("spotify-setup").classList.hidden,true);
  p.get("yandex-token").value="https://music.yandex.ru/#access_token=synthetic-token&expires_in=123";
  await p.get("yandex-connect").onclick();
  assert.equal(p.get("yandex-token").value,"");
  assert.deepEqual(p.calls[1],{cmd:"yandex_login",instance:39,token:"synthetic-token"});
  assert.equal(p.get("yandex-ready").classList.hidden,false);
  assert.equal(p.get("import-ready").classList.hidden,false);
  p.get("liked-check").checked=true;
  p.get("liked-check").onchange();
  await p.get("import-selected").onclick();
  assert.equal(p.calls.at(-2).url,"https://music.yandex.ru/collection/tracks");
  assert.equal(p.get("import-results").children.length,1);
  assert.ok(p.calls.slice(2).every(c=>!JSON.stringify(c).includes("synthetic-token")));
});

test("Spotify chooser pages playlists, keeps user titles as text and imports a selection",async()=>{
  const url="https://open.spotify.com/playlist/"+id;
  const p=panel(r=>{
    if (r.cmd==="spotify_library") return {ok:true,lists:[{url:r.offset===0?url+"x":url,title:"<i>Set</i>",count:12}],next:r.offset===0?50:null};
    if (r.cmd==="spotify_import") return {ok:true,job:"import1"};
    if (r.job) return {ok:true,done:true,result:{ok:true,pid:"new",added:1}};
    return {ok:true,connected:true,library_access:true};
  });
  await p.get("spotify-settings").onclick();
  assert.equal(p.calls.at(-2).offset,0);
  assert.equal(p.calls.at(-1).offset,50);
  assert.equal(p.get("lists-more").classList.hidden,true);
  const lists=p.get("import-lists").children;
  assert.equal(lists.length,2);
  assert.equal(lists[0].children[2].text,"<i>Set</i>");
  lists[1].children[0].checked=true;
  lists[1].children[0].onchange();
  assert.equal(p.get("import-all").indeterminate,true);
  await p.get("import-selected").onclick();
  assert.equal(p.calls.at(-2).url,url);
  await p.get("spotify-settings").onclick();
  p.get("liked-check").checked=true;
  p.get("liked-check").onchange();
  await p.get("import-selected").onclick();
  assert.equal(p.calls.at(-2).url,liked);
});

test("a stale playlist page cannot overwrite the other service or import from it",async()=>{
  let release;
  const p=panel(r=>r.cmd==="spotify_library" ? new Promise(resolve=>{release=resolve;})
    : {ok:true,connected:r.cmd==="spotify_status"});
  const opening=p.get("spotify-settings").onclick();
  await new Promise(resolve=>setImmediate(resolve));
  await p.get("import-yandex").onclick();
  release({ok:true,lists:[{url:track,title:"Stale"}]});
  await opening;
  assert.equal(p.get("import-lists").children.length,0);
  assert.equal(p.get("import-yandex")["aria-pressed"],"true");
  assert.equal(p.get("import-ready").classList.hidden,true);
});

test("an older Spotify grant upgrades in one click and redirect copy needs no selection",async()=>{
  const redirect_uri="http://127.0.0.1:48937/callback";
  const p=panel(r=>({ok:true,connected:true,library_access:false,client_id:"existing",redirect_uri}));
  await p.get("spotify-settings").onclick();
  assert.equal(p.get("spotify-upgrade").classList.hidden,false);
  await p.get("spotify-upgrade").onclick();
  assert.deepEqual(p.calls[2],{cmd:"spotify_login",instance:39,client_id:"existing"});
  let copied;
  p.ctx.navigator={clipboard:{writeText:async s=>{copied=s;}}};
  await p.get("spotify-copy").onclick();
  assert.equal(copied,redirect_uri);
  await p.get("import-paste").onclick();
  assert.match(p.get("import-feedback").textContent,/Ctrl\+V/);
  p.get("import-url").value="https://music.yandex.ru/#access_token=do-not-import";
  await p.get("import-link").onclick();
  assert.equal(p.get("spotify-login").open,true);
  assert.ok(!p.calls.some(c=>c.cmd==="yandex_import"));
});

test("multi-select defaults to separate playlists and can merge them in displayed order",async()=>{
  for (const merge of [false,true]) {
    const p=panel(r=>{
      if(r.cmd==="yandex_library")return {ok:true,lists:[{url:yaList,title:"Evening"}]};
      if(r.cmd==="yandex_batch")return {ok:true,job:"job"};
      if(r.job)return {ok:true,done:true,result:{ok:true},collections:2,reports:merge?null:[
        {title:"Liked",added:1,found:2,skipped:0,ok:true,pid:"one"},{title:"Evening",ok:false,error:"private"}
      ]};
      return {ok:true,connected:true};
    });
    await p.get("yandex-settings").onclick();
    const run=p.get("import-selected"),all=p.get("import-all");
    assert.equal(run.disabled,true);
    assert.equal(p.get("import-merge").checked,false);
    all.checked=true;
    all.onchange();
    assert.equal(run.disabled,false);
    assert.equal(run.textContent,"Импортировать (2)");
    assert.equal(p.get("import-lists").children[0].children[0].checked,true);
    p.get("import-merge").checked=merge;
    await run.onclick();
    assert.deepEqual(p.calls.at(-2),{cmd:"yandex_batch",instance:39,merge,
      urls:["https://music.yandex.ru/collection/tracks",yaList]});
    assert.equal(p.opened.length,0);
    assert.equal(p.get("spotify-login").open,true);
    if (!merge) {
      assert.match(p.get("import-summary").textContent,/1 из 2/);
      assert.equal(p.get("import-results").children.length,2);
    }
  }
});

test("tabs isolate account rows, skip empty Yandex placeholders and preserve selection on a repeated click",async()=>{
  const p=panel(r=>{
    if(r.cmd==="spotify_library")return {ok:true,service:"spotify",liked_count:81,lists:[{url:track,title:"Other"}]};
    if(r.cmd==="yandex_library")return {ok:true,service:"yandex",liked_count:840,lists:[
      {url:track,title:"Wrong service",count:9},{url:yaList+"0",title:"Old transfer",count:0},
      {url:yaList,title:"Own",count:15}
    ]};
    return {ok:true,connected:true};
  });
  await p.get("lists-import").onclick();
  assert.equal(p.get("liked-count").textContent,"81 тр.");
  await p.get("import-yandex").onclick();
  assert.equal(p.get("liked-count").textContent,"840 тр.");
  const list=p.get("import-lists").children;
  assert.equal(list.length,1);
  assert.equal(list[0].children[2].text,"Own");
  const check=list[0].children[0];
  check.checked=true;
  check.onchange();
  const calls=p.calls.length;
  await p.get("import-yandex").onclick();
  assert.equal(p.calls.length,calls);
  assert.equal(check.checked,true);
  assert.equal(p.get("import-lists").children[0].children[0],check);
});

test("a missing destination cannot silently turn into a new playlist",async()=>{
  const p=panel(()=>({ok:true,connected:true,lists:[]}));
  await p.get("lists-import").onclick();
  p.get("liked-check").checked=true;
  p.get("liked-check").onchange();
  const field=p.get("import-target");
  field.value="two";
  p.ctx.lib.lists[1].name="Other";
  p.run("Spotify.libraryChanged()");
  assert.equal(field.value,"two");
  assert.equal(field.children[2].text,"Other");
  p.ctx.lib.lists.pop();
  p.run("Spotify.libraryChanged()");
  assert.equal(field.children.at(-1).disabled,true);
  await p.get("import-selected").onclick();
  assert.match(p.get("import-feedback").textContent,/удалён/);
  assert.equal(p.calls.at(-1).cmd,"spotify_library");
});

test("a denied text search cannot reset the picker on the other service",async()=>{
  let respond;
  const p=panel(r=>r.cmd==="spotify_search" ? new Promise(resolve=>{respond=resolve;}) :
    {ok:true,connected:true,lists:[],liked_count:7});
  p.submit("Radio",false,null);
  const search=p.run("Spotify.searchOption")("Radio").onclick();
  await p.get("yandex-settings").onclick();
  p.get("liked-check").checked=true;
  p.get("liked-check").onchange();
  respond({ok:false,login_required:true});
  await search;
  assert.equal(p.get("import-yandex")["aria-pressed"],"true");
  assert.equal(p.get("liked-check").checked,true);
  assert.equal(p.get("import-library").classList.hidden,false);
  assert.equal(p.get("liked-count").textContent,"7 тр.");
});

test("retry recovers the picker and cancelling a pending login does not log out",async()=>{
  let attempt=0;
  const p=panel(r=>r.cmd==="spotify_status" ?
    [{ok:false,error:"offline"},{ok:true,pending:true},{ok:true,connected:true}][attempt++] :
    {ok:true,lists:[]});
  await p.get("lists-import").onclick();
  assert.equal(p.get("import-retry").classList.hidden,false);
  await p.get("import-retry").onclick();
  assert.equal(p.get("import-retry").classList.hidden,true);
  await p.get("spotify-disconnect").onclick();
  assert.deepEqual(p.calls.map(c=>c.cmd),["spotify_status","spotify_status","spotify_cancel_login","spotify_status","spotify_library"]);
});

test("an expired session during the library read returns to sign in",async()=>{
  let connected=true;
  const p=panel(r=>{
    if(r.cmd==="spotify_library") {
      connected=false;
      return {ok:false,login_required:true};
    }
    return {ok:true,connected};
  });
  await p.get("lists-import").onclick();
  assert.equal(p.get("spotify-setup").classList.hidden,false);
  assert.equal(p.get("import-library").classList.hidden,true);
});

test("one choice can append to a named destination or create a new service playlist",async()=>{
  for (const merge of [false,true]) {
    const p=panel(r=>{
      if(r.cmd==="spotify_import") return {ok:true,job:"job"};
      if(r.cmd==="spotify_progress") return {ok:true,done:true,result:{ok:true,name:"Rock",added:2,found:2,pid:"two"}};
      return {ok:true,connected:true,lists:[]};
    });
    await p.get("lists-import").onclick();
    const box=p.get("liked-check");
    box.checked=true;
    box.onchange();
    assert.equal(p.get("import-single").classList.hidden,false);
    p.get("import-target").value="two";
    p.get("import-merge").checked=merge;
    p.get("import-merge").onchange();
    assert.equal(p.get("import-single").classList.hidden,merge);
    await p.get("import-selected").onclick();
    assert.deepEqual(p.calls.at(-2),{cmd:"spotify_import",instance:39,url:liked,destination:merge?null:"two",merge});
    assert.equal(p.opened.length,0);
    await p.get("import-results").children[0].children[0].onclick();
    assert.deepEqual(p.opened,["two"]);
  }
});

test("after a dock reload an active dialog import resumes without starting another job",async()=>{
  const p=panel(r=>r.cmd==="spotify_status"
    ? {ok:true,connected:false,import_job:{job:"job",service:"yandex"}}
    : {ok:true,done:false,job:"job",processed:17,total:55,matched:17});
  await p.get("lists-import").onclick();
  assert.deepEqual(p.calls.map(c=>c.cmd),["spotify_status","spotify_progress"]);
  assert.equal(p.get("import-progress").children[0].children[1].value,17);
  assert.equal(p.get("import-job-title").children[1],"Яндекс Музыка");
  assert.equal(p.opened.length,0);
});

test("minimized imports share one live song line and one polling loop with the modal",async()=>{
  let checked=12;
  const p=panel(r=>{
    if(r.cmd==="spotify_import")return {ok:true,job:"work"};
    if(r.cmd==="spotify_progress")return checked===20
      ? {ok:true,done:true,result:{ok:true,pid:"dest",name:"Songbook",added:20,found:20}}
      : {ok:true,done:false,total:20,processed:checked,matched:8,current:"Artist — <Song "+checked+">",collections:2,finished:1};
    return {ok:true,connected:false};
  });
  await p.get("lists-import").onclick();
  p.get("import-url").value=track;
  await p.get("import-link").onclick();
  const bar=p.get("import-strip"),progress=p.get("import-progress");
  const song=progress.children[0].children[2];
  assert.equal(song.textContent,"Artist — <Song 12>");
  assert.equal(bar.classList.hidden,true);
  progress.children[2].onclick();
  assert.equal(bar.classList.hidden,false);
  assert.equal(p.get("import-strip-label").textContent,"Импорт · Spotify · 2/2");
  assert.equal(p.get("import-strip-count").textContent,"12 / 20");
  assert.equal(p.get("import-strip-song").textContent,song.textContent);
  checked=13;
  await p.timers.get(900)();
  assert.equal(song.textContent,"Artist — <Song 13>");
  assert.equal(p.get("import-strip-meter").value,13);
  assert.equal(p.get("import-strip-song").textContent,song.textContent);
  const count=p.calls.length;
  bar.onclick();
  assert.equal(p.calls.length,count);
  assert.equal(p.get("spotify-login").open,true);
  assert.equal(bar.classList.hidden,true);
  p.get("spotify-close").onclick();
  assert.equal(bar.classList.hidden,false);
  checked=20;
  await p.timers.get(900)();
  assert.equal(bar.classList.hidden,true);
  assert.match(p.notices[0],/Songbook/);
  p.run('Spotify.restore({job:"work",service:"spotify"})');
  assert.equal(p.calls.length,count+1);
  assert.equal(p.opened.length,0);
});

test("dock snapshots reattach in the background without interrupting navigation",async()=>{
  const p=panel(()=>({ok:true,done:false,total:100,processed:20,matched:3,current:"A — B"}));
  const restore=()=>p.run('Spotify.restore({job:"work",service:"yandex"})');
  await restore();
  await restore();
  assert.equal(p.calls.length,1);
  assert.deepEqual(p.calls[0],{cmd:"spotify_progress",instance:39,job:"work"});
  assert.ok(!p.get("spotify-login").open);
  assert.equal(p.get("import-strip").classList.hidden,false);
  assert.equal(p.get("import-strip-song").textContent,"A — B");
  p.run("Spotify.reset()");
  assert.equal(p.get("import-strip").classList.hidden,true);
  assert.equal(p.timers.size,0);
});

test("progress stays inside the import dialog across closing, reopening and cancellation",async()=>{
  const p=panel(r=>{
    if(r.cmd==="yandex_import") return {ok:true,job:"job"};
    if(r.cmd==="spotify_progress")return {ok:true,done:false,total:830,processed:519,matched:500};
    if(r.cmd==="spotify_cancel")return {ok:true,done:true,result:{ok:false,error:"cancelled"}};
    return {ok:true,connected:false};
  });
  await p.get("lists-import").onclick();
  p.get("import-url").value=yaList;
  await p.get("import-link").onclick();
  const progress=p.get("import-progress");
  assert.equal(progress.children[0].children[1].value,519);
  assert.equal(p.get("pl-progress").children.length,0);
  assert.equal(p.get("import-job").classList.hidden,false);
  assert.equal(p.get("import-picker").classList.hidden,true);
  p.get("spotify-close").onclick();
  assert.equal(p.get("import-strip").classList.hidden,false);
  const calls=p.calls.length;
  await p.get("lists-import").onclick();
  assert.equal(p.calls.length,calls);
  await progress.children[1].onclick();
  assert.equal(p.get("import-summary").textContent,"cancelled");
  assert.equal(p.get("import-strip").classList.hidden,true);
  assert.equal(p.opened.length,0);
  await p.get("import-again").onclick();
  assert.equal(p.get("import-picker").classList.hidden,false);
});

function desktop(overrides={}) {
  const menu=[], notices=[], custom=[], auto=[];
  const copied=[];
  const row = i => ({uid:"local"+i, uri:"spotify:track:"+String(i).repeat(22), name:"Song "+i,
    artists:[{name:"Artist"}], duration:{milliseconds:180000},formatListAttributes:{"item.speed":"1"}});
  const rows=[row(1),row(2),row(3)];
  const api={
    PlaylistAPI:{
      getMetadata:async()=>({name:"Set",isOwnedBySelf:true,formatListData:{attributes:{mix:"true"}}}),
      getContents:async()=>({items:rows})
    },
    PlaylistMixingAPI:{
      getCustomTransitionForTrackPair:async(...args)=>{
        custom.push(args);
        return custom.length===1 ? {overlap:{startAMs:170000,startBMs:3200,durationMs:6000},
          preset:{id:3},privateField:"private"} : null;
      },
      getAutoTransitionForTrackPair:async(...args)=>{
        auto.push(args);
        return {overlap:{startAMs:173000,durationMs:7000,isBeatmatched:true}};
      }
    },
    ClipboardAPI:{copy:async value=>copied.push(value)},
    ...overrides
  };
  const ctx=vm.createContext({TextEncoder,Spicetify:{Platform:api,showNotification:text=>notices.push(text),
    ContextMenu:{Item:class {
      constructor(name,run,show){Object.assign(this,{name,run,show});}
      register(){menu.push(this);}
    }}
  }});
  vm.runInContext(readFileSync(join(__dirname,"../spicetify/luma-mix.js"),"utf8"),ctx);
  const target=["spotify:playlist:"+id];
  return {api,rows,menu,custom,auto,notices,copied,copy:()=>menu[0].run(target)};
}

test("A desktop export preserves manual and automatic timing through a Luma paste",async()=>{
  const d=desktop();
  assert.ok(d.menu[0].show(["spotify:playlist:"+id]));
  assert.ok(!d.menu[0].show(["spotify:track:"+id]));
  await d.copy();
  assert.equal(d.custom[0][3].trackAUid,"local1");
  assert.equal(d.auto.length,1);
  assert.equal(d.copied.length,1);
  const raw=d.copied[0], mix=JSON.parse(raw);
  assert.ok(!raw.includes("private")&&!raw.includes("local1"));
  assert.equal(mix.tracks[0].next.custom,true);
  assert.equal(mix.tracks[0].next.b,3200);
  assert.equal(mix.tracks[1].next.custom,false);
  assert.equal(mix.tracks[1].next.sync,true);
  const p=panel(r=>r.cmd==="spotify_import"?{ok:true,job:"job1"}:
    {ok:true,done:true,result:{ok:true,mix_pairs:2,pid:"mix",added:3}});
  await p.submit(raw,false,null);
  assert.deepEqual(p.calls[0],{cmd:"spotify_import",instance:39,mix,id:"mix"});
  assert.equal(p.commits.length,1);
  assert.equal(p.notices.length,1);
  await p.submit(raw,true,null);
  assert.equal(p.calls.length,2);
  assert.match(p.get("q-status").textContent,/плейлист/);
});

test("Export never joins over unsupported rows and reports an unavailable client",async()=>{
  const d=desktop();
  d.rows[1].uri="spotify:episode:"+id;
  await d.copy();
  assert.equal(d.copied.length,0);
  assert.equal(d.custom.length,0);
  const unavailable=desktop({PlaylistMixingAPI:null});
  await unavailable.copy();
  assert.match(unavailable.notices[0],/недоступен/);
});

test("the playlist input detects links independently of the preceding service",async()=>{
  const p=panel(r=>r.cmd==="spotify_import"?{ok:true,job:"job1"}:
    {ok:true,done:true,result:{ok:true,pid:"mix",added:1}});
  await p.submit(track);
  assert.equal(p.submit("Some Artist",false,null),undefined);
  assert.equal(p.submit("https://youtu.be/abcd"),undefined);
  assert.equal(p.calls.length,2);
  const html=readFileSync(join(__dirname,"../web/panel.html"),"utf8");
  assert.doesNotMatch(html,/id="pl-sources"/);
  assert.match(html,/id="pl-url" placeholder="[^"]*YouTube[^"]*Spotify[^"]*Яндекс Музык[^"]*SoundCloud/);
  await p.get("pl-import-open").onclick();
  assert.ok(p.get("spotify-login").open);
});

test("a dropped Mix imports into its original playlist and rejects stale or oversized reads",async()=>{
  const d=desktop();
  await d.copy();
  const p=panel(r=>r.cmd==="spotify_import"?{ok:true,job:"job1"}:
    {ok:true,done:true,result:{ok:true,mix_pairs:2,pid:"mix",added:3}});
  const choose = source => p.get("pl-url").ondrop({preventDefault(){},dataTransfer:{files:[source]}});
  await choose({size:2**21,text:async()=>d.copied[0]});
  assert.equal(p.calls.length,0);
  await choose({size:800,text:async()=>{p.ctx.viewPl="other";return d.copied[0];}});
  assert.equal(p.calls.length,0);
  p.ctx.viewPl="mix";
  await choose({size:800,text:async()=>d.copied[0]});
  assert.deepEqual(p.calls[0],{cmd:"spotify_import",instance:39,mix:JSON.parse(d.copied[0]),id:"mix"});
  assert.equal(p.commits.length,1);
});

test("A read-only 840-track Mix exports every available pair including page boundaries",async()=>{
  const d=desktop();
  const rows=Array.from({length:840},(_,i)=>({...d.rows[0],uid:"row"+i,uri:"spotify:track:"+String(i).padStart(22,"0")}));
  d.api.PlaylistAPI.getMetadata=async()=>({name:"Public",isOwnedBySelf:false,canAdd:false,
    formatListData:{attributes:{mix:"true"}}});
  d.api.PlaylistAPI.getContents=async(uri,{offset=0,limit=100}={})=>
    ({items:rows.slice(offset,offset+limit),totalLength:840});
  d.api.PlaylistMixingAPI.getCustomTransitionForTrackPair=async()=>{throw Error("unavailable");};
  await d.copy();
  const mix=JSON.parse(d.copied[0]);
  assert.equal(mix.tracks.length,840);
  assert.equal(d.auto.length,839);
  assert.equal(mix.tracks[499].next.to,mix.tracks[500].id);
  assert.equal(mix.tracks[838].next.to,mix.tracks[839].id);
  assert.equal(mix.tracks[838].next.custom,false);
  const p=panel(r=>r.cmd==="spotify_import"?{ok:true,job:"job1"}:
    {ok:true,done:true,result:{ok:true,mix_pairs:839,pid:"mix",added:840}});
  await p.submit(d.copied[0],false,null);
  assert.equal(p.calls[0].mix.tracks.length,840);
});

test("the saved counter, preview and live destination follow disk publications, never lookup counts",async()=>{
  let end = false;
  const p=panel(r=>{
    if (r.cmd==="spotify_progress") return end
      ? {ok:true,done:true,result:{ok:true,pid:"target",added:3,found:3,name:"Set"}}
      : {ok:true,done:false,pid:"target",name:"Set",saved:2,processed:3,matched:3,total:4,failed:1,
        current:"Artist — B",preview:[{title:"A"},{artist:"Artist",title:"<C>"}]};
    throw new Error(r.cmd);
  });
  await p.run('Spotify.restore({job:"durable",service:"spotify"})');
  assert.equal(p.get("import-strip-count").textContent,"2 / 4");
  assert.equal(p.get("import-strip-meter").value,2);
  assert.equal(p.get("import-progress").children[0].children[1].value,2);
  assert.match(p.get("import-progress").children[0].children[0].textContent,/Сохранено 2 из 4.*Ошибок.*1/);
  assert.equal(p.get("import-saved").children[1].children[1].text,"Artist — <C>");
  assert.deepEqual(p.opened,[]);
  p.get("import-strip").onclick();
  await p.get("import-open").onclick();
  assert.deepEqual(p.opened,["target"]);
  p.ctx.viewPl="two";
  end=true;
  assert.deepEqual([...p.timers.keys()],[250]);
  await p.timers.get(250)();
  assert.deepEqual(p.opened,["target"]);
  assert.deepEqual(p.commits,[]);
  assert.equal(p.ctx.viewPl,"two");
  assert.equal(p.get("import-strip").classList.hidden,true);
});

test("reopening a stopped import waits for a click and retries only the same job once",async()=>{
  let running=false, resolve;
  const p=panel(r=>{
    if(r.cmd==="spotify_resume") return new Promise(done=>{resolve=done;});
    if(r.cmd==="spotify_progress") return running
      ? {ok:true,done:true,job:r.job,result:{ok:true,pid:"target",name:"ABC",added:3,found:3}}
      : {ok:true,done:true,job:r.job,resumable:true,pid:"target",name:"ABC",saved:2,total:3,
        preview:[{title:"A"},{title:"C"}],result:{ok:false,error:"Interrupted"}};
    throw new Error(r.cmd);
  });
  for(let i=0;i<3;i++)await p.run('Spotify.restore({job:"stable",service:"yandex",paused:true})');
  assert.equal(p.calls.length,1);
  assert.equal(p.timers.size,0);
  assert.ok(!p.get("spotify-login").open);
  assert.equal(p.get("import-strip-count").textContent,"2 / 3");
  p.get("import-strip").onclick();
  assert.equal(p.get("import-recovery").classList.hidden,false);
  assert.match(p.get("import-summary").textContent,/Interrupted.*2.*3/);
  const retry=p.get("import-resume").onclick();
  await p.get("import-resume").onclick();
  assert.deepEqual(p.calls.at(-1),{cmd:"spotify_resume",instance:39,job:"stable"});
  assert.equal(p.calls.length,2);
  running=true;
  resolve({ok:true,job:"stable"});
  await retry;
  assert.equal(p.get("import-recovery").classList.hidden,true);
  assert.equal(p.get("import-summary").textContent,"Импорт завершён");
  assert.deepEqual(p.opened,[]);
});

test("cancel keeps the saved preview and finishing without pending rows does not import again",async()=>{
  let kept=false;
  const p=panel(r=>{
    if(r.cmd==="spotify_cancel") return {ok:true,done:true,resumable:true,pid:"p",saved:1,total:8,
      result:{ok:false,error:"Stopped"},preview:[{title:"First"}]};
    if(r.cmd==="spotify_keep") {kept=true;return {ok:true,job:"s"};}
    if(r.cmd==="spotify_progress")return kept ? {ok:true,done:true,result:{ok:true,kept:true}} :
      {ok:true,done:false,pid:"p",name:"A",saved:1,total:8};
    throw new Error(r.cmd);
  });
  await p.run('Spotify.watch({job:"s",service:"link"},"link","mix",39)');
  p.get("import-strip").onclick();
  await p.get("import-progress").children[1].onclick();
  assert.equal(p.get("import-saved").children.length,1);
  assert.equal(p.get("import-recovery").classList.hidden,false);
  await p.get("import-keep").onclick();
  assert.match(p.get("import-summary").textContent,/остались/);
  assert.equal(p.get("import-recovery").classList.hidden,true);
  assert.deepEqual(p.calls.map(c=>c.cmd),["spotify_progress","spotify_cancel","spotify_keep","spotify_progress"]);
  assert.deepEqual(p.opened,[]);
});

test("a completed import wakes the dock without waiting or issuing overlapping reads",async()=>{
  let complete;
  const p=panel(r=>{
    assert.equal(r.cmd,"spotify_progress");
    if (p.calls.length===1) return {ok:true,done:false,pid:"target",saved:2,total:3,name:"Set"};
    return new Promise(resolve=>{complete=resolve;});
  });
  const active='Spotify.restore({job:"durable",service:"spotify"})';
  await p.run(active);
  await p.run(active);
  assert.equal(p.calls.length,1);
  assert.deepEqual([...p.timers.keys()],[250]);
  const final=p.run("Spotify.restore(null)");
  await p.run("Spotify.restore(null)");
  assert.equal(p.calls.length,2);
  assert.equal(p.timers.size,0);
  assert.equal(p.notices.length,0);
  complete({ok:true,done:true,result:{ok:true,pid:"target",name:"Set",added:3,found:3}});
  await final;
  assert.equal(p.get("import-strip").classList.hidden,true);
  assert.equal(p.notices.length,1);
  assert.deepEqual(p.opened,[]);
});

test("a dock carries the displayed attempt into resume, cancel and keep",async()=>{
  let attempt="paused",done=true,kept=false;
  const p=panel(r=>{
    if(r.cmd==="spotify_progress")return {ok:true,job:r.job,done,attempt,resumable:done&&!kept,
      pid:"p",saved:2,total:3,result:done?{ok:kept,kept}:undefined};
    if(r.cmd==="spotify_resume"){done=false;attempt="next";return {ok:true,attempt};}
    if(r.cmd==="spotify_cancel"){done=true;return {ok:true,attempt,done,resumable:true,pid:"p",saved:2,total:3};}
    if(r.cmd==="spotify_keep"){kept=true;attempt="last";return {ok:true,attempt};}
    throw new Error(r.cmd);
  });
  await p.run('Spotify.restore({job:"j",service:"spotify",paused:true,attempt:"paused"})');
  await p.get("import-resume").onclick();
  await p.get("import-progress").children[1].onclick();
  await p.get("import-keep").onclick();
  assert.deepEqual(p.calls.filter(c=>c.cmd!=="spotify_progress").map(c=>[c.cmd,c.attempt]),
    [["spotify_resume","paused"],["spotify_cancel","next"],["spotify_keep","next"]]);
});

test("a fast import announcement and a late button reply share one receipt",async()=>{
  for(const order of ["during","after","edited","other","failed"]){
    let done=order!=="during";
    const p=panel(r=>{
      assert.equal(r.cmd,"spotify_progress");
      return {ok:true,job:r.job,done,pid:"p",saved:done?1:0,total:1,
        result:done?{ok:order!=="failed",pid:"p",added:order==="failed"?0:1}:undefined};
    });
    p.get("pl-url").value="link";
    await p.run('Spotify.restore({job:"job",service:"link"})');
    if(order==="edited") p.get("pl-url").value="new";
    if(order==="other") p.ctx.viewPl="two";
    await p.run('Spotify.watch({job:"job",service:"link"},"link","mix",39)');
    if(!done){done=true;await p.run("Spotify.restore(null)");}
    assert.equal(p.get("pl-url").value,order==="edited"?"new":["failed","other"].includes(order)?"link":"",order);
    assert.equal(p.notices.length,1,order);
    assert.equal(p.calls.length,order==="during"?2:1,order);
    assert.deepEqual(p.opened,[]);
  }
});

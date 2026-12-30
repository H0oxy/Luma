// Run the panel HTML and JS delivered by this debug player in the project's DOM fixture.
const assert=require("node:assert/strict"),fs=require("node:fs"),path=require("node:path");
const {LUMA_PANEL_PORT:port,LUMA_PANEL_CASE:mode}=process.env;
assert(/^\d+$/.test(port)&&+port>=1024&&+port<65536);
const base="http://127.0.0.1:"+port;
const pause=ms=>new Promise(r=>setTimeout(r,ms));
const journal={mode,commands:[],marks:[],states:[]},commands=journal.commands;
const read=async(route,options={})=>{
  assert(/^\/[a-z][a-z0-9/.-]*$/.test(route) && !route.includes('..'),route);
  if(options.body){
    const data=JSON.parse(options.body);
    assert.equal(route,"/api/cmd");
    const allowed=["pl_play","pause","skip","back","seek","play_now","active_transition","transition_preview","pl_select"];
    if(mode==="restore")allowed.push("harmonic_start","harmonic_off","mix_preview");
    assert(allowed.includes(data.cmd),data.cmd);
    if(data.cmd==="mix_preview")assert.equal(data.auto,true);
    commands.push({t:Date.now(),cmd:data.cmd,key:data.key,row:data.row_id,eid:data.eid});
  }
  const r=await fetch(base+route,{...options,redirect:"error"});
  assert.equal(r.status,200,route);
  return r;
};
const mark=event=>journal.marks.push({t:Date.now(),event});
const file=t=>t?.url?.split("/").at(-1)?.replace(".wav","");
async function fixture(page){
  assert.equal(await (await read("/api/identity")).text(),"Luma");
  const source={};
  for(const name of ["panel.html","studio.js","panel-i18n.js","downloads.js","mix-preview.js","spotify.js"])
    source[name]=await (await read(name==="panel.html"?"/panel":"/"+name)).text();
  source['music-meter.js']=fs.readFileSync(path.resolve('web/music-meter.js'),'utf8');
  assert((await (await read("/widget-themes.js")).text()).includes(source['music-meter.js']));
  for(const [name,code] of Object.entries(source))
    assert.equal(code,fs.readFileSync(path.join(__dirname,"../web",name),"utf8"),name);
  return await page("panel",{},{
    innerWidth:1600,fetch:read,clearTimeout,
    setTimeout:(fn,ms)=>setTimeout(fn,ms).unref()
  });
}
module.exports=async page=>{
  try {
    await check(await fixture(page));
    console.log("ALBUM_OK",JSON.stringify(journal.marks));
  } catch(error) {
    console.error(JSON.stringify(journal));
    throw error;
  }
};
async function check({get,run,tick}){
  let stamp="";
  const state=()=>run("S");
  const wait=async(pred,name,limit=12000,step=65)=>{
    const start=Date.now();
    while(Date.now()-start<limit){
      await tick();
      const s=state();
      if(s){
        const p=s.active_transition,n=s.now;
        const x={now:file(n),eid:n?.eid,row:n?.row_id,active:s.active,playing:n?.playing,
          pending:file(s.pending),paused:s.paused,status:p?.status,revision:p?.plan_revision,
          incoming:p?.row_in||p?.url_in?.split("/").at(-1),transition:s.transition_rev,
          queue:s.personal_queue?.map(q=>[q.title,!!q.deferred]),kind:n?.kind};
        if(JSON.stringify(x)!==stamp){
          stamp=JSON.stringify(x);
          journal.states.push({...x,t:Date.now(),elapsed:n?.elapsed});
        }
        if(pred(s)){mark(name);return s;}
      }
      await pause(step);
    }
    throw Error("timeout "+name+" "+stamp+" "+JSON.stringify(state()?.notices));
  };
  const graph=()=>!!get("pair-rail").lastChild?.children?.some(el=>el.classList?.contains("pair-chart"));
  const rendered=async(name)=>{
    for(let i=0;i<100;i++){
      if(graph()){mark(name);return;}
      if(i%5===4)await tick();
      await pause(15);
    }
    throw Error("no graph "+name);
  };
  const open=async pid=>{
    await run("openPlaylist('"+pid+"')");
    for(let i=0;i<50;i++){
      if(get("pl-tracks").firstChild?.dataset.pid===pid)return;
      await pause(20);
    }
    throw Error("unable to open "+pid);
  };
  const click=async(pid,index)=>{
    const row=get("pl-tracks").children[index];
    assert.equal(row.dataset.pid,pid);
    assert.equal(!!row.pairButton,mode==="restore");
    mark(pid+index+" click");
    const result=await row.firstChild.onclick();
    assert(result?.ok,JSON.stringify(result));
  };
  await wait(s=>s.instance!=null&&s.personal_queue?.length===1,"loaded",5000);
  await open("p");
  if(mode==="restore"){
    const rows=()=>get("pl-tracks").children;
    const order=()=>rows().map(row=>row.dataset.rowId).join(" ");
    const toggle=()=>get("mix-order").firstChild.firstChild;
    const readyFor=row=>s=>s.active_transition?.ready && s.active_transition?.row_in===row;
    const checkGraph=async(s,label)=>{
      await rendered(label);
      assert.equal(commands.filter(c=>c.cmd==="active_transition"&&c.key===s.active_transition.key).length,1);
      return get("pair-rail").lastChild.children[1];
    };
    assert.equal(order(),"p0 p1 p2 p3");
    await toggle().onclick();
    await wait(()=>toggle()["aria-checked"]==="true","mix enabled",6000);
    assert.equal(order(),"p0 p3 p1 p2");
    await click("p",1);
    const playing=await wait(s=>s.now?.row_id==="p3"&&s.now.playing,"D playing");
    assert.equal(playing.personal_queue[0].deferred,true);
    assert.equal(playing.upcoming[0].row_id,"p1");
    const mixed=await wait(readyFor("p1"),"D to B prepared");
    const graphB=await checkGraph(mixed,"D to B graph");
    const from=mixed.now.elapsed;
    await toggle().onclick();
    const restored=await wait(s=>toggle()["aria-checked"]==="false"&&s.upcoming[0]?.row_id==="p0","source order");
    assert.equal(order(),"p0 p1 p2 p3");
    assert.equal(restored.now.eid,playing.now.eid);
    assert.equal(rows()[3].pairButton,null);
    const original=await wait(readyFor("p0"),"D to A prepared");
    const graphA=await checkGraph(original,"D to A graph");
    assert.ok(graphA!==graphB);
    assert.equal(original.now.eid,playing.now.eid);
    assert(original.now.elapsed+.03>=from);
    assert.equal(original.personal_queue[0].deferred,true);
    assert.deepEqual(commands.filter(c=>["harmonic_start","pl_play","harmonic_off"].includes(c.cmd)).map(c=>c.cmd),
      ["harmonic_start","pl_play","harmonic_off"]);
    assert((await get("b-skip").onclick()).ok);
    const next=await wait(s=>s.now?.row_id==="p0"&&s.now.playing,"Next starts A");
    assert.equal(next.personal_queue[0].deferred,true);
    assert.equal(next.upcoming[0].row_id,"p1");
    return;
  }
  await click("p",mode==="context"?3:1);
  const first=await wait(s=>file(s.now)==="b"&&s.now.playing,"first playing");
  assert.equal(first.now?.playlist_id,"p");
  assert.equal(first.personal_queue?.[0]?.deferred,true);
  const active=s=>s.active_transition||{};
  if(mode==="flow"){
    const ready=await wait(s=>active(s).ready&&active(s).playlist_in==="p"&&active(s).url_in.endsWith("/c.wav"),"first ready",14000);
    assert(!active(ready).preview);
    await rendered("album graph");
    assert.equal(commands.filter(c=>c.cmd==="active_transition").length,1);
    await run("go('now')");
    await get('mix-graph-toggle').onclick();
    await open("p");
    await rendered("graph after tab change");
    assert.equal(commands.filter(c=>c.cmd==="active_transition").length,1);
    await get("pl-tracks").children[1].firstChild.onclick();
    const stopped=await wait(s=>s.paused,"paused",4000);
    assert.equal(stopped.now.eid,first.now.eid);
    await pause(320);await tick();
    const frozen=state().now.elapsed;
    await pause(220);await tick();
    assert(Math.abs(frozen-state().now.elapsed)<.035,"paused playhead changed");
    await get("pl-tracks").children[1].firstChild.onclick();
    const resumed=await wait(s=>!s.paused&&s.now?.playing,"resumed");
    assert.equal(resumed.now.eid,first.now.eid);
    assert(Math.abs(resumed.now.elapsed-frozen)<.55);
    let elapsed=frozen;
    const incoming=await wait(s=>{
      const key=file(s.now);
      assert(["b","c"].includes(key),JSON.stringify(s.now));
      if(key==="b"){
        assert(s.now.elapsed+.12>=elapsed,"unexpected jump "+elapsed+" -> "+s.now.elapsed);
        elapsed=s.now.elapsed;
      }
      return key==="c"&&s.now.playing;
    },"natural successor",23500);
    assert.equal(incoming.now.playlist_id,"p");
    assert.equal(incoming.personal_queue[0].deferred,true);
    assert.equal(incoming.transition_rev,1);
    assert.equal(active(incoming).status,"mixing");
    await rendered("overlap graph");
    const after=await wait(s=>file(s.now)==="c"&&active(s).status!=="mixing","overlap complete",12000);
    assert.equal(after.transition_rev,1);
    assert.equal(after.personal_queue[0].deferred,true);
    await click("p",1);
    const warm=await wait(s=>file(s.now)==="b"&&s.now.playing,"warm playing");
    assert.notEqual(warm.now.eid,first.now.eid);
    await wait(s=>active(s).ready&&active(s).playlist_in==="p"&&active(s).url_in.endsWith("/c.wav"),"warm ready");
    await rendered("warm graph");
  }else if(mode==="context"){
    assert.equal(first.now.row_id,"p3");
    assert.equal(first.upcoming[0].row_id,"p4");
    const jump=await Promise.all([get("b-skip").onclick(),get("b-skip").onclick()]);
    assert(jump.every(r=>r.ok),JSON.stringify(jump));
    const skipped=await wait(s=>s.now?.row_id==="p5"&&s.now.playing,"two next clicks",8000);
    assert.equal(skipped.personal_queue[0].deferred,true);
    await pause(1050);
    assert((await get("b-back").onclick()).ok);
    // Previous replays only an entry that actually started. A rapid
    // double Next can supersede p4 before it has emitted any samples.
    const replay=await wait(s=>s.now?.kind==="replay"&&s.now.playing,"previous replay",8000);
    assert(["b","d"].includes(file(replay.now)));
    assert(replay.personal_queue.some(row=>row.deferred && row.title==="M"));
    assert((await get("b-skip").onclick()).ok);
    await wait(s=>s.now?.row_id==="p5"&&s.now.playing,"resume after replay",8000);
    await open("q");
    await click('q',1);
    const second=await wait(s=>s.now?.row_id==="q1"&&s.now.playing,"second album",8500);
    assert.equal(second.active,"q");
    assert.equal(second.upcoming[0].row_id,"q2");
    assert.equal(second.personal_queue[0].deferred,true);
  }else throw Error("unknown mode");
  await run("go('now')");
  await tick();
  const prior=get("personal-queue").firstChild;
  assert.equal(prior?.dataset.deferred,"true");
  assert((await prior.firstChild.onclick()).ok);
  const restored=await wait(s=>file(s.now)==="m"&&s.now.playing,"held manual restored");
  assert.equal(restored.now.kind,"manual");
  assert.equal(restored.personal_queue.length,0);
  assert(!commands.some(c=>c.cmd==="mix_preview"));
}

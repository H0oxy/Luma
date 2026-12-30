"use strict";
// Auto selects a real playlist transition. The dock only draws the device clock.
const MixPreview = (() => {
  const L=(ru,en)=>PanelI18n.lang==="en"?en:ru;
  const seconds=v=>v.toLocaleString(PanelI18n.lang,{maximumFractionDigits:2})+L(" с"," s");
  const rail=()=>$("pair-rail");
  let list, rows, session, pinned, selected, following, lastKey;
  let liveRequest, live, refresh, request;
  const sameRow=(a,b)=>a?.url===b.url && a?.row_id===b.row_id;
  // Keep occurrence IDs for navigation. Only compare recordings for
  // overlap eligibility, and only parse URLs on a possible alias hit.
  function sameRecording(a,b){
    if(a.url===b.url)return true;
    const id=youtubeHint(a.url);
    if(!id || !b.url?.includes(id))return false;
    return [a.url,b.url].every(href=>{
      if(!/^https?:\/\/(?:www\.)?(?:m\.)?(?:youtu\.be|(?:music\.)?youtube\.com)\//i.test(href))return false;
      const url=new URL(href);
      const path=url.pathname.replace(/\/+$/,"");
      if(url.hostname.endsWith("youtu.be"))return path==="/"+id;
      if(path==="/watch")return url.searchParams.get("v")===id;
      return ["/shorts/","/live/","/embed/"].some(prefix=>path===prefix+id);
    });
  }
  function isNext(card){
    if(following!==card.i || S.active!==list.id || !(S.crossfade_seconds>0))return false;
    const plan=S.active_transition;
    if(plan?.key)return plan.playlist_in===list.id && plan.url_in===card.b.url && plan.row_in===card.b.row_id;
    return sameRow(S.upcoming?.[0],card.b) && !S.queue?.length && !S.personal_queue?.some(t=>!t.deferred);
  }
  const button=(label,action,cls,...children)=>h("button",{type:"button",class:cls,
    title:label,"aria-label":label,onclick:action},...children);
  const position=(p,i)=>p.tracks[(i+p.tracks.length)%p.tracks.length];
  // Time for one pass, without wrapping back to the first song. Refine
  // the estimate as plans arrive. A title or cover change is immaterial.
  const timings=new Map();
  const timingKey=(a,b)=>JSON.stringify([a.url,a.row_id,b.url,b.row_id,a.duration,b.duration,a.mix_outro,b.mix_intro,a.spotify_mix,b.spotify_mix?.slot]);
  function summary(){
    const node=$("pl-mix-time");
    node.textContent=node.title="";
    if(!list?.smart_mix || list.tracks.some(t=>!(t.duration>0)))return;
    const hms=n=>{
      n=Math.round(n);
      return n<3600?fmt(n):Math.floor(n/3600)+":"+fmt(n%3600).padStart(5,"0");
    };
    const full=list.tracks.reduce((t,row)=>t+row.duration,0);
    node.textContent=" · "+hms(full);
    if(!(S.crossfade_seconds>0))return;
    let saved=0, measured=0, possible=0;
    for(let i=1;i<list.tracks.length;i++){
      const a=list.tracks[i-1],b=list.tracks[i];
      if(!rows[i-1].pairButton)continue;
      possible++;
      const actual=timings.size?timings.get(timingKey(a,b)):null;
      if(actual!=null){
        saved+=actual;
        measured++;
      }else{
        const mark=(n,d)=>n>=.15&&n<=24?Math.min(n,d/3):0;
        const bpm=b.mix_bpm;
        const beats=bpm && a.mix_bpm && Math.abs(a.mix_bpm/bpm-1)<.05?16:8;
        const overlap=bpm?Math.max(3,Math.min(9,beats*60/bpm)):5;
        saved+=mark(a.mix_outro,a.duration)+mark(b.mix_intro,b.duration)+Math.min(overlap,a.duration/3,b.duration/3);
      }
    }
    node.textContent+=" · "+L("в миксе ≈ ","mixed ≈ ")+hms(full-saved);
    node.title=L("Расчёт на один проход. Подготовлено переходов ","One pass. Planned transitions ")+
      measured+" / "+possible+L(". Остальные оценены по темпу и меткам.",". Others estimated from tempo and cues.");
  }
  function stop(){
    clearTimeout(refresh);
    request?.abort();
    request=null;
    selected?.button?.classList.remove("listening");
  }
  function close(){
    stop();
    liveRequest?.controller.abort();
    session=list=rows=pinned=selected=following=lastKey=liveRequest=live=null;
    timings.clear();
    summary();
    $("t-lists").classList.remove("with-pair");
    rail().classList.remove("expanded");
    rail().classList.add("hidden");
    rail().replaceChildren();
  }
  const sessionId=p=>JSON.stringify([S?.instance,p.id,PanelI18n.lang,!!p.smart_mix]);
  // Library revisions cover every playlist. Skip row handlers, attributes
  // and timing estimates when only another collection changed.
  function reuse(p,children){
    const tracks=list?.tracks;
    if(!tracks || tracks===p.tracks || session!==sessionId(p) ||
      p.tracks.length!==tracks.length || children.length!==rows.length)return false;
    for(let i=0;i<tracks.length;i++){
      const a=tracks[i],b=p.tracks[i];
      if(rows[i]!==children[i])return false;
      if(a===b)continue;
      const keys=Object.keys(a);
      if(keys.length!==Object.keys(b).length || keys.some(k=>a[k]!==b[k]))return false;
    }
    list=p;
    state(S);
    return true;
  }
  function playlist(p,items){
    if(!p.smart_mix || items.length<2){
      for(const row of items){
        row.pairButton?.remove();
        row.pairButton=null;
      }
      if(items.length<2){close();return;}
    }
    const token=sessionId(p);
    if(token!==session)close();
    session=token;
    list=p;
    rows=items;
    $("t-lists").classList.add("with-pair");
    rail().classList.remove("hidden");
    rail().setAttribute("aria-label",L("Переход между треками","Track transition"));
    if(p.smart_mix)items.forEach((row,i)=>{
      const a=p.tracks[i],b=position(p,i+1);
      if(sameRecording(a,b)){
        row.pairButton?.remove();
        row.pairButton=null;
        return;
      }
      const label=L("Перейти к сведению","Play transition")+" · "+a.title+" → "+b.title;
      let btn=row.pairButton;
      if(!btn){
        btn=button(label,()=>choose(row.pairIndex),"pair-auto",icon("wave"),tr("Авто"));
        row.insertBefore(btn,row.lastChild);
        row.pairButton=btn;
        btn.setAttribute("aria-controls","pair-rail");
        btn.setAttribute("aria-pressed","false");
      }else if(btn.title!==label){
        btn.title=label;
        btn.setAttribute("aria-label",label);
      }
      row.pairIndex=i;
    });
    if(selected && !refreshPair(selected)){
      stop();
      selected.button?.setAttribute("aria-pressed","false");
      pinned=selected=live=null;
    }
    lastKey=null;
    state(S);
  }
  function same(pair,i){
    return sameRow(pair.a,position(list,i)) && sameRow(pair.b,position(list,i+1));
  }
  function refreshPair(card){
    const i=card.i;
    if(i>=list.tracks.length || !same(card,i))return false;
    const a=position(list,i),b=position(list,i+1),button=rows[i].pairButton;
    if(!!button!==!!card.button)return false;
    // The server checks both rows while preparing a passive graph. A late
    // edit can cancel that read. Only retry locally for the revised pair.
    const revised=(x,y)=>x!==y && JSON.stringify(x)!==JSON.stringify(y);
    const changed=revised(a,card.a) || revised(b,card.b);
    if(changed && card.passive && (!card.report || timingKey(a,b)!==timingKey(card.a,card.b)))
      card.reload=true;
    if(button && button!==card.button){
      button.setAttribute("aria-pressed","true");
      button.classList.toggle("listening",card.button.classList.contains("listening"));
      card.button=button;
    }
    card.a=a;
    card.b=b;
    if(changed && !card.reload)labels(card);
    return true;
  }
  function hideLive(){
    stop();
    liveRequest?.controller.abort();
    liveRequest=live=selected=null;
    $("t-lists").classList.remove("with-pair");
    rail().classList.add("hidden");
    rail().replaceChildren();
  }
  function state(s){
    if(!list || !s || viewPl!==list.id || tab!=="lists" || !detail)return;
    const n=s.now;
    const mixing=["mixing","mixing_paused"].includes(s.active_transition?.status);
    const key=JSON.stringify([s.instance,s.active,n?.eid,n?.url,n?.row_id,s.transition_rev,mixing,s.upcoming?.[0]?.url,s.upcoming?.[0]?.row_id,
      !!s.queue?.length,!!s.personal_queue?.some(t=>!t.deferred),s.crossfade_seconds,s.paused,
      s.active_transition?.key,s.active_transition?.ready,s.active_transition?.plan_revision,s.active_transition?.join,s.active_transition?.audition]);
    if(key===lastKey)return;
    if(!lastKey || s.crossfade_seconds!==selected?.secondsSetting)summary();
    lastKey=key;
    following=n?.kind==="playlist" && n.playlist_id===list.id ?
      list.tracks.findIndex(t=>sameRow(t,n)):-1;
    if(!list.smart_mix){
      // A regular album follows only the live player. It has no audition
      // controls and does not change order when Smart crossfade is on.
      const showLive=following>=0 && s.crossfade_seconds>0 && (mixing ||
        isNext({i:following,b:position(list,following+1)}));
      if(!showLive)return hideLive();
      $("t-lists").classList.add("with-pair");
      rail().classList.remove("hidden");
    }
    if(pinned)return;
    if(!mixing || live?.eid_in!==n?.eid || live?.rev!==s.transition_rev)live=null;
    if(live)return;
    if(selected?.eid && s.active_transition?.audition===false){
      selected.eid=null;
      selected.reload=true;
      selected.button?.classList.remove("listening");
    }
    if(selected?.eid && selected.eid===n?.eid && selected.i===following){
      selected.button.classList.toggle("listening",!s.paused);
      clock(n.elapsed||0);
      return;
    }
    // The engine advances to B at the first mixed sample. Keep showing
    // A → B until the actual overlap ends, even when the panel just opened.
    if(following<0 || !mixing || !s.transition_rev){
      liveRequest?.controller.abort();
      liveRequest=null;
      return show(Math.max(0,following));
    }
    const i=following===0?list.tracks.length-1:following-1;
    const a=list.tracks[i];
    const id=JSON.stringify([s.instance,n.eid,s.transition_rev,i,a.url,a.row_id]);
    // Pause and resume do not change the report. Keep a single local
    // read and never start a B → C preview behind the actual A → B.
    if(liveRequest?.id===id && !liveRequest.controller.signal.aborted)return;
    liveRequest?.controller.abort();
    show(i);
    const controller=new AbortController();
    liveRequest={id,controller};
    post("/api/cmd",{cmd:"transition_preview",instance:s.instance},false,controller.signal).then(data=>{
      if(controller.signal.aborted||pinned||!list)return;
      liveRequest=null;
      const r=data.preview;
      const current=data.ok && r?.eid_in===n.eid && r.rev===s.transition_rev && r.envelope?.length;
      const belongs=current && r.playlist_out===list.id && r.url_out===a.url && r.row_out===a.row_id;
      if(!belongs){
        if(!list.smart_mix)return hideLive();
        show(following);
        pending(selected,current ? L("Сейчас играет переход вне плейлиста","Playing a transition outside the playlist") :
          L("Схема пока недоступна","Graph unavailable"));
        return;
      }
      if((S.now?.elapsed||0)>=(r.intro||0)+r.seconds && !Studio.overlap(S.active_transition?.cursor,0,false))
        return show(following);
      live=r;
      show(i,true);
      clock(S.now?.elapsed||0);
    });
  }
  function clock(el,moving=false){
    if(!selected||pinned)return;
    if(!live){
      if(selected.i===following && selected.report?.join!=null){
        const r=selected.report;
        selected.move?.(Math.max(0,el-r.join+(r.before||0)));
      }
      return;
    }
    const sample=Studio.overlap(S.active_transition?.cursor,el,moving,selected.progress);
    if(sample){
      selected.progress=sample.progress;
      // Catch up on the envelope without advancing the elapsed readout.
      const before=live.before||0;
      selected.move?.(before+sample.t,before+sample.progress*live.seconds);
      return;
    }
    const t=el-(live.intro||0);
    if(t>=live.seconds || t<-.5){
      live=null;
      show(Math.max(0,following),true);
    }else selected.move?.((live.before||0)+Math.max(0,t));
  }
  function choose(i){
    if(!list)return;
    rail().classList.add("expanded");
    liveRequest?.controller.abort();
    live=null;
    show(i,true,true);
  }
  function show(i,force=false,play=false){
    const plan=S.active_transition;
    const waiting=!play && !live && following>=0 && !!S.transition_rev && ["mixing","mixing_paused"].includes(plan?.status);
    const activeKey=plan?.key && isNext({i,b:position(list,i+1)}) ?
      JSON.stringify([S.instance,S.now?.eid,plan.ready,plan.plan_revision||plan.key]):null;
    if(!force && selected?.i===i && !selected.reload && same(selected,i) && selected.next===isNext(selected) &&
      selected.waiting===waiting && selected.activeKey===activeKey && selected.secondsSetting===S.crossfade_seconds){
      if(activeKey)selected.updateJoin?.(plan.join);
      return;
    }
    stop();
    selected?.button?.setAttribute("aria-pressed","false");
    const a=position(list,i),b=position(list,i+1);
    const card=selected={a,b,i,left:selected?.left||trackLabel(),right:selected?.right||trackLabel(),
      activeKey,waiting,button:rows[i].pairButton,secondsSetting:S.crossfade_seconds};
    card.next=isNext(card);
    card.button?.setAttribute("aria-pressed","true");
    if(play){
      card.origin=S.now?.eid;
      pinned=card;
    }
    card.brief=h("small",{class:"cut"});
    const expand=button(L("Показать переход","Show transition"),()=>rail().classList.add("expanded"),
      "pair-expand",icon("wave"),h("span",{id:"pair-brief"},
        h("span",{class:"pair-names"},card.left.name,h("span",{text:"→"}),card.right.name),card.brief),icon("up"));
    expand.setAttribute("aria-describedby","pair-brief");
    const hide=button(L("Свернуть","Collapse"),()=>{
      rail().classList.remove("expanded");
    },"pair-hide",icon("down"));
    card.content=h("div",{class:"pair-content"});
    rail().replaceChildren(expand,h("div",{class:"pair-title"},
      h("h2",{text:L("Переход","Transition")}),
      live?h("span",{class:"pair-live",text:L("Сейчас","Live")}):null,hide),card.content);
    if(live){draw(card,live);return;}
    if(list.smart_mix ? !card.button : sameRecording(a,b)){
      pending(card,Studio.graphStatus({status:"no_overlap",reason:"repeat"}));
      return;
    }
    pending(card,activeKey&&!play?Studio.graphStatus(plan):L("Подготовка перехода…","Preparing transition…"));
    if(waiting)return;
    if(play)load(card,true);
    else if(activeKey){
      if(plan.ready)loadActive(card,plan);
    }else if(list.smart_mix){
      card.passive=true;
      refresh=setTimeout(()=>load(card,false),250);
    }
  }
  async function loadActive(card,plan){
    const controller=request=new AbortController();
    const instance=S.instance;
    const data=await Studio.readActive(instance,plan,controller.signal);
    if(controller.signal.aborted || selected!==card || S.instance!==instance || !isNext(card))return;
    const result=data?.transition, current=S.active_transition;
    if(current?.key!==plan.key){
      if(current?.ready)loadActive(card,current);
      return;
    }
    if(data?.ok && result?.key===plan.key && result.preview?.envelope?.length){
      draw(card,{...result.preview,join:current.join??result.join??result.preview.join},true);
      clock(S.now?.elapsed||0);
    }else{
      pending(card,L("Схема пока недоступна","Graph unavailable"));
      if(card.retry!==true){
        card.retry=true;
        refresh=setTimeout(()=>{
          const active=S?.active_transition;
          if(selected===card && active?.ready && isNext(card))loadActive(card,active);
        },1000);
      }
    }
  }
  const byline=(track,when)=>[when,track.artist].filter(Boolean).join(" · ");
  // Keep the decoded thumbnail and the chart when the library finishes
  // a title lookup or adds measurements for either side of the join.
  function trackLabel(){
    const name=h("span",{class:"cut"}),line=h("div",{class:"pair-track"}),note=h("small",{class:"cut"});
    let src,cover;
    return {name,line,note,set(track,bpm,when){
      if(!cover || src!==track.thumbnail){
        src=track.thumbnail;
        cover=art(src);
      }
      name.textContent=track.title;
      note.textContent=byline(track,when);
      line.replaceChildren(cover,h("div",{class:"col",title:track.title},h("b",{class:"cut",text:track.title}),note));
      const value=bpm || track.mix_bpm;
      if(value)line.append(h("span",{text:value+" BPM"}));
      if(track.mix_key)line.append(h("span",{class:"mix-key",text:track.mix_key}));
    }};
  }
  const joinAt=t=>t!=null?L("Сведение с ","Mix at ")+fmt(t):null;
  function labels(card){
    const {a,b,report:r}=card;
    const start=r && (r.join??(a.duration?a.duration-(r.outro||0)-r.seconds*(r.tempo_ratio||1):null));
    card.left.set(a,r?.bpm_out,joinAt(start));
    card.right.set(b,r?.bpm_in,r && L("Вход с ","Starts at ")+seconds(r.intro||0));
    if(!r)return;
    const bpm=r.bpm_in||b.mix_bpm;
    const beats=bpm?r.seconds*bpm/60:0;
    const bars=r.matched && beats>=3.9 && Math.abs(beats/4-Math.round(beats/4))<.075
      ? " · ≈ "+Math.round(beats/4)+L(" такт."," bars"):"";
    card.overlap.lastChild.textContent=seconds(r.seconds)+bars;
  }
  function pending(card,message,retry=false){
    card.brief.textContent=message;
    card.brief.classList.remove("ready");
    card.report=null;
    labels(card);
    card.content.replaceChildren(card.left.line,h("div",{class:"pair-wait",role:"status"},
      h("span",{text:message}),retry?button(L("Послушать","Listen"),()=>choose(card.i),
        "pair-listen",icon("play",true),L("Послушать","Listen")):null),card.right.line);
  }
  async function load(card,play,attempt=0){
    if(card!==selected)return;
    const controller=new AbortController();
    // Closing a panel may cancel its graph but must not stop playback.
    if(!play)request=controller;
    // A passive preview never promotes itself to a remote audition.
    const res=await post("/api/cmd",{cmd:play?"play_transition":"mix_preview",pid:list.id,instance:S.instance,index:card.i,
      from:card.a.url,to:card.b.url,from_row:card.a.row_id,to_row:card.b.row_id,auto:!play},false,controller.signal);
    if(controller.signal.aborted||selected!==card)return;
    if(res.cancelled && (!play || S.now?.eid===card.origin)){
      pinned=null;
      pending(card,L("Подготовка отменена","Preparation canceled"),play);
      return;
    }
    if(play && (res.cancelled || S.now?.eid!==card.origin && S.now?.eid!==res.eid)){
      pinned=lastKey=null;
      selected.reload=true;
      return state(S);
    }
    if(res.busy && attempt<5){
      refresh=setTimeout(()=>load(card,play,attempt+1),650);
      return;
    }
    if(play)pinned=null;
    if(!res.ok || !res.preview?.envelope?.length){
      pending(card,res.pending ? L("Переход появится при подготовке треков.","The transition will appear when the tracks are ready.") :
        res.error||L("Переход пока недоступен","Transition unavailable"),play);
      return;
    }
    if(play){
      card.eid=res.eid;
      card.button.classList.add("listening");
      lastKey=null;
    }
    draw(card,res.preview);
    if(play && S.now?.eid===card.eid)state(S);
  }
  function draw(card,r,active=false){
    card.report=r;
    if(card.i<list.tracks.length-1){
      const cut=(r.outro||0)+r.seconds*(r.tempo_ratio||1)+(r.intro||0);
      timings.set(timingKey(card.a,card.b),cut);
      summary();
    }
    const pre=r.before||0, duration=pre+r.seconds+(r.after||0);
    const canvas=h("canvas",{width:960,height:674,"aria-hidden":"true"});
    const cursor=h("span",{class:"pair-cursor"});
    const timeline=h("div",{class:"pair-chart"},canvas,cursor);
    const parts=Studio.processing(r,seconds);
    const x=plot(canvas,r,duration,parts.cue);
    const time=h("output",{text:fmt(0)});
    const move=card.move=(t,position=t)=>{
      cursor.style.left=Math.min(100,Math.max(0,100*x(position)))+"%";
      time.textContent=fmt(t)+" / "+fmt(duration);
    };
    move(0);
    const controls=h("div",{class:"pair-controls"});
    controls.append(time);
    const mixSource=r.mix_reference==="custom"?L("Spotify · вручную","Spotify · custom"):
      r.mix_reference==="auto"?L("Spotify · авто","Spotify · auto"):
      card.a.spotify_mix?.next?.to===card.b.spotify_mix?.id && card.a.spotify_mix?.next
        ? L("Luma · по записи","Luma · local audio") : null;
    const row=(name,value,cls)=>h("div",{class:"pair-setting "+(cls||"")},h("span",{text:name}),
      h("b",{text:value||L("Нет","None")}));
    card.overlap=row(L("Наложение","Overlap"));
    labels(card);
    // The device can refine the join without changing the saved envelope.
    if(active)card.updateJoin=join=>{
      if(!Number.isFinite(join) || join===r.join)return;
      r.join=join;
      const text=byline(card.a,joinAt(join));
      if(card.left.note.textContent!==text)card.left.note.textContent=text;
    };
    const status=r.provisional?L("По буферу","From buffer"):live?L("Текущий переход","Current transition"):
      active||card.eid?L("Схема готова","Graph ready"):L("Предпросмотр","Preview");
    card.brief.textContent=status+" · "+seconds(r.seconds);
    card.brief.classList.toggle("ready",!!(live||active||card.eid));
    const method=parts.dj||(!parts.curve && parts.style);
    const hint=live||card.eid?null:S.crossfade_seconds===0?L("Умное сведение выключено в настройках.","Smart crossfade is off in settings."):
      !pinned && following===card.i && !isNext(card)
        ?L("В очереди есть другие треки. Показана пара из плейлиста.","Other songs are queued. Showing playlist neighbors."):null;
    card.content.replaceChildren(
      card.left.line,timeline,card.right.line,
      controls,
      ...(r.provisional ? [h("small",{class:"pair-note",text:L("Предварительный расчёт по буферу","Estimated from buffered audio")})] : []),
      ...(parts.cue ? [row(L("Музыкальная точка","Musical cue"),parts.cue.label,"pair-cue")] : []),
      ...(method ? [row(L("Сведение","Blend"),method)] : []),
      ...(mixSource ? [row(L("Разметка","Timing"),mixSource)] : []),
      card.overlap,
      row(L("Громкость","Volume"),parts.curve||L("Плавный переход","Crossfade"),"pair-volume"),
      row(L("Эквалайзер","Equalizer"),parts.eq,"pair-eq"),
      row(L("Фильтр","Filter"),parts.filter && r.tone_match?parts.filter+L(" · по тембру"," · tone match"):parts.filter,"pair-filter"),
      row(L("Эффекты","Effects"),parts.effect),
      row(L("Луп","Loop"),parts.loop),
      row(L("Совпадение ритмов","Beat matching"),r.matched?L("Да","Yes"):L("Нет","No")),
      ...[parts.outro,parts.tail,parts.trim,parts.balance,hint].filter(Boolean).map(text=>h("small",{class:"pair-note",text})));
  }

  // Reserve the middle for the overlap. The shaded margins contain the
  // real lead-in and release, independently of the pre-roll duration.
  function plot(canvas,r,duration,cue){
    const before=r.before||0, after=r.after||0;
    const left=before ? .11 : 0, right=after ? .89 : 1;
    const x=t=>t<before ? left*t/before :
      t<=before+r.seconds || !after ? left+(right-left)*(t-before)/r.seconds :
      right+(1-right)*(t-before-r.seconds)/after;
    const g=canvas.getContext?.("2d");
    if(!g)return x;
    const w=canvas.width, h=canvas.height, env=r.envelope;
    g.fillStyle="#ffffff08";
    g.fillRect(w*left,0,w*(right-left),h);
    if(r.matched && r.bpm_in){
      const count=r.seconds*r.bpm_in/60;
      // Follow the measured beat after an intro cut, including a partial first bar.
      const anchor=r.center_swap ? r.pivot+r.bass_width/2 : 0;
      for(let j=Math.ceil(-anchor*count);j<=Math.min((1-anchor)*count,80);j++){
        const at=anchor+j/count;
        g.fillStyle=j===0 && r.center_swap?"#ffcc6566":j%4?"#ffffff09":"#ffffff18";
        g.fillRect(w*(left+(right-left)*at),0,j===0 && r.center_swap?3:2,h);
      }
    }
    const scale=env.reduce((v,row)=>Math.max(v,...row.slice(0,4)),1);
    for(let i=0;i<2;i++){
      const y=h*(i ? .76 : .24), amp=h*.194;
      const bands=r.waveform?.[i];
      const data=bands || (i?r.incoming:r.outgoing)||[];
      g.fillStyle="#ffffff26";
      g.fillRect(0,y,w,1);
      data.forEach((v,k)=>{
        const a=w*x(duration*k/data.length), b=w*x(duration*(k+1)/data.length);
        const [low,mid,high]=bands?v:[0,v*255,0];
        let energy=low+mid+high;
        for(const [color,power] of [["#756ed0",high],[i?"#468e9d":"#bc7358",mid],[i?"#a3ebe3":"#ffcca3",low]]){
          const size=amp*energy/255;
          if(size>.5){
            g.fillStyle=color;
            g.fillRect(a,y-size,Math.max(1,b-a+.4),2*size);
          }
          energy-=power;
        }
      });
      const line=(index,color)=>{
        g.beginPath();
        env.forEach((row,k)=>{
          // A dry filter and flat EQ are on the waveform axis. Show the
          // bass fraction independently from the fader on the blue line.
          let offset=1-2*row[i]/scale;
          if(index===2){
            const gain=row[i];
            const ratio=gain>1e-5 ? row[i+2]/gain : (r.center_swap?0:1);
            offset=1-Math.max(0,Math.min(1,ratio));
          }else if(index===4){
            const high=i ? ["high_in","high_both","high_in_low_out"] :
              ["high_out","high_both","low_in_high_out","soft_high_out","air_out"];
            offset=(high.includes(r.filter_mode)?-1:1)*row[i+4];
          }
          g.lineTo(w*(left+(right-left)*k/(env.length-1)),y+amp*offset);
        });
        g.lineWidth=7;g.strokeStyle="#14131f91";g.stroke();
        g.lineWidth=4;g.strokeStyle=color;g.stroke();
      };
      if(r.bass)line(2,"#ffcc65");
      line(0,"#65caff");
      if(env.some(row=>row[4+i]>0))line(4,"#e899ff");
    }
    g.fillStyle="#ffffff24";g.fillRect(0,h/2,w,2);
    Studio.drawCue(g,cue,w*left,w*(right-left),h);
    return x;
  }
  return {playlist,reuse,close,state,clock};
})();

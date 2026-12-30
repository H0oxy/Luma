"use strict";
// Extra controls share Luma's dock, keyboard handling and settings writer.
const Studio = (() => {
  // Positive values enable Smart crossfade in existing profiles.
  const SMART_ON = 5;
  const DEFAULT_SWITCH_MS = 5000, DEFAULT_MANUAL_MS = 1500;
  const L = (ru,en) => PanelI18n.lang==="en" ? en : ru;
  const label = name => ({social:tr("Чат и рулетка"),viewers:tr("Блокировки зрителей"),fade:tr("Переходы между треками"),duck:tr("Приглушение при речи")})[name];
  const api = (cmd,extra={}) => post("/api/cmd",{cmd,instance:S?.instance,...extra});
  const section = (...children) => h("div",{class:"tool-group"},children);
  const hint = message => h("p",{class:"tool-hint",text:message});
  const heading = title => h("h3",{class:"tool-h",text:title});
  const button = (text,onclick,cls="gbtn") => h("button",{class:cls,text,onclick,type:"button"});
  const field = (title,el) => h("label",{class:"tool-field"},h("span",{text:title}),el);
  const box = (value,title,changed) => {
    const input=h("input",{type:"checkbox",onchange:()=>changed(input.checked,input)});
    input.checked=!!value;
    return h("label",{class:"check tool-check"},input,h("span",{text:title}));
  };
  function pick(opts,value,changed) {
    const el=h("select",{class:"inp",onchange:()=>changed(el.value,el)});
    el.append(...opts.map(([key,title])=>h("option",{value:key,text:title})));
    el.value=String(value??"");
    return el;
  }
  function input(value,limit,changed,attrs={}) {
    const el=h("input",{class:"inp",type:"text",maxlength:limit,autocomplete:"off",...attrs,oninput:()=>changed(el.value)});
    el.value=String(value ?? "");
    return el;
  }
  let prefs={}, sheetRequest=0, mixKey="", studioLang="", air=false, airKey="", airRequest=0, choiceId=null;
  const active = name=>sheet.open && sheet.dataset.view===name;
  function settings(s){
    prefs={...s};
    badges();
  }
  function badges(){
    const simple=prefs.switch_fade_ms??DEFAULT_SWITCH_MS;
    text("fade-badge",prefs.crossfade_seconds ? tr("Авто"):
      simple ? (simple/1000).toLocaleString(PanelI18n.lang)+L(" с"," s"):tr("Выкл."));
    text("duck-badge",prefs.ducking ? "−"+(prefs.ducking_reduction??12)+L(" дБ"," dB"):tr("Выкл."));
  }
  function change(key,value,el,delay=0){
    el.id="s-"+key;
    prefs[key]=value;
    queueEdit(el,key,value,delay);
    badges();
  }
  function slider(title,key,min,max,defaultValue,suffix,redraw,step=1){
    const value=prefs[key]??defaultValue;
    const format=v=>(step===100?(v/1000).toLocaleString(PanelI18n.lang):v)+suffix;
    const out=h("b",{text:format(value)});
    const range=h("input",{type:"range",min,max,step,"aria-label":title});
    range.value=value;
    const fill=()=>range.style.setProperty("--p",(Number(range.value)-min)/(max-min)*100+"%");
    fill();
    range.oninput=()=>{
      fill();
      out.textContent=format(range.value);
      change(key,Number(range.value),range,240);
      redraw?.();
    };
    return h("label",{class:"tool-range"},h("span",{text:title}),out,range);
  }
  function duckLabel(status){
    const ru={off:"Микрофон выключен",connecting:"Подключаю микрофон…",listening:"Слушаю микрофон",speaking:"Музыка приглушена",unavailable:"Нет доступа к микрофону"};
    const en={off:"Microphone off",connecting:"Connecting…",listening:"Listening",speaking:"Music ducked",unavailable:"Microphone unavailable"};
    const el=$("mic-live");
    if (el) {el.textContent=L(ru,en)[status]||"";el.dataset.mode=status||"";}
  }
  function duckTools(host){
    const devices=[...(prefs.input_devices||[])];
    if (prefs.ducking_device && !devices.includes(prefs.ducking_device)) devices.unshift(prefs.ducking_device);
    const enable=box(prefs.ducking,L("Приглушать, когда я говорю","Lower music while I speak"),(v,e)=>change("ducking",v,e));
    const select=pick([["",L("Системный микрофон","Default microphone")],...devices.map(d=>[d,d])],prefs.ducking_device,(v,e)=>change("ducking_device",v,e));
    host.replaceChildren(section(enable,h("div",{id:"mic-live",role:"status"}),select),
      section(slider(L("Порог речи","Speech threshold"),"ducking_threshold",-60,-10,-36,L(" дБ"," dB")),
        slider(L("Приглушить на","Reduce by"),"ducking_reduction",3,30,12,L(" дБ"," dB")),
        box(prefs.ducking_monitor,L("Также в наушниках","Also in headphones"),(v,e)=>change("ducking_monitor",v,e))),
      heading(L("Паузы в разговоре","Pauses in speech")),
      section(slider(L("Ждать тишины","Wait for silence"),"ducking_hold_ms",200,4000,1200,L(" с"," s"),null,100),
        slider(L("Вернуть громкость за","Fade music back in over"),"ducking_release_ms",100,3000,900,L(" с"," s"),null,100)),
      hint(L("В коротких паузах музыка остаётся тихой. Если вы продолжите говорить, отсчёт начнётся заново.","Music stays low during short pauses. Speaking again restarts the timer.")),
      hint(L("При одном выходе громкость меняется для всех. Luma измеряет уровень микрофона локально и не сохраняет голос.","A shared output affects everyone. Luma measures the microphone level locally without recording your voice.")));
    duckLabel(S?.ducking_status || prefs.ducking_status);
  }
  function musicalCue(report){
    if(!Number.isFinite(report?.cue_at)||!Number.isFinite(report.intro)||
      !Number.isFinite(report.seconds)||report.seconds<=0)return null;
    const t=(report.cue_at-report.intro)/report.seconds;
    if(t<0||t>1||report.intro<0)return null;
    const cueKind=report.entry_section==="drop"?L("\u0414\u0440\u043e\u043f / \u0432\u0441\u0442\u0443\u043f\u043b\u0435\u043d\u0438\u0435 \u0431\u0430\u0441\u0430","Drop / bass entrance"):
      report.entry_section==="lead_cue"?L("\u0412\u0435\u0440\u043e\u044f\u0442\u043d\u044b\u0439 \u0432\u0445\u043e\u0434 \u0432\u043e\u043a\u0430\u043b\u0430","Likely vocal entrance"):
      L("\u041d\u043e\u0432\u0430\u044f \u043c\u0443\u0437\u044b\u043a\u0430\u043b\u044c\u043d\u0430\u044f \u0444\u0440\u0430\u0437\u0430","Musical phrase");
    const timestamp=v=>{const t=Math.round(v*10);return Math.floor(t/600)+":"+((t%600)/10).toFixed(1).padStart(4,"0");};
    return {progress:t,start:timestamp(report.intro),label:cueKind+" · "+timestamp(report.cue_at)};
  }
  function drawCue(ctx,cue,left,width,height){
    if(!cue)return;
    const x=left+cue.progress*width;
    ctx.fillStyle="#d8ffbc";
    for(let y=8;y<height-8;y+=16)ctx.fillRect(x-1,y,2,9);
  }
  function plot(canvas,report,envelope,bass,cue) {
    const ctx=canvas.getContext?.("2d");
    if(!ctx)return;
    const w=canvas.width, height=canvas.height, W=w*.78, left=w*.11;
    const scale=envelope.reduce((max,row)=>Math.max(max,...row.slice(0,4),...row.slice(6)),1);
    const bands=envelope.every(row=>row.length===10);
    ctx.clearRect(0,0,w,height);
    ctx.fillStyle="#ffffff06";ctx.fillRect(left,0,W,height);
    for(let i=0;i<2;i++){
      const y=height*(i?.736:.264), a=report?.[i?"incoming":"outgoing"];
      ctx.fillStyle="#ffffff27";ctx.fillRect(0,y,w,1);
      if (a?.length) {
        // The analyzer already scaled both waveforms to their shared peak.
        for(let n=0;n<a.length;n++){
          const level=Math.min(1,a[n])*height*.115;
          ctx.fillStyle=i?"#91e5c992":"#ffb16d95";
          ctx.fillRect(left+n*W/a.length,y-level,W/a.length-2,Math.max(1,level*2));
        }
      }
      function line(color,channel) {
        ctx.beginPath();
        for(let j=0;j<envelope.length;j++){
          const t=j/(envelope.length-1), v=envelope[j][channel+i]/(channel===4?1:scale);
          ctx.lineTo(left+t*W,y+height*(.18-.36*v));
        }
        ctx.strokeStyle=color;ctx.lineWidth=4;ctx.stroke();
      }
      if(bands){line("#9ee3c0",6);line("#bcabfa",8);}
      if(bass)line("#f6c650",2);
      line("#7bcbff",0);
      if(envelope.some(row=>row[4+i]>0)){
        ctx.setLineDash([12,8]);
        line("#ff9ee3",4);
        ctx.setLineDash([]);
      }
    }
    drawCue(ctx,cue,left,W,height);
  }
  let fadeKey="", fadeNodes=[];
  const transitionKey=s=>JSON.stringify([s?.instance,s?.transition_rev??s?.now?.eid]);
  async function refreshFade(host){
    const seq=++sheetRequest;
    fadeKey=transitionKey(S);
    const data=await api("transition_preview");
    if(seq!==sheetRequest||!active("fade"))return;
    // Keep the focused slider and any edits in place when a mix arrives.
    for(const node of fadeNodes)node.remove();
    fadeNodes=data.ok?transitionNodes(data.preview):[hint(data.error)];
    host.append(...fadeNodes);
  }
  function fadeTools(host) {
    const ms=prefs.switch_fade_ms??DEFAULT_SWITCH_MS;
    const smart=!!prefs.crossfade_seconds;
    const simple=box(ms>0,L("Плавная автосмена","Smooth automatic transitions"),(v,el)=>{
      change("switch_fade_ms",v?DEFAULT_SWITCH_MS:0,el);fadeTools(host);
    });
    const toggle=box(smart,tr("Умный кроссфейд"),(v,el)=>{
      change("crossfade_seconds",v?SMART_ON:0,el);fadeTools(host);
    });
    host.replaceChildren(
      section(simple,smart?hint(L("При умном кроссфейде это резерв: два перехода не накладываются.","With Smart crossfade this is a fallback; the two transitions never stack.")):null,
        ms?slider(L("Длительность","Duration"),"switch_fade_ms",100,5000,DEFAULT_SWITCH_MS,L(" с"," s"),null,100):null),
      section(
        box(prefs.switch_fade_manual!==false,L("Плавно при ручной смене трека","Smooth manual track changes"),
          (v,el)=>{change("switch_fade_manual",v,el);fadeTools(host);}),
        prefs.switch_fade_manual!==false?slider(L("Длительность ручного перехода","Manual transition duration"),"switch_fade_manual_ms",100,3000,DEFAULT_MANUAL_MS,L(" с"," s"),null,100):null,
        box(prefs.crossfade_gapless!==false,L("Без пауз — обрезать тихие края","Gapless — trim quiet track edges"),
          (v,el)=>change("crossfade_gapless",v,el))),
      section(toggle,hint(smart
        ? L("В любых очередях Luma выбирает длительность, выравнивает громкость и ритм. Быстрая смена использует готовый звук, если полное сведение недоступно.",
            "Luma chooses timing, levels and beat alignment across queues. Immediate changes use buffered audio if a full mix is unavailable.")
        : L("Включите, чтобы Luma подбирала переход между треками в любой очереди.",
            "Enable automatic mixing for tracks from any queue.")),button(L("Показать текущую схему","Show upcoming graph"),openCurrentGraph,"tint")),...fadeNodes);
  }
  function processing(report,time){
    const pick=(key,values)=>Object.hasOwn(values,key)?values[key]:null;
    const curve=pick(report.volume_mode,{
      drums:L("плавная смена по ударам барабана","drum-aligned crossfade"),
      phrase:L("длинное сведение по ритму","extended beat blend"),
      lead:L("место для вокала","room for the vocal"),
      carry:L("первый трек поддерживает тихое вступление","outgoing track under a quiet intro"),
      adaptive:L("громкость по уровню треков","level-matched blend"),
      slow:L("медленное затухание","slow crossfade"),
      smooth:L("плавное сведение","smooth crossfade"),
      spectral:L("\u0421\u0432\u0435\u0434\u0435\u043d\u0438\u0435 \u0447\u0430\u0441\u0442\u043e\u0442\u0430\u043c\u0438","spectral blend"),
      overlap:L("перекрытие","overlap"),
      rise_fall:L("нарастание и затухание","rise and fade"),
      quick_in:L("быстрый вход с затуханием","quick entrance and fade"),
      quick_out:L("нарастание с коротким выходом","rise and short exit"),
      middle:L("быстрая смена в середине","quick switch at midpoint"),
      build:L("нарастание и быстрый выход","build and quick exit")
    });
    const eq=pick(report.eq_mode,{
      early:L("смена баса в начале","early bass swap"),
      middle:L("смена баса в середине","midpoint bass swap"),
      late:L("смена баса ближе к концу","late bass swap"),
      lead:L("смена баса до вокала","bass swap before the vocal"),
      three_band:L("трёхполосное затухание","three-band fade"),
      quick_cut:L("быстрый срез баса","quick bass cut"),
      smooth_cut:L("плавный срез баса","smooth bass cut"),
      bass_in:L("нарастание баса","bass fade-in"),
      bass_out:L("затухание баса","bass fade-out")
    });
    const filter=pick(report.filter_mode,{
      low_in:L("НЧ-фильтр на входе","low-pass entrance"),
      low_out:L("НЧ-фильтр на выходе","low-pass exit"),
      low_both:L("НЧ-фильтры","low-pass filters"),
      low_in_high_out:L("НЧ-фильтр на входе, ВЧ на выходе","low-pass entrance, high-pass exit"),
      high_in:L("ВЧ-фильтр на входе","high-pass entrance"),
      high_out:L("ВЧ-фильтр на выходе","high-pass exit"),
      high_both:L("ВЧ-фильтры","high-pass filters"),
      high_in_low_out:L("ВЧ-фильтр на входе, НЧ на выходе","high-pass entrance, low-pass exit"),
      soft_high_out:L("мягкий ВЧ-фильтр на выходе","gentle high-pass exit"),
      air_out:L("затухание верхних частот","treble tail")
    });
    const fx=/^(reverb|delay|echo)(?:_(half|three_quarter|one))?_(mid|cut|fade)$/.exec(report.effect);
    let effect="";
    if(fx){
      effect=({reverb:L("реверберация","reverb"),delay:L("дилей","delay"),echo:L("эхо","echo")})[fx[1]]+
        ({half:" ½",three_quarter:" ¾",one:" 1"}[fx[2]]||"")+
        ({mid:L(" до середины"," to midpoint"),cut:L(" с быстрым выходом"," with quick exit"),fade:L(" с затуханием"," with fade")})[fx[3]];
    }
    const beats=report.loop_beats;
    const loop=[1,2,4,8,16].includes(beats)
      ? L("луп на "+beats+(beats===1?" долю":beats<5?" доли":" долей"),beats+"-beat loop"):"";
    const tail=report.tail_seconds>0&&report.vocal_after>0
      ? L("тихий хвост после входа вокала ","soft tail after vocal entry ")+time(report.tail_seconds):"";
    const trim=Number.isFinite(report.contour_db)&&report.contour_db>0
      ? L("коррекция обоих треков до ","combined gain adjustment up to ")+
        report.contour_db.toLocaleString(PanelI18n.lang,{maximumFractionDigits:1})+L(" дБ"," dB"):"";
    const balance=Number.isFinite(report.balance_db)&&report.balance_db>0
      ? L("раздельная коррекция до ","individual gain adjustment up to ")+
        report.balance_db.toLocaleString(PanelI18n.lang,{maximumFractionDigits:1})+L(" дБ"," dB"):"";
    const style=pick(report.style,{
      plain:L("плавная автосмена","smooth automatic transition"),
      smooth:L("плавное сведение","smooth blend"),
      release:L("ранний вход на затухании","early entrance over a fading outro"),
      swell:L("мягкий вход на нарастании","gradual entrance over a rising intro"),
      build:L("нарастание и выход через НЧ-фильтр","build and low-pass exit"),
      overlap:L("перекрытие с НЧ-фильтром на входе и ВЧ-фильтром на выходе","low-pass entrance and high-pass exit"),
      lead:L("затухание до вокала","fade before the vocal"),
      drums:L("сведение по ударам барабана","drum-aligned blend"),
      phrase:L("длинное сведение по ритму","extended beat blend"),
      highpass:L("перекрытие с ВЧ-фильтрами","high-pass overlap"),
      lowpass:L("перекрытие с НЧ-фильтрами","low-pass overlap")
    });
    const dj=report.dj_strategy==="phrase"?L("\u0444\u0440\u0430\u0437\u043e\u0432\u043e\u0435 \u0441\u0432\u0435\u0434\u0435\u043d\u0438\u0435","phrase-aware mix"):
      report.dj_strategy==="relay"?L("\u043f\u0435\u0440\u0435\u0434\u0430\u0447\u0430 \u0440\u0438\u0442\u043c\u0430","rhythm handoff"):
      report.dj_strategy==="harmonic"?L("\u0443\u043c\u0435\u043d\u044c\u0448\u0435\u043d\u0438\u0435 \u043a\u043e\u043d\u0444\u043b\u0438\u043a\u0442\u0430 \u043c\u0435\u043b\u043e\u0434\u0438\u0439","reduced melodic clash"):"";
    const outro=!Number.isFinite(report.outro)?"":report.rhythmic_exit?L("выход по ритму до затухания, конец −","beat exit before fade, outro −")+time(report.outro):
      report.outro>=.05?L("конец −","outro −")+time(report.outro):"";
    return {curve,tail,eq,filter,effect,loop,trim,balance,style,dj,outro,cue:musicalCue(report)};
  }
  function transitionNodes(report, kind="last"){
    const samples=report?.envelope;
    const recorded=Array.isArray(samples)&&samples.length>1&&samples.every(row=>
      Array.isArray(row)&&row.length>=6&&row.every(Number.isFinite)) ? samples : null;
    if(!recorded){
      return [hint(kind==="last"?L("После первого сведения здесь появится график перехода.","A graph will appear here after the first mix."):L("Схема этой пары пока недоступна.","This pair has no graph yet."))];
    }
    const canvas=h("canvas",{class:"mix-plot",width:800,height:448,role:"img"});
    const filter=recorded.some(row=>row[4]>0||row[5]>0);
    const filterName=report.filter_curve==="cutoff"?L("\u0427\u0430\u0441\u0442\u043e\u0442\u0430 \u0441\u0440\u0435\u0437\u0430","Cutoff position"):L("Сила фильтра","Filter strength");
    const bands=recorded.every(row=>row.length===10);
    const ratio=report?.tempo_ratio;
    const tempo=Number.isFinite(ratio)&&ratio>0&&Math.abs(ratio-1)>=.0005
      ? L("темп на выходе ","outgoing tempo ")+(ratio-1).toLocaleString(PanelI18n.lang,
        {style:"percent",maximumFractionDigits:1,signDisplay:"exceptZero"}) : "";
    const bass=report.bass===true;
    const time=v=>Number(v).toLocaleString(PanelI18n.lang,{maximumFractionDigits:1})+L(" с"," s");
    const plan=processing(report,time),cue=plan.cue;
    plot(canvas,report,recorded,bass,cue);
    const legend=L("Голубая линия — громкость","Blue shows volume")+
      (bass?L(", жёлтая — бас",", yellow shows bass"):"")+
      (bands?L(", \u043c\u044f\u0442\u043d\u0430\u044f - \u0441\u0435\u0440\u0435\u0434\u0438\u043d\u0430, \u0441\u0438\u0440\u0435\u043d\u0435\u0432\u0430\u044f - \u0432\u0435\u0440\u0445\u0438",", mint shows mids, lilac shows highs"):"")+
      (filter?L(", пунктир — ",", dashes show ")+filterName.toLowerCase():"")+".";
    canvas.setAttribute("aria-label",legend+(cue
      ? L(" \u0421\u0432\u0435\u0442\u043b\u043e-\u0437\u0435\u043b\u0451\u043d\u044b\u0439 \u043f\u0443\u043d\u043a\u0442\u0438\u0440 \u2014 \u043c\u0443\u0437\u044b\u043a\u0430\u043b\u044c\u043d\u0430\u044f \u0442\u043e\u0447\u043a\u0430."," Light green dashes mark the musical cue."):""));
    const level=Number.isFinite(report.level_db)&&report.recovery_seconds>0
      ? L("вход ","entrance ")+report.level_db.toLocaleString(PanelI18n.lang,
        {maximumFractionDigits:1,signDisplay:"exceptZero"})+L(" дБ · возврат за "," dB · restored over ")+time(report.recovery_seconds) : "";
    const heading=kind==="mixing"?L("\u0421\u0432\u0435\u0434\u0435\u043d\u0438\u0435 \u0438\u0434\u0451\u0442","Mixing now"):
      kind==="mixing_paused"?L("\u0421\u0432\u0435\u0434\u0435\u043d\u0438\u0435 \u043d\u0430 \u043f\u0430\u0443\u0437\u0435","Mix paused"):
      kind==="paused"?L("\u041f\u043b\u0430\u043d \u043d\u0430 \u043f\u0430\u0443\u0437\u0435","Plan on pause"):
      kind==="live"?L("Подтверждённый план","Confirmed plan"):
      kind==="prepared"?L("Предварительный план","Preliminary plan"):L("Последний переход","Last transition");
    // Keep the legend in sync with the lines actually drawn on the canvas.
    const swatch=(name,color)=>h("span",{class:"mix-legend-item"},
      h("i",{class:"mix-swatch "+color,"aria-hidden":"true"}),h("span",{text:name}));
    const legendNodes=h("div",{class:"mix-legend"},
      swatch(L("Громкость","Volume"),"volume"),
      bass?swatch(L("Бас","Bass"),"bass"):null,
      bands?swatch(L("Середина","Mids"),"mids"):null,
      bands?swatch(L("Верхи","Highs"),"highs"):null,
      filter?swatch(filterName,"filter"):null,
      cue!==null?swatch(L("\u041c\u0443\u0437\u044b\u043a\u0430\u043b\u044c\u043d\u0430\u044f \u0442\u043e\u0447\u043a\u0430","Musical cue"),"cue"):null);
    const row=(name,values,tone="")=>{
      const items=values.filter(Boolean);
      return items.length?h("div",{class:"mix-report-group "+tone},h("span",{class:"mix-report-label",text:name}),
        h("div",{class:"mix-report-items"},...items.map(value=>h("span",{class:"mix-report-item",text:value})))):null;
    };
    const reportNodes=h("div",{class:"mix-report"},
      legendNodes,
      h("div",{class:"mix-report-status "+kind},
        h("span",{class:"mix-status-label",text:heading}),
        h("b",{class:"mix-report-duration",text:time(report.seconds)})),
      cue!==null?row(L("\u0412\u0445\u043e\u0434 \u0432 \u0442\u0440\u0435\u043a","Musical entry"),[
        L("\u0421\u0442\u0430\u0440\u0442 ","Start ")+cue.start,
        cue.label,
        report.cue_quiet_entry===true?L("\u0412\u0445\u043e\u0434 \u0432 \u043d\u0430\u0441\u044b\u0449\u0435\u043d\u043d\u0443\u044e \u0447\u0430\u0441\u0442\u044c","Fuller musical section"):""],"highlights"):null,
      row(L("Сведение","Blend"),[plan.dj,plan.curve||plan.style,plan.tail,plan.eq,plan.filter,plan.effect,plan.loop]),
      row(L("Особенности","Highlights"),[
        report.spectral_mix==="bass"?L("глубокое разделение баса","deeper bass isolation"):"",
        report.foreground_release===true?L("Мягкий уход середины","Soft foreground release"):"",
        report.bass_focus===true?L("чёткая смена баса","defined bass handoff"):"",
        report.filter_curve==="cutoff"?L("\u041f\u0440\u043e\u0445\u043e\u0434 \u0447\u0430\u0441\u0442\u043e\u0442\u044b \u0441\u0440\u0435\u0437\u0430","Cutoff sweep"):"",
        report.matched?L("ритм совпал","beats aligned"):""],"highlights"),
      row(L("Коррекция","Adjustments"),[plan.trim,plan.balance,tempo,level]),
      row(L("Границы","Track edges"),[
        plan.outro,
        cue!==null?"":report.musical_entry?L("вход по ритму с ","rhythmic entry at ")+time(report.intro):
          report.intro>=.05?L("начало −","intro −")+time(report.intro):""]));
    const song=(name,bpm)=>h("div",{class:"mix-caption"},h("span",{class:"cut",text:name,title:name}),bpm?h("b",{text:bpm+" BPM"}):null);
    let picture=canvas;
    if(kind!=="last"){
      const line=h("span",{class:"active-mix-playhead","aria-hidden":"true"});
      const timeLabel=h("span",{class:"active-mix-time","aria-hidden":"true"});
      picture=h("div",{class:"active-mix-chart"},canvas,line,timeLabel);
      graphCursor={line,timeLabel,revision:S?.active_transition?.plan_revision,progress:0,lastTime:""};
    }
    return [song(report.title_out || L("Конец трека","Outgoing"),report.bpm_out),picture,
      song(report.title_in || L("Следующий трек","Incoming"),report.bpm_in),reportNodes];
  }

  // Only the active card asks for a full report. Track changes replace the
  // old graph immediately; a response for an old pair can never repaint it.
  let graphOpen=false,graphKey="",graphRequest=0,graphReportKey="",graphReport=null,graphCursor=null,graphRead=null;
  // The mixer advances the envelope during its first 250 ms. Both
  // views follow this clock even when the incoming song starts deep.
  function overlap(mix,el,moving,previous=0){
    if(!Number.isFinite(mix?.elapsed)||!Number.isFinite(mix.span)||!Number.isFinite(mix.advance)||
      mix.span<=mix.advance||mix.advance<0)return null;
    const delta=moving?Math.min(1,Math.max(0,el-(S.now?.elapsed||0))):0;
    const t=Math.max(0,Math.min(mix.span-mix.advance,mix.elapsed+delta));
    const caught=Math.min(1,t/.25)*mix.advance;
    let progress=Math.min(1,(t+caught)/mix.span);
    if(moving&&progress<previous&&previous-progress<.08)progress=previous;
    return {t,progress};
  }
  // Called by the player's existing display-rate frame loop. Only the
  // compositor moves the overlay; the waveforms and curves stay static.
  function clock(el,moving){
    const c=graphCursor,s=S?.active_transition;
    if(!graphOpen||tab!=="now"||!c||!s?.ready||c.revision!==s.plan_revision)return;
    const mix=s.cursor;
    let progress=0,label="",labelKey="";
    const sample=overlap(mix,el,moving,c.progress);
    const mixing=!!sample;
    const seconds=v=>v.toLocaleString(PanelI18n.lang,{minimumFractionDigits:1,maximumFractionDigits:1})+L(" \u0441"," s");
    if(mixing){
      const {t}=sample;
      progress=sample.progress;
      const tenth=Math.floor(t*10);labelKey="m:"+tenth+":"+mix.span+":"+mix.advance;
      if(labelKey!==c.lastTime)label=seconds(tenth/10)+" / "+seconds(mix.span-mix.advance);
    }else if(Number.isFinite(s.join)){
      const remaining=Math.max(0,s.join-el);
      const tenth=remaining>=60?Math.ceil(remaining)*10:Math.ceil(remaining*10);labelKey="w:"+tenth;
      if(labelKey!==c.lastTime)label=remaining>.05?L("\u0414\u043e \u0441\u0432\u0435\u0434\u0435\u043d\u0438\u044f ","Mix in ")+(tenth>=600?fmt(tenth/10):seconds(tenth/10)):L("\u041d\u0430\u0447\u0430\u043b\u043e \u0441\u0432\u0435\u0434\u0435\u043d\u0438\u044f","Mix start");
    }else {labelKey="before";label=L("\u0414\u043e \u043d\u0430\u0447\u0430\u043b\u0430 \u0441\u0432\u0435\u0434\u0435\u043d\u0438\u044f","Before the mix");}
    const transform="translate3d("+(78*progress).toFixed(4)+"%,0,0)";
    if(c.line.style.transform!==transform)c.line.style.transform=transform;
    if(c.mixing!==mixing){c.mixing=mixing;c.line.classList.toggle("waiting",!mixing);}
    if(c.lastTime!==labelKey){c.lastTime=labelKey;c.timeLabel.textContent=label;}
    c.progress=progress;
  }
  function openCurrentGraph(){
    graphOpen=true;graphChrome();go("now");return currentGraph(S);
  }
  function graphChrome(){
    const toggle=$("mix-graph-toggle");
    const title=graphOpen?L("Громкость","Volume"):L("Схема кроссфейда","Crossfade graph");
    toggle.title=title;toggle.setAttribute("aria-label",title);
    toggle.setAttribute("aria-pressed",String(graphOpen));
    text("mixer-title",graphOpen?L("Кроссфейд","Crossfade"):L("Громкость","Volume"));
    $("mixpanel").classList.toggle("hidden",graphOpen);
    $("active-transition-panel").classList.toggle("hidden",!graphOpen);
  }
  function crossfadeSwitch(){
    const input=h("input",{id:"mix-enable",type:"checkbox",role:"switch","aria-label":tr("Умный кроссфейд")});
    input.onchange=async()=>{
      // Only a new player snapshot can replace the disabled view with a plan.
      input.checked=false;
      if(input.getAttribute("aria-disabled")==="true" || S?.crossfade_seconds!==0)return;
      input.setAttribute("aria-disabled","true");
      try{await queueEdit(input,"crossfade_seconds",SMART_ON,0);}
      finally{input.removeAttribute("aria-disabled");}
    };
    return h("label",{class:"check current-mix-enable"},
      h("span",{text:L("Кроссфейд выключен","Crossfade is off")}),input);
  }
  function graphStatus(state){
    const labels={
      idle:L("Нет трека","Nothing playing"),
      no_next:L("Нет следующего трека","No next track"),
      disabled:L("Автопереходы выключены","Automatic transitions are off"),
      switching:L("Готовится переключение","Preparing the switch"),
      no_overlap:state?.reason==="repeat"?L("Повтор трека без сведения","Repeat without overlap"):
        state?.reason==="protected"?L("Смена без перекрытия","Switch without overlap"):
        L("Недостаточно аудио для сведения","Not enough audio for an overlap"),
      mixing:L("\u0417\u0430\u0433\u0440\u0443\u0436\u0430\u0435\u043c \u0442\u0435\u043a\u0443\u0449\u0435\u0435 \u0441\u0432\u0435\u0434\u0435\u043d\u0438\u0435\u2026","Loading the current mix…"),
      mixing_paused:L("\u0421\u0432\u0435\u0434\u0435\u043d\u0438\u0435 \u043d\u0430 \u043f\u0430\u0443\u0437\u0435","Mix paused"),
      paused_pending:L("\u041f\u0430\u0443\u0437\u0430 \u00b7 \u0440\u0430\u0441\u0447\u0451\u0442 \u043f\u0440\u043e\u0434\u043e\u043b\u0436\u0438\u0442\u0441\u044f \u043f\u0440\u0438 \u0432\u043e\u0441\u043f\u0440\u043e\u0438\u0437\u0432\u0435\u0434\u0435\u043d\u0438\u0438","Paused · analysis resumes with playback"),
      paused:L("\u0417\u0430\u0433\u0440\u0443\u0436\u0430\u0435\u043c \u0441\u0445\u0435\u043c\u0443\u2026","Loading graph…"),
      awaiting_live:state?.reason==="source"?L("Не удалось загрузить аудио заранее · расчёт при переходе","Audio preload failed · calculation at transition"):
        L("Предварительный план недоступен · расчёт при переходе","Preview unavailable · calculation at transition"),
      pending:state?.reason==="files"?L("Ожидаем загрузку аудио…","Waiting for audio files"):
        state?.reason==="gain"?L("Измеряем громкость треков…","Measuring track loudness"):
        L("Ожидаем расчёт сведения…","Waiting for the transition plan"),
      prepared:L("Загружаем схему…","Loading graph…"),
      live:L("Загружаем схему…","Loading graph…")
    };
    return labels[state?.status]||labels.idle;
  }
  function graphPlaceholder(state,message,off=false){
    const song=title=>title?h("div",{class:"mix-caption"},h("span",{class:"cut",text:title,title})):null;
    const content=off ? crossfadeSwitch() :
      [icon("transition"),h("span",{text:message||graphStatus(state)})];
    return [song(state?.title_out),h("div",{class:"current-mix-placeholder",role:off?null:"status"},content),
      song(state?.title_in)].filter(Boolean);
  }
  // Pause, seek and tab changes can preserve the same measured transition.
  // Cache only the immutable preview. The cursor and join belong to the live state.
  function reportId(instance,plan){
    return plan?.ready && plan.plan_revision ?
      JSON.stringify([instance,plan.plan_revision,plan.title_out,plan.title_in]):"";
  }
  async function readActive(instance,plan,signal){
    const id=reportId(instance,plan);
    if(id && id===graphReportKey && graphReport)
      return {ok:true,transition:{...plan,preview:graphReport}};
    const key=plan.key;
    if(graphRead?.instance===instance && graphRead.key===key && !graphRead.controller.signal.aborted)
      return graphRead.reply;
    graphRead?.controller.abort();
    const controller=new AbortController();
    // Closing a list on the way to Now Playing transfers the same local
    // read. Losing its actual successor still cancels it immediately.
    const stop=()=>{
      if(tab!=="now" || S?.instance!==instance || S?.active_transition?.key!==key)controller.abort();
    };
    signal?.addEventListener("abort",stop,{once:true});
    const reply=post("/api/cmd",{cmd:"active_transition",instance,key},false,controller.signal);
    const request=graphRead={instance,key,controller,reply};
    // This local read can outlive either tab. Bound the shared request
    // even if its first subscriber handed it off and has already closed.
    const expiry=setTimeout(()=>controller.abort(),5000);
    const data=await reply;
    clearTimeout(expiry);
    signal?.removeEventListener("abort",stop);
    if(graphRead===request){
      graphRead=null;
      const result=data?.transition;
      if(id && !controller.signal.aborted && data?.ok && result?.key===key && result.preview?.envelope?.length &&
          S?.instance===instance && S.crossfade_seconds!==0 && reportId(instance,S.active_transition)===id){
        graphReportKey=id;
        graphReport=result.preview;
      }
    }
    return data;
  }
  async function currentGraph(s){
    const host=$("active-transition-panel");
    if(graphRead && (s?.crossfade_seconds===0 || s?.instance!==graphRead.instance || s?.active_transition?.key!==graphRead.key)){
      graphRead.controller.abort();
      graphRead=null;
    }
    if(s?.crossfade_seconds===0){graphReportKey="";graphReport=null;}
    if(!graphOpen||tab!=="now"){
      if(graphKey){graphKey="";graphCursor=null;++graphRequest;host.replaceChildren();}
      return;
    }
    const state=s?.active_transition;
    const off=s?.crossfade_seconds===0;
    const key=JSON.stringify([s?.instance,off,off?[state?.title_out,state?.title_in]:state?.key,PanelI18n.lang]);
    if(key===graphKey)return;
    graphKey=key;
    const seq=++graphRequest;
    // A confirmed plan becomes preliminary while its exact PCM is
    // reopened after seeking. The underlying report is still identical.
    const reportKey=!off && reportId(s?.instance,state);
    if(reportKey&&reportKey===graphReportKey&&graphReport){
      host.replaceChildren(...transitionNodes(graphReport,state.status));
      clock(s.now?.elapsed||0,false);
      return;
    }
    graphCursor=null;
    const focused=document.activeElement?.id==="mix-enable";
    host.replaceChildren(...graphPlaceholder(state,null,off));
    if(focused)$(off?"mix-enable":"mix-graph-toggle").focus({preventScroll:true});
    if(off||!state?.ready)return;
    const data=await readActive(s.instance,state);
    if(!graphOpen||tab!=="now"||seq!==graphRequest||S?.active_transition?.key!==state.key||S?.instance!==s.instance)return;
    const result=data?.transition;
    if(data?.ok&&result?.key===state.key&&result.preview){
      host.replaceChildren(...transitionNodes(result.preview,result.status));
      clock(S?.now?.elapsed||0,false);
    }else if(result?.key&&result.key!==state.key){
      // A newer engine snapshot will request the new pair.
      graphKey="";
    }else{
      host.replaceChildren(...graphPlaceholder(state,L("Не удалось получить схему","Graph unavailable")),button(L("Повторить","Retry"),()=>{graphKey="";return currentGraph(S);},"tint"));
    }
  }

  function defaults(){
    return {enabled:false,roulette:{playlist:"",avoid:5,reward:"",trigger:L("!рулетка","!spin"),points:false,donations:false},
      commands:[["track","!трек","!song"],["queue","!очередь","!queue"],["when","!когда","!when"],["link","!ссылка","!link"],["skip","!скип","!skip"]]
      .map(([action,ru,en])=>({name:L(ru,en),action,on:true,cooldown:10,access:action==="skip"?"mods":"all",reply:""}))};
  }
  function social(host,data,tw){
    // Older or partially edited profiles may contain only one of the sections.
    const c=defaults(), saved=data.config;
    if(Array.isArray(saved?.commands)){
      c.commands=saved.commands.filter(row=>row && typeof row==="object"&&!Array.isArray(row));
      c.enabled=saved.enabled===true;
    }
    if(saved?.roulette && typeof saved.roulette==="object" && !Array.isArray(saved.roulette))
      c.roulette={...c.roulette,...saved.roulette};
    const r=c.roulette;
    const note=hint(""),list=h("div"),status=h("div",{class:"status",role:"status"});
    const save=button(L("Сохранить","Save"),async()=>{
      save.disabled=true;
      const response=await api("interaction_save",{config:c,instance:data.instance});
      save.disabled=false;
      status.textContent=response.ok?L("Сохранено","Saved"):response.error;
      status.classList.toggle("err",!response.ok);
      if(response.ok){
        data.role_scopes=response.role_scopes;
        if(describe())status.textContent=L("Сохранено. Войдите в Twitch заново","Saved. Sign in to Twitch again");
      }
    },"pbtn");
    function describe(){
      const missing=data.role_scopes?.some(scope=>!tw?.role_scopes?.includes(scope));
      note.textContent=missing?L("Для проверки ролей сохраните настройки и войдите в Twitch заново. Сначала завершите заказы за баллы.","Save and sign in to Twitch again for role checks. Finish pending requests first.")
        : !c.enabled?L("Команды выключены. Рулетка работает независимо от чата.","Chat is off. Roulette works independently.")
        : !tw?.login?L("Сохраните настройки и войдите в Twitch для чтения и отправки сообщений.","Save and sign in to Twitch to read and send chat messages.")
        : !tw.chat_access?L("Сохраните настройки и заново войдите в Twitch, чтобы разрешить чтение и отправку сообщений. Сначала завершите заказы за баллы.","Save, finish pending point requests and sign in to Twitch again for chat access.")
        : tw.chat_online?L("Чат подключён","Chat connected"):L("Подключаю чат Twitch…","Connecting to Twitch chat…");
      return missing;
    }
    const rewards=[["",L("Команда в тексте заказа","Trigger in the request")],...(tw?.rewards||[]).map(t=>[t.id,t.title])];
    if(r.reward&&!rewards.some(([key])=>key===r.reward))rewards.push([r.reward,L("Награда недоступна","Reward unavailable")]);
    const playlists=[["",L("Выберите плейлист","Choose a playlist")],...data.lists.map(p=>[p.id,p.name+" · "+p.length])];
    const slots=[["track",L("Сейчас играет","Now playing")],["queue",L("Очередь","Queue")],["when",L("Ожидание заказа","My wait time")],
      ["link",L("Ссылка","Track link")],["skip",L("Пропустить","Skip")],["reply",L("Свой текст","Custom reply")]];
    const access=[["all",L("Все","Everyone")],["followers",L("Фолловеры","Followers")],["vip","VIP"],
      ["subscribers",L("Сабы","Subscribers")],["subs",L("Сабы и модераторы","Subs & mods")],
      ["mods",L("Модераторы","Moderators")],["owner",L("Только стример","Broadcaster only")]];
    function numberField(title,obj,key,fallback,min,max){
      return field(title,input(obj[key]??fallback,4,v=>obj[key]=v===""||Number(v)<min?null:Number(v),{type:"number",min,max,step:1}));
    }
    function audience(row,caption){
      const days=numberField(L("Минимум дней фолловинга","Minimum days following"),row,"follow_days",0,0,3650);
      const role=pick(access,row.access||"all",v=>{row.access=v;update();});
      function update(){
        days.classList.toggle("hidden",role.value!=="followers");
        if(role.value!=="followers" && row.follow_days!==undefined &&
          (!Number.isInteger(row.follow_days)||row.follow_days<0||row.follow_days>3650)){
          delete row.follow_days;
          days.lastChild.value="0";
        }
      }
      update();
      return h("div",{class:"chat-access"},field(caption,role),days);
    }
    const spinAccess=audience(r,L("Доступ за баллы","Points access"));
    spinAccess.classList.toggle("hidden",!r.points);
    function render(){
      list.replaceChildren(...c.commands.map((row,i)=>{
        const title=h("b",{class:"cut",text:row.name}),desc=h("small",{text:slots.find(([v])=>v===row.action)?.[1]});
        const options=h("div");
        function update(){
          const skip=row.action==="skip", voting=skip&&row.vote_percent>0;
          options.replaceChildren(audience(row,L("Доступ","Access")));
          if(skip){
            options.append(field(L("Пропуск","Skip mode"),pick([["direct",L("Сразу","Instant")],["vote",L("Голосование","Vote")]],voting?"vote":"direct",v=>{
              row.vote_percent=v==="vote"?25:0;
              if(v==="vote")row.vote_min??=2;
              else delete row.vote_min;
              update();
            })));
            if(voting)options.append(
              numberField(L("Доля зрителей, %","Viewers, %"),row,"vote_percent",25,1,100),
              numberField(L("Минимум голосов","Minimum votes"),row,"vote_min",2,2,1000),
              hint(L("Голосуют зрители с выбранным доступом, по одному разу за трек. Порог считаем от всего онлайна Twitch при первом голосе и округляем вверх. Пауза ограничивает только ответы.","Each eligible viewer gets one vote per track. The threshold uses the full Twitch audience at the first vote, rounded up. Cooldown limits replies only.")));
            options.append(hint(L("Пропуск действует и на оплаченные заказы.","Paid songs can be skipped too.")));
          }
          options.append(numberField(voting?L("Пауза ответов, с","Reply interval, s"):L("Пауза, сек","Cooldown, sec"),row,"cooldown",10,0,3600));
        }
        update();
        const actions=pick(slots,row.action,v=>{
          row.action=v;desc.textContent=slots.find(([k])=>k===v)[1];
          if(v==="skip")row.access="mods";
          else {
            delete row.vote_percent;
            delete row.vote_min;
          }
          update();
        });
        return h("details",{class:"chat-rule"},
          h("summary",{},title,desc),
          box(row.on,L("Включена","Enabled"),v=>row.on=v),
          field(L("Команда","Command"),input(row.name,32,v=>{row.name=v.trim();title.textContent=row.name;})),
          field(L("Действие","Action"),actions),options,
          input(row.reply,350,v=>row.reply=v,{placeholder:L("Свой ответ или оставить стандартный","Custom reply or use default")}),
          button(L("Удалить команду","Remove command"),()=>{c.commands.splice(i,1);render();},"remove-command"));
      }));
    }
    render();describe();
    const add=button(L("+ Добавить команду","+ Add command"),()=>{
      if(c.commands.length>=24)return;
      c.commands.push({name:"!",on:true,action:"reply",access:"all",cooldown:10,reply:""});
      render();list.lastChild.open=true;
    });
    const signIn=button(L("Настроить Twitch","Twitch settings"),async()=>{
      if(c.enabled||r.points){
        const r=await api("interaction_save",{config:c,instance:data.instance});
        if(!r.ok)return toast(r.error);
      }
      openSheet("tw");
    },"tint");
    host.replaceChildren(heading(L("Музыкальная рулетка","Music roulette")),
      hint(L("Случайная песня из вашего плейлиста. Действуют фильтры заказов и суммы из правил донатов.","Pick a random song from a playlist. Request filters and donation amounts apply.")),
      section(pick(playlists,r.playlist,v=>r.playlist=v),
        box(r.points,L("За баллы Twitch","Channel Points"),v=>{r.points=v;spinAccess.classList.toggle("hidden",!v);}),
        spinAccess,
        field(L("Награда","Reward"),pick(rewards,r.reward,v=>r.reward=v)),
        box(r.donations,L("За донат","Donations"),v=>r.donations=v),
        field(L("Команда рулетки","Spin command"),input(r.trigger,32,v=>r.trigger=v.trim())),
        field(L("Избегать последних треков","Avoid last tracks"),input(r.avoid,3,v=>r.avoid=Number(v),{type:"number",min:0,max:100}))),
      hint(L("Роли Twitch действуют только для баллов. Для доната отправьте команду без названия песни.","Twitch roles apply only to points. For a donation, use just the spin command.")),
      heading(L("Команды чата Twitch","Twitch chat commands")),
      section(box(c.enabled,L("Отвечать в чате от моего имени","Reply in chat as me"),v=>{c.enabled=v;describe();}),note,signIn),
      list,add,hint(L("Подстановки в ответах","Reply placeholders")+" · {user}, {title}, {artist}, {link}, {count}, {queue}, {position}, {eta}"),
      h("div",{class:"tool-save"},status,save));
  }
  function viewers(host,data){
    const title=L("Разрешить заказы","Allow requests");
    const name=input("",100,()=>{},{placeholder:L("Ник на всех площадках","Name on all platforms")});
    const rows=data.bans.map(b=>{
      const until=b.until?L("До ","Until ")+new Date(b.until*1000).toLocaleString(PanelI18n.lang):L("Бессрочно","Permanent");
      return h("li",{class:"item"},h("div",{class:"it"},h("b",{text:b.name}),h("div",{class:"s",text:(b.source==="*"?L("Все площадки","All services"):b.source)+" · "+until})),
        button(L("Снять","Unblock"),async()=>{
          const r=await api("user_unban",{instance:data.instance,key:b.key});
          if(!r.ok)return toast(r.error);
          if(active("viewers"))viewers(host,r);
        },"tint"));
    });
    host.replaceChildren(h("div",{class:"field"},name,button(L("Ограничить","Restrict"),()=>{
      if(name.value.trim())restrict(name.value.trim(),{instance:data.instance,name:name.value.trim()});
    },"pbtn")),hint(L("Блокируются новые заказы. Для Twitch из истории учитывается ID, для донатов — имя на площадке. Донат не возвращается автоматически.","Blocks new requests. History uses a Twitch ID when available, or a donor name on the service. Donations aren't automatically refunded.")),
      heading(title+" · "+rows.length),h("ul",{class:"list"},rows.length?rows:hint(L("Блокировок нет","No restrictions"))));
  }
  function restrict(user,ref){
    const save=async minutes=>{
      const r=await cmd("user_ban",{...ref,minutes});
      if(!r.ok)return;
      if(active("viewers"))viewers($("extra-tools"),r);
      toast(L("Заказы ограничены · ","Requests restricted · ")+user);
    };
    const custom=input(30,6,()=>{},{type:"number",min:1,max:525600,"aria-label":L("Минуты","Minutes")});
    openMenu(user,[
      ...[[10,L("Мут на 10 минут","Mute for 10 minutes")],[60,L("Мут на час","Mute for an hour")],[1440,L("Мут на сутки","Mute for a day")]]
        .map(([n,title])=>choice("user",title,()=>save(n))),
      h("div",{class:"field"},custom,button(L("Минут","Minutes"),()=>{
        const n=Number(custom.value);
        if(Number.isInteger(n)&&n>=1&&n<=525600){menu.close();save(n);}
      })),
      choice("ban",L("Запретить заказы навсегда","Block requests permanently"),()=>save(0),true),
      choice("user",tr("Блокировки зрителей"),()=>openSheet("viewers"))]);
  }
  function viewer(row,instance){
    return h("button",{class:"viewer-link",title:tr("Ограничить заказы зрителя"),onclick:()=>restrict(row.user,{hid:row.id,instance})},icon("user"),row.user);
  }
  function block(row,instance){
    const title=row.blocked?L("Убрать из стоп-листа","Unblock song"):L("В стоп-лист","Block song");
    return h("button",{class:"heart stop"+(row.blocked?" on":""),title,"aria-label":title,onclick:async()=>{
      const result=await cmd(row.blocked?"bl_remove":"bl_add",{instance,hid:row.id});
      if(result.ok)loadHistory();
    }},icon("ban"));
  }
  async function open(name){
    const host=$("extra-tools");
    if(name==="fade"){
      fadeNodes=[hint(tr("Загрузка…"))];
      fadeTools(host);
      return refreshFade(host);
    }
    const seq=++sheetRequest;
    host.replaceChildren(hint(tr("Загрузка…")));
    if(name==="duck")return duckTools(host);
    const [data,tw]=await Promise.all([api("interaction"),name==="social"?read("/api/twitch").catch(()=>null):null]);
    if(seq!==sheetRequest||!active(name))return;
    if(!data.ok)return host.replaceChildren(hint(data.error));
    if(name==="social")social(host,data,tw);
    if(name==="viewers")viewers(host,data);
  }
  function waits(items,shift=0){
    const rows=$("queue").children;
    items.forEach((item,i)=>{
      const row=rows[i];
      if(!row || item.kind==="test" || !Object.hasOwn(item,"eta"))return;
      if(!row.etaLabel){
        row.etaLabel=h("span",{class:"waiting"});
        row.children[1]?.append(row.etaLabel);
      }
      const n=item.eta==null?null:Math.max(0,item.eta-shift);
      const title=n==null?L("Ожидание —","ETA —"):n<=1?L("Следующий","Up next"):L("Через ≈ ","In ≈ ")+fmt(Math.ceil(n));
      if(row.etaLabel.textContent!==title)row.etaLabel.textContent=title;
    });
  }
  function jam(result,instance,active){
    const start=$("jam-loop");
    start.classList.remove("hidden");
    start.disabled=false;
    start.onclick=async()=>{
      start.disabled=true;
      const r=await cmd("mix_start",{instance,search_id:result.search_id});
      if(!active())return;
      if(r.ok) {
        menu.close();
        toast(L("Бесконечный джем включён","Endless Jam started"));
      }
      start.disabled=false;
    };
  }
  function showJam(s){
    const k=JSON.stringify([s.instance,s.mix,PanelI18n.lang]);
    if(k===mixKey)return;
    mixKey=k;
    const slot=$("mix-running");
    slot.classList.toggle("hidden",!s.mix);
    if(!s.mix)return;
    const msg=s.mix.suspended ? L("Джем приостановлен","Jam on hold") : s.mix.retry ? L("Попробую найти ещё треки","Retrying recommendations") : tr("Бесконечный джем");
    slot.replaceChildren(icon("jam"),h("div",{class:"it"},h("b",{text:msg}),h("small",{class:"cut",text:s.mix.title})),
      button(L("Стоп","Stop"),()=>cmd("mix_stop",{epoch:s.mix.epoch,instance:s.instance}),"tint"));
  }
  // Camelot numbers run in fifths from A minor / C major at number 8.
  const notes={
    ru:["До","До♯","Ре","Ми♭","Ми","Фа","Фа♯","Соль","Ля♭","Ля","Си♭","Си"],
    en:["C","C♯","D","E♭","E","F","F♯","G","A♭","A","B♭","B"]
  };
  function keyName(code){
    const key=/^(1[0-2]|[1-9])([AB])$/.exec(code);
    if(!key)return "";
    const minor=key[2]==="A",index=(7*Number(key[1])+(minor?1:4))%12;
    const note=notes[PanelI18n.lang][index];
    return note+(minor?L(" минор"," minor"):L(" мажор"," major"));
  }
  function mixFacts(t){
    const metric=(label,value,extra,title)=>h("span",{title},h("small",{text:label}),h("span",{},value,extra));
    const tempo=t.mix_bpm?metric(L("Темп","Tempo"),t.mix_bpm+" BPM"):null;
    const key=keyName(t.mix_key);
    const pitch=key?metric(L("Тональность","Key"),key,
      h("span",{class:"mix-key",text:t.mix_key,title:L("Код Camelot","Camelot code")})):null;
    const measured=value=>Number.isFinite(value)&&value>=0;
    if(!tempo&&!pitch&&!measured(t.mix_intro)&&!measured(t.mix_outro))return null;
    const edge=(label,value,title)=>measured(value)
      ? metric(label,String(value).replace(".",L(",","."))+L(" с"," s"),null,title)
      : metric(label,"—",null,L("Нет данных о тихом участке","Quiet section not measured"));
    const intro=edge(L("Начало","Intro"),t.mix_intro,L("Примерная длина тихого вступления. Умное сведение может выбрать удар рядом с этой отметкой или сохранить вступление. Фактический вход показан на графике перехода.","Estimated quiet intro. Smart crossfade can use a beat near this point or keep the intro. The transition graph shows the actual entry."));
    const outro=edge(L("Конец","Outro"),t.mix_outro,L("Оценка тихой концовки. Перед переходом Luma проверяет оба канала.","Estimated quiet outro. Luma checks both channels before the transition."));
    return h("span",{class:"mix-facts",role:"group","aria-label":L("Анализ трека","Track analysis")},tempo,pitch,intro,outro);
  }
  let jobSeq=0,jobTimer,jobPid="",refreshScope,estimateInFlight;
  function leavePlaylist(){
    jobPid="";
    refreshScope=null;
    jobSeq++;
    clearTimeout(jobTimer);
  }
  function mixTime(seconds){
    if(!(seconds>0))return L("Оцениваем время…","Estimating time…");
    const end=new Date(Date.now()+seconds*1000);
    const clock=end.toLocaleTimeString(PanelI18n.lang,{hour:"2-digit",minute:"2-digit",hourCycle:"h23"});
    const minutes=Math.ceil(seconds/60);
    const left=seconds<60 ? seconds+L(" с"," s") :
      (minutes>=60?Math.floor(minutes/60)+L(" ч"," h"):"")+
      (minutes%60?(minutes>=60?" ":"")+minutes%60+L(" мин"," min"):"");
    return L("Примерно до "+clock+" · ещё "+left,"Around "+clock+" · "+left+" left");
  }
  function playlist(p){
    const root=$("mix-order");
    const on=!!p.smart_mix;
    root.classList.toggle("hidden",!on&&p.tracks.length<2);
    if(!on&&p.tracks.length<2){leavePlaylist();return;}
    const pid=p.id,instance=S?.instance;
    const stamp=JSON.stringify([instance,pid,PanelI18n.lang,p.tracks.length,on]);
    if(stamp===jobPid){
      refreshScope?.(p.tracks);
      return;
    }
    // Restoring the original order keeps the measurements, even for
    // playlists where some silent or unavailable tracks were skipped.
    const measured=p.tracks.some(t=>Number.isFinite(t.mix_intro)||Number.isFinite(t.mix_outro));
    jobPid=stamp;
    const seq=++jobSeq;
    clearTimeout(jobTimer);
    const restoreFocus=root.contains?.(document.activeElement);
    const status=hint(""),controls=h("div",{class:"field"});
    status.id="mix-help";
    status.setAttribute("role","status");
    root.replaceChildren(controls,status);
    const ready=()=>seq===jobSeq&&S?.instance===instance&&viewPl===pid&&detail;
    let lastJob=null,request=0,savedOnly=false,busyJob=null,estimateRequest,planSaved=false,scanLinks=false,linkPlan;
    let reloadRows=false,reloading,analysisResult;
    const refreshRows=()=>reloading??=loadLibrary().finally(()=>{reloading=null;});
    // The scope form and a busy scanner need the same local estimate.
    // Share it while this version of the list and the draft are current.
    async function requestEstimate(scope){
      // After a rejected link choice, show the changed tracks before offering
      // another estimate. A failed library read leaves the existing Retry action.
      if(reloadRows){
        const revision=planSeq;
        await refreshRows();
        if(!ready()||revision!==planSeq||reloadRows)return null;
      }
      // A quick return to the same snapshot can reuse its pending answer.
      // Only the latest visible draft can issue a follow-up request.
      const prior=estimateInFlight;
      if(prior){
        if(prior.seq!==seq&&prior.instance===instance&&prior.pid===pid&&prior.rows===rows&&prior.scope===scope&&prior.scanLinks===scanLinks)
          return prior.promise;
        const revision=planSeq;
        await prior.promise;
        if(!ready()||revision!==planSeq)return null;
      }
      const ctrl=new AbortController();
      const timer=setTimeout(()=>ctrl.abort(),5000);
      const promise=post("/api/cmd",{cmd:"harmonic_plan",instance,pid,scope,...(limited&&(on||measured)?{analysis_only:true}:{}),...(scanLinks?{scan_links:true}:{})},false,ctrl.signal);
      estimateInFlight={instance,pid,seq,rows,scope,scanLinks,promise};
      try{return await promise;}
      finally{clearTimeout(timer);estimateInFlight=null;}
    }
    function getEstimate(scope){
      if(estimateRequest?.scope!==scope)estimateRequest={scope,promise:requestEstimate(scope)};
      return estimateRequest.promise;
    }
    function forgetEstimate(includeLinks=false){
      ++planSeq;
      estimateRequest=lastPlan=null;
      planSaved=false;
      scanLinks=includeLinks;
      linkPlan=undefined;
      clearTimeout(planTimer);
    }
    let limited=p.tracks.length>50;
    let scope=limited&&!on&&!measured?String(Math.min(100,p.tracks.length)):"all",planSeq=0,scopePending=false,scopeValid=true,scopeTotal=null,planTimer,lastPlan;
    const customizable=p.tracks.length>=2;
    const scopeHelp=hint("");
    const scopeNumber=h("input",{class:"inp mix-number",type:"text",inputmode:"numeric",autocomplete:"off",
      maxlength:15,"aria-label":L("\u041a\u043e\u043b\u0438\u0447\u0435\u0441\u0442\u0432\u043e \u0442\u0440\u0435\u043a\u043e\u0432","Number of tracks")});
    const drafts={tracks:String(Math.min(100,p.tracks.length)),hours:"6"};
    scopeNumber.value=drafts.tracks;
    const scopeSelect=pick([
      ["tracks",L("\u0427\u0438\u0441\u043b\u043e \u0442\u0440\u0435\u043a\u043e\u0432","Track count")],
      ["hours",L("\u0427\u0430\u0441\u044b \u043c\u0443\u0437\u044b\u043a\u0438","Listening hours")],
      ["all",L("\u0411\u0435\u0437 \u043e\u0433\u0440\u0430\u043d\u0438\u0447\u0435\u043d\u0438\u0439","Unlimited")]
    ],scope==="all"?"all":"tracks",value=>{
      if(value!=="all")scopeNumber.value=drafts[value];
      scopeNumber.setAttribute("inputmode",value==="hours"?"decimal":"numeric");
      scopeNumber.setAttribute("aria-label",value==="hours"?L("\u0427\u0430\u0441\u044b \u043c\u0443\u0437\u044b\u043a\u0438","Listening hours"):L("\u041a\u043e\u043b\u0438\u0447\u0435\u0441\u0442\u0432\u043e \u0442\u0440\u0435\u043a\u043e\u0432","Number of tracks"));
      scopeNumber.classList.toggle("hidden",value==="all");
      forgetEstimate();
      previewScope();
    });
    scopeNumber.classList.toggle("hidden",scopeSelect.value==="all");
    scopeNumber.oninput=()=>{
      drafts[scopeSelect.value]=scopeNumber.value;
      forgetEstimate();scopePending=true;scopeValid=false;scopeTotal=null;updateButtons();
      planTimer=setTimeout(previewScope,250);
    };
    scopeNumber.onchange=()=>{
      if(drafts[scopeSelect.value]!==scopeNumber.value)forgetEstimate();
      drafts[scopeSelect.value]=scopeNumber.value;
      clearTimeout(planTimer);previewScope();
    };
    const scopeField=h("div",{class:"tool-group mix-scope"},
      field(L("\u041e\u0431\u044a\u0451\u043c \u0430\u043d\u0430\u043b\u0438\u0437\u0430","Analysis scope"),h("div",{class:"mix-scope-inputs"},scopeSelect,scopeNumber)),scopeHelp);
    async function previewScope(){
      if(!limited||!ready()||controls.lastChild!==scopeField)return;
      clearTimeout(planTimer);
      const mode=scopeSelect.value,raw=scopeNumber.value.trim().replace(",",".");
      const plan=JSON.stringify([mode,raw]);
      // The input debounce and a later blur describe the same draft.
      if(plan===lastPlan)return;
      const seq=++planSeq;
      lastPlan=plan;
      const value=Number(raw);
      scope=mode==="all"?"all":mode==="hours"?raw+"h":raw;
      scopeTotal=null;
      scopeValid=mode==="all" || (mode==="hours"?/^\d+(?:\.\d+)?$/.test(raw)&&Number.isFinite(value)&&value>0:
        /^\d+$/.test(raw)&&Number.isSafeInteger(value)&&value>=2);
      scopeNumber.setAttribute("aria-invalid",String(!scopeValid));
      scopePending=true;
      updateButtons();
      if(!scopeValid){
        scopePending=false;
        scopeHelp.textContent=mode==="hours"?L("\u0423\u043a\u0430\u0436\u0438\u0442\u0435 \u0447\u0438\u0441\u043b\u043e \u0447\u0430\u0441\u043e\u0432 \u0431\u043e\u043b\u044c\u0448\u0435 \u043d\u0443\u043b\u044f.","Enter a positive number of hours."):L("\u0423\u043a\u0430\u0436\u0438\u0442\u0435 \u043c\u0438\u043d\u0438\u043c\u0443\u043c 2 \u0442\u0440\u0435\u043a\u0430.","Enter at least 2 tracks.");
        return;
      }
      // Keep focus in this field while replacing its action. A user who
      // tabs elsewhere during the request keeps the new focus.
      if(document.activeElement?.parentElement===scopeHelp){
        scopeHelp.tabIndex=-1;
        scopeHelp.focus({preventScroll:true});
      }
      function offer(label,action){
        const control=button(label,action,"tint");
        scopeHelp.append(" ",control);
        if(document.activeElement===scopeHelp)control.focus({preventScroll:true});
      }
      scopeHelp.textContent=L("Оцениваем объём анализа…","Estimating analysis scope…");
      let res=await getEstimate(scope);
      if(!ready()||seq!==planSeq)return;
      // The estimate can see an edit before this dock's library update.
      // A changed row starts a fresh local estimate in refreshScope.
      if(scanLinks&&res?.library_rev>lib.rev){
        await refreshRows();
        if(!ready()||seq!==planSeq)return;
        if(res.library_rev>lib.rev)res=null;
      }
      scopePending=false;
      scopeValid=!!res?.ok&&Number.isFinite(res.total);
      if(!scopeValid){
        forgetEstimate();
        updateButtons();
        scopeHelp.textContent=res?.error||L("Оценка пока недоступна","Estimate unavailable");
        offer(L("Повторить","Retry"),()=>previewScope());
        return;
      }
      scopeTotal=res.total;
      // The forecast and the scanner status can arrive in either order.
      planSaved=!!res.saved_only;
      if(savedOnly||planSaved||!res.link_scans)scanLinks=false;
      linkPlan=scanLinks?res.link_plan:undefined;
      if((savedOnly||planSaved)&&(on||res.can_mix_saved===false)){
        scopeValid=false;
        updateButtons();
        // A delayed forecast may outlive the scanner's final status.
        if(planSaved&&busyJob===null)poll();
        scopeHelp.textContent=on?L("Дождитесь окончания другого анализа.","Wait for the other analysis to finish."):
          L("В выбранной части нужны замеры хотя бы двух треков.","Select at least two measured tracks.");
        return;
      }
      updateButtons();
      const minutes=v=>Math.max(1,Math.ceil(v/60));
      const n=res.new_scans;
      let work=L("Без новых замеров","No new scans");
      if(n>0){
        const low=minutes(res.eta_low),high=minutes(res.eta_high);
        const unit=L(n%10===1&&n%100!==11?" нового замера":" новых замеров",n===1?" new scan":" new scans");
        work=L("до ","up to ")+n+unit+L(" · примерно "," · about ")+
          (low===high?low:low+"–"+high)+L(" мин"," min");
      }else if(!on&&res.can_mix_saved===false){
        work=L("Пока мало замеров, сохраним исходный порядок","Too few measurements yet. Original order retained.");
      }
      scopeHelp.textContent=L("С начала списка ","From the start ")+res.total+" / "+p.tracks.length+
        L(" · готово "," · measured ")+(res.cached||0)+" · "+work+
        (res.deferred?L(" · при воспроизведении "," · during playback ")+res.deferred:"")+
        (res.estimated_duration&&scope.endsWith("h")?L(" (длительности оценочные)"," (estimated durations)"):"");
      if(!savedOnly&&!planSaved&&res.link_scans>0){
        const label=scanLinks?L("Без анализа по ссылкам","Skip link analysis"):
          L("Добавить анализ по ссылкам","Include link analysis")+" · "+res.link_scans;
        offer(label,()=>{
          if(!ready()||seq!==planSeq||submit.disabled||savedOnly)return;
          forgetEstimate(!scanLinks);
          return previewScope();
        });
      }else if(document.activeElement===scopeHelp)submit.focus({preventScroll:true});
    }
    function updateButtons(){
      const blocked=scopePending||limited&&!scopeValid;
      toggle.disabled=!on&&blocked;
      submit.disabled=blocked||savedOnly||planSaved||busyJob!==null||!customizable;
    }
    function resultText({measured,total,deferred}){
      const failed=total-measured-deferred;
      return L("Готово ","Measured ")+measured+" / "+total+
        (deferred?L(" · при воспроизведении ещё "," · waiting for playback ")+deferred:"")+
        (failed>0?L(" · не удалось измерить "," · failed ")+failed:"");
    }
    function startAnalysis(analysisOnly){
      if(!ready()||(analysisOnly?submit:toggle).disabled)return;
      analysisResult=null;
      submit.disabled=toggle.disabled=scopeSelect.disabled=scopeNumber.disabled=true;
      status.textContent=analysisOnly?L("Дополняем замеры…","Measuring missing tracks…"):L("Готовим микс…","Preparing mix…");
      return run("harmonic_start",undefined,analysisOnly);
    }
    const toggle=h("button",{type:"button",class:"mix-toggle",role:"switch","aria-checked":String(on),
      "aria-describedby":"mix-help",onclick:()=>{
        if(!ready()||toggle.disabled)return;
        if(!on)return startAnalysis(false);
        forgetEstimate();
        submit.disabled=toggle.disabled=scopeSelect.disabled=scopeNumber.disabled=true;
        status.textContent=L("Возвращаем исходный порядок…","Restoring original order…");
        return run("harmonic_off");
      }},icon("wave"),h("span",{text:L("Умный микс","Smart mix")}),h("span",{class:"mix-switch","aria-hidden":"true"}));
    const submit=button(L("Запустить анализ","Start analysis"),()=>startAnalysis(true),"gbtn mix-resume");
    function showSwitch(message){
      const focused=controls.contains?.(document.activeElement);
      if(controls.firstChild!==toggle||limited&&controls.lastChild!==scopeField){
        controls.replaceChildren(toggle,submit,...(limited?[scopeField]:[]));
      }
      if(analysisResult?.state==="waiting"&&analysisResult.deferred){
        const {measured,total,deferred}=analysisResult;
        drawProgress(measured,total,L("Анализ","Analysis"),true);
        cancel.disabled=false;
        waiting.replaceChildren(meter,cancel);
        waitingHint.textContent=L("Ожидают аудио · ","Waiting for audio · ")+deferred+
          L(". Анализ продолжится при загрузке треков для воспроизведения.",". Analysis resumes as tracks load for playback.");
        if(root.firstChild!==waiting)root.replaceChildren(waiting,waitingHint,controls,status);
      }else if(root.firstChild===waiting)root.replaceChildren(controls,status);
      if(limited)previewScope();
      updateButtons();
      scopeSelect.disabled=false;
      scopeNumber.disabled=false;
      if(focused)toggle.focus({preventScroll:true});
      status.classList.remove("mix-eta");
      status.textContent=message||(on
        ?limited?L("Анализ сохранит текущий порядок треков.","Analysis keeps the current track order."):
          measured?L("Выключите, чтобы вернуть исходный порядок.","Turn off to restore the original order."):
          L("Пока сохранён исходный порядок. Замеры появятся при воспроизведении.",
            "Original order retained. Playback adds measurements.")
        :L("Анализ сохранит порядок треков. Умный микс изменит его.","Analysis keeps the track order. Smart mix rearranges it."));
      if(customizable&&!limited){
        status.append(" ",button(L("Ограничить анализ","Limit analysis"),()=>{
          if(!ready()||toggle.disabled)return;
          limited=true;
          showSwitch();
        },"tint mix-help-button"));
      }
      if(on&&!message&&!S.crossfade_seconds&&!edits.has("crossfade_seconds")){
        const enable=button(L("Включить умный кроссфейд","Enable Smart crossfade"),async()=>{
          if(!ready()||enable.disabled)return;
          enable.disabled=true;
          const result=await post("/api/settings",{instance,crossfade_seconds:SMART_ON});
          if(!ready())return;
          if(!result.ok){enable.disabled=false;toast(result.error);return;}
          enable.remove();
          toast(L("Кроссфейд включён","Crossfade enabled"));
          tick();
        },"tint");
        status.append(" ",enable);
      }
    }
    const count=h("span"),percent=h("b"),estimate=h("span");
    const progress=h("progress",{"aria-label":L("Анализ плейлиста","Playlist analysis")});
    const meter=h("div",{class:"mix-meter"},h("div",{class:"mix-count"},count,percent),progress);
    const waiting=h("div",{class:"field"}),waitingHint=hint("");
    waitingHint.setAttribute("role","status");
    function drawProgress(done,total,label,determinate=false){
      const ratio=100*done/total;
      count.textContent=label+" · "+done+" / "+total;
      percent.textContent=done>0 && ratio<.1 ? L("<0,1%","<0.1%") :
        Math.min(done<total?99.9:100,ratio).toLocaleString(PanelI18n.lang,{maximumFractionDigits:1})+"%";
      progress.max=total;
      if(done||determinate)progress.value=done;else progress.removeAttribute("value");
    }
    const cancel=h("button",{type:"button",class:"gbtn mix-cancel",onclick:()=>{
      if(cancel.disabled||!ready())return;
      cancel.disabled=true;
      return run("harmonic_cancel",lastJob??analysisResult?.job);
    }},icon("x"),tr("Отмена"));
    function poll(delay=1000){
      clearTimeout(jobTimer);
      jobTimer=setTimeout(()=>{if(ready()&&tab==="lists"&&detail)run("harmonic_status");else jobPid="";},delay);
    }
    async function run(action,job,analysisOnly=false){
      clearTimeout(jobTimer);
      const current=++request;
      const saved=action==="harmonic_start"&&(savedOnly||planSaved);
      const links=action==="harmonic_start"&&!saved&&scanLinks;
      // A retry after cancellation or an error starts local again.
      const reviewed=linkPlan;
      if(links||analysisOnly)forgetEstimate();
      const res=action==="harmonic_status"?await read("/api/harmonic").catch(()=>null):
        await api(action,{instance,pid,job,
          ...(analysisOnly?{analysis_only:true,expected_total:scopeTotal??rows.length}:{}),
          ...(saved?{saved_only:true}:links?{scan_links:true,link_plan:reviewed}:{}),
          ...(limited&&action==="harmonic_start"?{scope,...(scopeTotal===null?{}:{expected_total:scopeTotal})}:{})});
      if(!ready()||current!==request)return;
      if(action==="harmonic_start"&&limited&&res?.plan_changed){
        reloadRows=links;
        forgetEstimate();
        showSwitch(res.error);
        await previewScope();
        return;
      }
      if(!res || (action==="harmonic_cancel"&&!res.state)){
        cancel.disabled=false;
        if(res?.error)toast(res.error);
        if(action==="harmonic_start"||action==="harmonic_off")showSwitch(res?.error);
        if(lastJob!==null)poll();
        return;
      }
      if(action==="harmonic_off"){
        if(res.ok)await loadLibrary();
        if(ready())showSwitch(res.error);
        return;
      }
      if(res.state==="running") {
        const other=res.pid && res.pid!==pid;
        if(other&&on){
          busyJob=res.job;
          if(lastJob!==null||controls.firstChild!==toggle)showSwitch();
          lastJob=null;
          updateButtons();
          status.textContent=L("Дождитесь окончания другого анализа.","Wait for the other analysis to finish.");
          poll();
          return;
        }
        if(other&&!estimateRequest&&!scopeValid&&controls.firstChild===toggle){
          poll();return;
        }
        if(other&&(busyJob!==res.job||!estimateRequest)){
          const revision=planSeq;
          const plan=await getEstimate(scope);
          if(!ready()||current!==request)return;
          if(revision!==planSeq){poll();return;}
          busyJob=res.job;
          savedOnly=!!(plan?.ok&&plan.can_mix_saved);
          if(!savedOnly&&controls.firstChild===toggle)lastJob=null;
          if(savedOnly){
            showSwitch(L("Используем сохранённые замеры. Треки без замеров останутся в конце.",
              "Uses saved measurements. Unmeasured tracks stay at the end."));
            lastJob=res.job;
          }
        }
        if(other&&savedOnly){poll();return;}
        if(lastJob!==res.job){
          lastJob=res.job;
          analysisResult=null;
          if(root.firstChild===waiting)root.replaceChildren(controls,status);
          const action=other?button(L("Открыть","Open"),()=>openPlaylist(res.pid),"gbtn mix-open"):cancel;
          controls.replaceChildren(meter,action);
          status.replaceChildren(icon("clock"),estimate);
          status.classList.add("mix-eta");
        }
        const total=Math.max(1,res.total),done=res.processed-(res.analysis_only?res.deferred||0:0);
        drawProgress(done,total,L("Анализ","Analysis"));
        if(other)count.textContent=L("Другой плейлист","Other playlist");
        else if(done>=total&&!res.analysis_only)count.textContent=L("Умный микс","Smart mix");
        cancel.disabled=!!res.result_pid;
        estimate.textContent=res.result_pid?L("Сохраняем плейлист…","Saving playlist…"):
          done>=total?(res.analysis_only?L("Обновляем замеры…","Updating measurements…"):L("Собираем микс…","Arranging tracks…")):mixTime(res.eta_seconds);
        poll(action==="harmonic_start"?100:1000);
        return;
      }
      if(busyJob!==null||planSaved&&!scopeValid){
        savedOnly=false;
        busyJob=null;
        forgetEstimate();
        if(lastJob===null)showSwitch();
      }
      // Only the library owns the switch. An old completed job can still
      // be reported after the user has restored the original order.
      const pending=res.state==="waiting"&&res.result_pid===pid;
      if((res.state==="done"||pending)&&res.result_pid===pid&&(lastJob===res.job||action==="harmonic_start")){
        if(res.analysis_only)forgetEstimate();
        await loadLibrary();
        if(!ready()||current!==request)return;
      }
      if(pending||lastJob!==null||action!=="harmonic_status"||res.state==="error"&&res.pid===pid){
        const cancelled=res.state==="cancelled"&&res.pid===pid;
        const error=action==="harmonic_status"&&res.pid!==pid?undefined:res.error;
        analysisResult=res.analysis_only&&(res.state==="done"||pending)&&res.result_pid===pid?res:null;
        showSwitch(cancelled?L("Анализ отменён","Analysis canceled"):error||(!pending&&analysisResult&&resultText(analysisResult)));
      }
      lastJob=null;
    }
    // A replacement or reorder can change the work at the same row count.
    // Keep the draft and ignore title, artwork and unrelated library edits.
    let rows=p.tracks;
    refreshScope=next=>{
      if(rows===next)return;
      reloadRows=false;
      const before=rows;
      rows=next;
      if(analysisResult?.deferred&&controls.firstChild===toggle){
        const {total,measured,deferred}=analysisResult;
        if(rows.some((t,i)=>t.url!==before[i].url||t.row_id!==before[i].row_id)){
          analysisResult=null;
          showSwitch();
        }else{
          const count=rows.slice(0,total).filter(t=>Number.isFinite(t.mix_intro)||Number.isFinite(t.mix_outro)).length;
          if(count>measured){
            analysisResult={...analysisResult,measured:count,deferred:Math.max(0,deferred-count+measured)};
            showSwitch(analysisResult.deferred?null:resultText(analysisResult));
          }
        }
      }
      if((!limited&&!estimateRequest)||!rows.some((a,i)=>{
        const b=before[i];
        return a.url!==b.url||a.row_id!==b.row_id||a.duration!==b.duration||
          a.mix_intro!==b.mix_intro||a.mix_outro!==b.mix_outro||a.mix_bpm!==b.mix_bpm||
          a.mix_key!==b.mix_key||a.mix_duration!==b.mix_duration||!!a.spotify_mix!==!!b.spotify_mix;
      }))return;
      // The form may be hidden by another scan. Forget the old estimate
      // now and request a replacement only when the fields are visible.
      forgetEstimate();
      if(!scopeSelect.disabled)previewScope();
    };
    showSwitch();
    if(restoreFocus)toggle.focus({preventScroll:true});
    run("harmonic_status");
  }
  const stamp=t=>new Date(t*1000).toLocaleString(PanelI18n.lang,{year:"numeric",month:"short",day:"numeric",hour:"2-digit",minute:"2-digit"});
  function duration(n){
    n=Math.floor(n||0);
    return n>=3600?Math.floor(n/3600)+L(" ч ","h ")+Math.floor(n%3600/60)+L(" мин","m"):fmt(n);
  }
  function wrapped(s){
    const canvas=h("canvas",{class:"wrapped",width:1080,height:1350,role:"img","aria-label":"Luma Wrapped · "+stamp(s.started)});
    const g=canvas.getContext?.("2d");
    if(!g)return canvas;
    const gradient=g.createLinearGradient(0,0,1080,1350);
    gradient.addColorStop(0,"#331859");gradient.addColorStop(.52,"#180e31");gradient.addColorStop(1,"#0e122a");
    g.fillStyle=gradient;g.fillRect(0,0,1080,1350);
    // A fan of grooves, with spacing driven by the track count.
    g.save();g.translate(951,117);g.rotate(-.56);
    for(let i=0;i<36;i++){
      g.beginPath();g.ellipse(0,0,95+i*9,54+i*4+Math.sin(i*.18+s.count)*13,0,0,Math.PI*2);
      g.strokeStyle=i%6===0?"#faaa85":"#b691ff88";g.lineWidth=i%6===0?4:2;g.stroke();
    }
    g.restore();
    const write=(t,x,y,size,color="#fff",weight=650,max=936)=>{
      g.fillStyle=color;g.font=weight+" "+size+"px Segoe UI, sans-serif";
      let txt=String(t??""),chars=Array.from(txt);
      if(g.measureText(txt).width>max){
        while(chars.length>1&&g.measureText(chars.join("")+"…").width>max)chars.pop();
        txt=chars.join("")+"…";
      }
      g.fillText(txt,x,y);
    };
    write("Luma",69,105,63,"#e4d7ff",700);
    write("Wrapped",65,229,112,"#ffffff",800);
    write(stamp(s.started),74,306,36,"#d1bee9",450);
    [[s.count,L("треков","tracks")],[duration(s.seconds),L("музыки","music")],[s.requests,L("заказов","requests")]].forEach(([value,title],i)=>{
      const x=[72,358,812][i];
      write(value,x,470,i===1?61:84,i===1?"#ffbb96":"#c3a2ff",750,i===1?442:228);
      write(title,x,522,35,"#ebdcff",450);
    });
    write(L("Треки эфира","Top tracks"),72,636,47);
    (s.top_tracks||[]).slice(0,5).forEach((t,i)=>{
      write("0"+(i+1),74,717+i*67,32,"#b494ed");
      write(t.title,155,717+i*67,36,"#ffffff",610,727);
      write("×"+t.count,931,717+i*67,35,"#ffbe99");
    });
    g.fillStyle="#ffffff30";g.fillRect(72,1046,936,2);
    write(L("Артист эфира","Top artist"),72,1123,32,"#ccafea",480);
    write(s.artist||"—",72,1190,45,"#fff",700,450);
    write(L("Больше всего заказов","Top requester"),568,1123,32,"#ccafea",480);
    write(s.top_user||"—",568,1190,45,"#fff",700,434);
    write("LUMA   /   "+L("МУЗЫКА ЭФИРА","STREAM SOUNDTRACK"),72,1300,24,"#b094dc",620);
    return canvas;
  }
  let showSongs=false,chosenStream=null;
  function showStream(data){
    const host=$("airtime"), sessions=data.sessions||[];
    host.replaceChildren();
    if(data.error)host.append(hint(data.error));
    if(data.streaming==null){
      host.append(section(heading("Luma Bridge"),hint(S?.bridge?.online?
        L("Обновите Bridge при закрытом OBS, чтобы Luma видела начало эфира.","Update Bridge with OBS closed to detect the stream."):
        L("Bridge сам определяет начало и конец эфира. Если он установлен, запустите OBS.","Bridge detects stream start and end. If installed, open OBS.")),
        S?.bridge?.online ? hint(L("Оставьте Luma открытой и перезапустите OBS после эфира.","Leave Luma open and restart OBS after your stream.")) :
          button(S?.bridge?.installed?L("Проверить Bridge","Check Bridge"):L("Установить Bridge","Install Bridge"),()=>bridgePrompt("history"))));
    }else if(!sessions.length){
      host.append(hint(data.streaming?L("Эфир идёт. Включите музыку.","Live. Start playing music."):L("После начала трансляции в OBS музыка появится здесь автоматически.","Music appears here automatically when you go live in OBS.")));
    }
    const s=sessions.find(x=>x.id===choiceId)||sessions[0];
    if(!s)return;
    chosenStream=s;
    const nav=pick(sessions.map(x=>[x.id,(x.ended==null?"● ":"")+stamp(x.started)]),s.id,id=>{choiceId=id;showStream(data);});
    nav.setAttribute("aria-label",L("Выбрать эфир","Select stream"));
    const instance=data.instance;
    const save=button(s.playlist_id ? L("Обновить плейлист","Update playlist"):L("Сохранить в плейлист","Save as playlist"),async()=>{
      save.disabled=true;
      const r=await cmd("airtime_save",{instance,session:s.id,name:L("Эфир · ","Stream · ")+stamp(s.started)});
      save.disabled=false;
      if(r.ok){
        toast(L("Треков добавлено · ","Tracks added · ")+r.added);
        s.playlist_id=r.id;showStream(data);
      }
    },"pbtn");
    save.disabled=!s.count;
    host.append(nav,hint([trackCount(s.count),duration(s.seconds),L("Заказов ","Requests ")+s.requests,L("За донаты ","Donations ")+s.donations].join(" · ")),
      h("div",{class:"stream-actions"},save,s.playlist_id?button(L("Открыть","Open"),()=>openPlaylist(s.playlist_id)):null,
        button(showSongs?"Luma Wrapped":L("Все треки","All tracks"),()=>{showSongs=!showSongs;showStream(data);})));
    if(!s.count)return;
    if(!showSongs){
      const cover=wrapped(s);
      const download=button(L("Сохранить PNG","Save PNG"),async()=>{
        download.disabled=true;
        try{
          const blob=await new Promise(resolve=>cover.toBlob(resolve,"image/png"));
          if(!blob)throw Error(L("Не удалось создать PNG","Could not render PNG"));
          const res=await fetch("/api/wrapped?instance="+instance+"&session="+encodeURIComponent(s.id),
            {method:"POST",headers:{"X-Luma":"1"},body:blob});
          if(!res.ok)throw Error(tr("Ошибка запроса ({0})",res.status));
          const r=await res.json();
          if(!r.ok)throw Error(r.error);
          result.textContent=r.path;
        }catch(e){toast(e.message);}finally{download.disabled=false;}
      },"pbtn");
      const result=hint("");
      host.append(h("div",{class:"wrapped-box"},cover,download,result));
    }else{
      const list=h("ul",{class:"list"});
      host.append(list);
      api("airtime_tracks",{instance,session:s.id}).then(r=>{
        if(!r.ok)return list.append(hint(r.error));
        if(s!==chosenStream)return;
        list.replaceChildren(...r.tracks.map((t,index)=>historyRow(t,{instance,session:s.id,index},[
          h("div",{class:"it"},h("div",{class:"t",text:t.title}),h("div",{class:"s",text:[t.artist,t.user,when(t.time)].filter(Boolean).join(" · ")})),
          h("small",{text:duration(t.seconds)})])));
      });
    }
  }
  async function history(force=false){
    $("hist-list").classList.toggle("hidden",air);
    $("airtime").classList.toggle("hidden",!air);
    $("air-tab").setAttribute("aria-pressed",String(air));
    $("orders-tab").setAttribute("aria-pressed",String(!air));
    if(!air||tab!=="hist"||S?.instance==null)return;
    const key=JSON.stringify([S.instance,S.airtime_rev,S.rev,S.bridge?.streaming,PanelI18n.lang]);
    if(key===airKey&&!force)return;
    airKey=key;
    const seq=++airRequest;
    const data=await api("airtime");
    if(seq!==airRequest||!air||data.instance!==S?.instance&&data.ok)return;
    if(!data.sessions)return $("airtime").replaceChildren(hint(data.error));
    showStream(data);
  }
  function state(s){
    const edit=edits.get("crossfade_seconds");
    if(s.crossfade_seconds!=null && s.crossfade_seconds!==prefs.crossfade_seconds && (!edit || edit.error)){
      prefs.crossfade_seconds=s.crossfade_seconds;
      badges();
      if(active("fade"))fadeTools($("extra-tools"));
    }
    if(air&&tab==="hist")history();
    if(active("duck"))duckLabel(s.ducking_status);
    showJam(s);
    if(studioLang!==PanelI18n.lang){
      studioLang=PanelI18n.lang;
      badges();
      graphChrome();
      if(sheet.open&&label(sheet.dataset.view)&&sheet.dataset.view!=="social")open(sheet.dataset.view);
    }
    if(active("fade")&&transitionKey(s)!==fadeKey)refreshFade($("extra-tools"));
    currentGraph(s);
  }
  function init(){
    $("mix-graph-toggle").onclick=()=>{
      graphOpen=!graphOpen;graphChrome();return currentGraph(S);
    };
    $("air-tab").onclick=()=>{air=true;return history(true);};
    $("orders-tab").onclick=()=>{air=false;history();return loadHistory();};
    $("users-tab").onclick=$("ban-viewers").onclick=()=>openSheet("viewers");
    for(const name of ["social","fade","duck"])$("open-"+name).onclick=()=>openSheet(name);
  }
  return {init,settings,state,currentGraph,readActive,clock,overlap,history,label,open,playlist,leavePlaylist,mixFacts,keyName,jam,waits,restrict,viewer,block,processing,drawCue,graphStatus};
})();

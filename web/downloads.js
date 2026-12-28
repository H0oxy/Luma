"use strict";

// The server bounds concurrent work and issues a single-use ticket per job.
const Downloads = (() => {
  const labels = {wait:"Ожидает",pause:"На паузе",check:"Проверяется",save:"Скачивается",done:"Готово",error:"Ошибка",skip:"Пропущено"};
  const storage = "luma-downloads-v1";
  let rows = [], active, folder, batch, customFolder = false, picking = false, qualityBox;
  // Persist display data only. Consent, folder grants and stream tickets
  // always require a new action after a reload.
  function remember() {
    try {
      localStorage.setItem(storage,JSON.stringify({
        batch,customFolder,format:$("dl-format").value,quality:qualityBox.value,
        rows:rows.map(({query,state,message,artist,title,url,duplicate,selected,restart}) =>
          ({query,state,message,artist,title,url,duplicate,selected,restart}))
      }));
    } catch {}
  }
  // An in-flight save owns its URL only for that run. A failed or removed
  // owner must not strand the other spelling in the saved queue.
  function releaseDuplicates() {
    const savedUrls = new Set(rows.filter(r=>r.state==="done").map(r=>r.url));
    for (const row of rows) {
      if (!row.duplicate || savedUrls.has(row.url)) continue;
      Object.assign(row,{state:row.restart?"pause":"wait",message:"",duplicate:false});
      render(row);
    }
  }
  function restore() {
    let data;
    try { data = JSON.parse(localStorage.getItem(storage)); } catch {}
    if (!Array.isArray(data?.rows) || !data.rows.length) return;
    batch=data.batch;
    customFolder=data.customFolder===true;
    $("dl-format").value = data.format==="mp4" ? "mp4" : "mp3";
    qualityBox.value = data.quality || "max";
    rows = data.rows.filter(r=>typeof r?.query==="string").map(r=>{
      const row = make(r.query);
      const {message,artist,title,url,duplicate,selected,restart} = r;
      const state=["done","error","skip"].includes(r.state) ? r.state : "pause";
      Object.assign(row,{state,message:state==="pause"?"":message,artist,title,url,duplicate,selected,restart});
      render(row);
      return row;
    });
    releaseDuplicates();
    $("dl-input").value = rows.map(r=>r.query).join("\n");
    $("dl-list").replaceChildren(...rows.map(r=>r.el));
    controls();
    progress();
  }
  function quality() {
    const box = h("select",{"aria-label":tr("Качество видео")},
      h("option",{value:"max",text:tr("Максимальное")}),
      ...[2160,1440,1080,720,480].map(n=>h("option",{value:n,text:tr("До {0}p",n)})));
    box.value = "max";
    return box;
  }
  const limit = box => box.value === "max" ? "max" : Number(box.value);
  const saved = r => (r.height ? r.height+"p · " : "")+tr("Сохранено в {0}",r.path);
  function entries(input) {
    const seen = new Set(), list = [];
    for (const part of input.split(/[\r\n;]+/)) {
      const q = part.trim().replace(/\s+/g," ");
      const key = /^(?:https?:\/\/|www\.|(?:youtu\.be|youtube\.com|soundcloud\.com)\/)/i.test(q) ? q : q.toLowerCase();
      if (q && !seen.has(key)) {
        list.push(q);
        seen.add(key);
      }
    }
    return list;
  }
  function controls() {
    const busy = !!active || picking;
    const needsFolder=customFolder && !folder;
    if (needsFolder) text("dl-path",tr("Выберите прежнюю папку"));
    for (const id of ["dl-input","dl-format","dl-folder","dl-consent"]) $(id).disabled = busy;
    qualityBox.disabled = busy;
    $("dl-quality").classList.toggle("hidden",$("dl-format").value !== "mp4");
    $("dl-start").disabled = busy || needsFolder || !$("dl-consent").checked || !entries($("dl-input").value).length ||
      (rows.length>0 && rows.every(r=>r.state==="done" || r.duplicate || r.restart || r.choices?.length));
    $("dl-start").classList.toggle("hidden",!!active);
    $("dl-cancel").classList.toggle("hidden",!active);
    $("dl-cancel").disabled = !!active?.cancelled;
    $("dl-pause").classList.toggle("hidden",!active);
    $("dl-pause").disabled = !!active?.cancelled;
    for (const row of rows) {
      row.retry.disabled = busy || needsFolder || !$("dl-consent").checked;
      for (const button of row.sources.children) button.disabled=row.retry.disabled;
    }
  }
  function render(row) {
    row.phase.className = "phase "+row.state;
    row.phase.textContent = tr(row.choices?.length?"Нужен выбор":labels[row.state]);
    row.detail.textContent = row.message || "";
    row.source.textContent = [row.artist,row.title,row.url].filter(Boolean).join(" · ");
    row.retry.textContent = tr(row.restart?"Начать заново":"Повторить");
    row.retry.classList.toggle("hidden",!["error","skip","pause"].includes(row.state) || row.duplicate || !!row.choices?.length);
    row.sources.replaceChildren(...(row.choices||[]).map(choice=>{
      const label=[choice.artist,choice.title,choice.official && tr("Официальный источник"),
        choice.views!=null && tr("Просмотров: {0}",choice.views),choice.url].filter(Boolean).join(" · ");
      return h("button",{class:"pill",text:label,title:tr("Подтвердить выбор"),disabled:!!active || !$("dl-consent").checked,
        onclick:()=>start(row,choice.url)});
    }));
  }
  function make(query) {
    const row = {query,state:"wait",phase:h("span"),source:h("small"),detail:h("small"),sources:h("div",{class:"sources"}),
      retry:h("button",{class:"pill",onclick:()=>start(row)})};
    row.el = h("li",{class:"between"},h("div",{class:"col"},row.phase,h("b",{text:query}),row.source,row.sources,row.detail),row.retry);
    render(row);
    return row;
  }
  function progress() {
    const done = rows.filter(r=>r.state==="done").length;
    const finished = rows.filter(r=>["done","skip","error"].includes(r.state)).length;
    const bar = $("dl-progress");
    bar.classList.toggle("hidden",!rows.length);
    bar.max = rows.length || 1;
    bar.value = finished;
    text("dl-summary",rows.length ? tr("Обработано {0} из {1} · сохранено {2}",finished,rows.length,done) : "");
  }
  function update(row,state,message="") {
    Object.assign(row,{state,message});
    render(row);
    progress();
    remember();
  }
  function stopped(row,queue) {
    update(row,queue.paused?"pause":"skip",queue.paused?"":tr("Загрузка отменена"));
  }
  async function processRow(row,job,queue,options) {
    const request = async(cmd,data) => {
      const result=await post("/api/cmd",{cmd,instance:queue.instance,job:job.id,batch,permitted:true,...options,...data});
      if (result.rateLimited) {
        queue.paused = queue.cancelled = true;
        result.error=tr("Источник ограничил запросы. Продолжите позже.");
      }
      if (Number.isInteger(result.limit)) queue.limit=Math.max(1,Math.min(4,result.limit));
      if (!queue.cancelled && result.ok && result.ticket) queue.pump();
      return result;
    };
    const cancelled = () => queue.cancelled || queue.instance !== S?.instance;
    update(row,"check");
    let result;
    for (let attempt=0;attempt<3;attempt++) {
      result = await request("download_check",{query:row.query,selected:row.selected});
      if (result.rateLimited) return update(row,"error",result.error);
      if (!result.retryable || attempt===2 || cancelled()) break;
      const delay = 2 ** (attempt+1);
      update(row,"check",tr("Сбой сети. Повтор через {0} с",delay));
      await new Promise(resolve=>{
        const timer = setTimeout(resolve,delay*1000);
        job.wake = () => {clearTimeout(timer); resolve();};
      });
      job.wake = null;
      if (cancelled()) break;
    }
    if (cancelled() || result.cancelled) return stopped(row,queue);
    const {url,title,artist,ticket,height} = result;
    Object.assign(row,{url,title,artist,choices:result.choices});
    if (!result.ok || !ticket || !url) {
      const hint = options.format==="mp3" ? tr("Можно указать ссылку SoundCloud с разрешённым автором скачиванием.") :
        tr("Укажите ссылку на видео с открытой лицензией.");
      const message = result.error || result.reason || tr("Не получилось");
      return update(row,result.skipped?"skip":"error",result.suggestLink ? message+" "+hint : message);
    }
    if (queue.seen.has(url)) {
      row.duplicate = true;
      return update(row,"skip",tr("Повтор ссылки"));
    }
    queue.seen.add(url);
    row.selected=url;
    update(row,"save",height ? height+"p" : "");
    const r = await request("download_save",{ticket,restart:!!row.restart,...(folder ? {folder} : {})});
    row.restart=!!r.restart;
    if (r.ok && r.path) return update(row,"done",saved(r));
    if (r.rateLimited) return update(row,"error",r.error);
    if (r.cancelled || cancelled()) return stopped(row,queue);
    update(row,"error",r.error || tr("Не получилось"));
  }
  async function start(retry,selected) {
    if (active || picking || !S || (customFolder && !folder) || !$("dl-consent").checked) return;
    if (!retry && !rows.length) {
      rows = entries($("dl-input").value).map(make);
      $("dl-list").replaceChildren(...rows.map(r=>r.el));
    }
    if (!rows.length) return;
    batch ||= crypto.randomUUID();
    const format = $("dl-format").value;
    const options = format==="mp4" ? {format,quality:limit(qualityBox)} : {format:"mp3"};
    const queue = active = {instance:S.instance,jobs:new Set(),limit:1,
      seen:new Set(rows.filter(r=>r.state==="done").map(r=>r.url))};
    const pending = retry ? [retry] : rows.filter(r=>r.state!=="done" && !r.duplicate && !r.restart && !r.choices?.length);
    if (selected) retry.selected=selected;
    for (const row of pending) {
      Object.assign(row,{state:"wait",message:"",choices:null});
      render(row);
    }
    controls();
    remember();
    try {
      await new Promise(resolve=>{
        let next=0;
        queue.pump=()=>{
          if (S?.instance!==queue.instance) queue.cancelled=true;
          if (queue.cancelled) {
            while (next<pending.length) {
              const row=pending[next++];
              row.state=queue.paused?"pause":"skip";
              row.message=queue.paused?"":tr("Загрузка отменена");
              render(row);
            }
          }
          while (next<pending.length && queue.jobs.size<queue.limit) {
            const job={id:crypto.randomUUID()+"-"+next};
            queue.jobs.add(job);
            const row=pending[next++];
            processRow(row,job,queue,options)
              .catch(()=>update(row,"error",tr("Не получилось")))
              .finally(()=>{queue.jobs.delete(job);queue.pump();});
          }
          if (!queue.jobs.size) resolve();
        };
        queue.pump();
      });
    } finally {
      active = null;
      releaseDuplicates();
      remember();
      controls();
      progress();
    }
  }
  async function stop(paused) {
    if (!active || active.cancelled) return;
    const queue=active;
    queue.paused=paused;
    queue.cancelled=true;
    controls();
    await Promise.all([...queue.jobs].map(async job=>{
      job.wake?.();
      const r=await post("/api/cmd",{cmd:"download_cancel",job:job.id,instance:queue.instance});
      if (!r.ok && active===queue) toast(r.error);
    }));
  }
  function reset() {
    if (active) {
      active.cancelled=true;
      for(const job of active.jobs) job.wake?.();
    }
    folder = null;
    $("dl-path").title = "";
    text("dl-path","Luma / Downloads");
    $("dl-consent").checked = false;
    controls();
  }
  async function pick() {
    if (!S || active || picking) return;
    picking = true;
    controls();
    const instance = S.instance;
    const r = await post("/api/cmd",{cmd:"download_folder",instance});
    if (instance === S?.instance && !r.cancelled) {
      if (r.ok && r.folder) {
        folder = r.folder;
        customFolder = true;
        $("dl-path").title = $("dl-path").textContent = r.path;
        remember();
      } else toast(r.error);
    }
    picking = false;
    controls();
  }
  function language() {
    const previous = qualityBox?.value || "max";
    qualityBox = quality();
    qualityBox.value = previous;
    $("dl-quality").replaceChildren(qualityBox);
    for (const row of rows) {
      row.retry.textContent = tr("Повторить");
      render(row);
    }
    controls();
    progress();
  }
  function init() {
    $("dl-consent").checked = false;
    $("dl-input").oninput = () => {
      $("dl-consent").checked = false;
      const previous=new Map(rows.map(r=>[r.query,r]));
      const input=entries($("dl-input").value);
      if (!input.length) {
        batch=null;
        if (!folder) {
          customFolder=false;
          text("dl-path","Luma / Downloads");
        }
      }
      rows=previous.size ? input.map(q=>previous.get(q)||make(q)) : [];
      releaseDuplicates();
      $("dl-list").replaceChildren(...rows.map(r=>r.el));
      remember();
      controls();
      progress();
    };
    $("dl-format").onchange = $("dl-consent").onchange = controls;
    $("dl-folder").onclick = pick;
    $("dl-start").onclick = () => start();
    $("dl-cancel").onclick = () => stop(false);
    $("dl-pause").onclick = () => stop(true);
    language();
    restore();
  }
  return {init,reset,language,quality,limit,saved};
})();

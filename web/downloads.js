"use strict";

// Only the active row owns a request. The server verifies each recording
// and keeps its signed streams behind a short-lived, single-use ticket.
const Downloads = (() => {
  const labels = {wait:"Ожидает",check:"Проверяется",save:"Скачивается",done:"Готово",error:"Ошибка",skip:"Пропущено"};
  const storage = "luma-downloads-v1";
  let rows = [], active, folder, picking = false, qualityBox;
  // Persist display data only. Consent, folder grants and stream tickets
  // always require a new action after a reload.
  function remember() {
    try {
      localStorage.setItem(storage,JSON.stringify({
        format:$("dl-format").value,quality:qualityBox.value,
        rows:rows.map(({query,state,message,artist,title,url,duplicate}) =>
          ({query,state,message,artist,title,url,duplicate}))
      }));
    } catch {}
  }
  function restore() {
    let data;
    try { data = JSON.parse(localStorage.getItem(storage)); } catch {}
    if (!Array.isArray(data?.rows) || !data.rows.length) return;
    $("dl-format").value = data.format==="mp4" ? "mp4" : "mp3";
    qualityBox.value = data.quality || "max";
    rows = data.rows.filter(r=>typeof r?.query==="string").map(r=>{
      const row = make(r.query);
      if (["done","error","skip"].includes(r.state)) {
        const {state,message,artist,title,url,duplicate} = r;
        Object.assign(row,{state,message,artist,title,url,duplicate});
        render(row);
      }
      return row;
    });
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
    for (const id of ["dl-input","dl-format","dl-folder","dl-consent"]) $(id).disabled = busy;
    qualityBox.disabled = busy;
    $("dl-quality").classList.toggle("hidden",$("dl-format").value !== "mp4");
    $("dl-start").disabled = busy || !$("dl-consent").checked || !entries($("dl-input").value).length ||
      (rows.length>0 && rows.every(r=>r.state==="done" || r.duplicate));
    $("dl-start").classList.toggle("hidden",!!active);
    $("dl-cancel").classList.toggle("hidden",!active);
    $("dl-cancel").disabled = !!active?.cancelled;
    for (const row of rows) row.retry.disabled = busy || !$("dl-consent").checked;
  }
  function render(row) {
    row.phase.className = "phase "+row.state;
    row.phase.textContent = tr(labels[row.state]);
    row.detail.textContent = row.message || "";
    row.source.textContent = [row.artist,row.title,row.url].filter(Boolean).join(" · ");
    row.retry.classList.toggle("hidden",!["error","skip"].includes(row.state) || row.duplicate);
  }
  function make(query) {
    const row = {query,state:"wait",phase:h("span"),source:h("small"),detail:h("small"),
      retry:h("button",{class:"pill",text:tr("Повторить"),onclick:()=>start(row)})};
    row.el = h("li",{class:"between"},h("div",{class:"col"},row.phase,h("b",{text:query}),row.source,row.detail),row.retry);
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
  async function processRow(row,job,options,seen) {
    const request = (cmd,data) => post("/api/cmd",{cmd,instance:job.instance,job:job.id,permitted:true,...options,...data});
    const cancelled = () => job.cancelled || job.instance !== S?.instance;
    update(row,"check");
    let result;
    for (let attempt=0;attempt<3;attempt++) {
      result = await request("download_check",{query:row.query});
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
    if (cancelled() || result.cancelled) return update(row,"skip",tr("Загрузка отменена"));
    const {url,title,artist,ticket,height} = result;
    Object.assign(row,{url,title,artist});
    if (!result.ok || !ticket || !url) {
      const hint = options.format==="mp3" ? tr("Можно указать ссылку SoundCloud с разрешённым автором скачиванием.") :
        tr("Укажите ссылку на видео с открытой лицензией.");
      const message = result.error || result.reason || tr("Не получилось");
      return update(row,result.skipped?"skip":"error",result.suggestLink ? message+" "+hint : message);
    }
    if (seen.has(url)) {
      row.duplicate = true;
      return update(row,"skip",tr("Повтор ссылки"));
    }
    seen.add(url);
    update(row,"save",height ? height+"p" : "");
    const r = await request("download_save",{ticket,...(folder ? {folder} : {})});
    if (r.ok && r.path) return update(row,"done",saved(r));
    if (r.cancelled || cancelled()) return update(row,"skip",tr("Загрузка отменена"));
    update(row,"error",r.error || tr("Не получилось"));
  }
  async function start(retry) {
    if (active || picking || !S || !$("dl-consent").checked) return;
    if (!retry && !rows.length) {
      rows = entries($("dl-input").value).map(make);
      $("dl-list").replaceChildren(...rows.map(r=>r.el));
    }
    if (!rows.length) return;
    const format = $("dl-format").value;
    const options = format==="mp4" ? {format,quality:limit(qualityBox)} : {format:"mp3"};
    const job = active = {instance:S.instance,id:crypto.randomUUID()};
    const seen = new Set(rows.filter(r=>r.state==="done").map(r=>r.url));
    const pending = retry ? [retry] : rows.filter(r=>r.state!=="done" && !r.duplicate);
    for (const row of pending) {
      Object.assign(row,{state:"wait",message:"",url:null,title:null,artist:null});
      render(row);
    }
    controls();
    try {
      for (const row of pending) {
        if (job.cancelled || S?.instance !== job.instance) update(row,"skip",tr("Загрузка отменена"));
        else await processRow(row,job,options,seen);
      }
    } finally {
      active = null;
      controls();
      progress();
    }
  }
  function reset() {
    if (active) active.cancelled = true;
    active?.wake?.();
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
        $("dl-path").title = $("dl-path").textContent = r.path;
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
      const completed = new Map(rows.filter(r=>r.state==="done").map(r=>[r.query,r]));
      rows = completed.size ? entries($("dl-input").value).map(q=>completed.get(q) || make(q)) : [];
      $("dl-list").replaceChildren(...rows.map(r=>r.el));
      remember();
      controls();
      progress();
    };
    $("dl-format").onchange = $("dl-consent").onchange = controls;
    $("dl-folder").onclick = pick;
    $("dl-start").onclick = () => start();
    $("dl-cancel").onclick = async () => {
      if (!active || active.cancelled) return;
      const job = active;
      job.cancelled = true;
      job.wake?.();
      controls();
      const r = await post("/api/cmd",{cmd:"download_cancel",job:job.id,instance:job.instance});
      if (!r.ok && active === job) toast(r.error);
    };
    language();
    restore();
  }
  return {init,reset,language,quality,limit,saved};
})();

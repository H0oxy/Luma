"use strict";

// The server selects recordings for both catalogues and owns the shared import job.
const Spotify = (() => {
  const request = (instance, action, data, service = "spotify") =>
    post("/api/cmd", {cmd:service+"_"+action, instance, ...data});
  const lanes = [];
  const L = (ru,en) => PanelI18n.lang==="en" ? en : ru;
  const mixLimit = 1024*1024;
  let authRevision = 0, authTimer, retryHint, task, parked, finishedJob;
  const visible = (el, yes) => el.classList.toggle("hidden", !yes);
  function message(el, format, tone = "") {
    el.className = "status " + tone;
    statusText(el,format);
  }

  function connections(settings) {
    for (const service of ["spotify","yandex"])
      visible($(service+"-ready"),!!settings[service+"_connected"]);
  }

  let provider = "spotify";
  const yandexLink = /^https?:\/\/music\.yandex\.(?:ru|com|kz|by|uz|com\.tr)(?:[/?#]|$)/i;
  const spotifyLink = /^(?:spotify:|https?:\/\/(?:open\.spotify\.com|spotify\.link|spoti\.fi)(?:[/?#]|$))/i;
  const dialogOpen = () => !!$("spotify-login").open;
  let translatePicker;
  function language() {
    if (dialogOpen()) destinations();
    translatePicker?.();
    task?.translate?.();
    parked?.translate?.();
  }

  const serviceName = service => service === "link" ? L("Плейлист по ссылке","Playlist link") :
    service === "yandex" ? tr("Яндекс Музыка") : "Spotify";
  const serviceIcon = service => service === "link" ? "note" : service === "yandex" ? "yandex-music" : "spotify";

  function destinations(reset = false) {
    const lists = lib?.lists || [];
    for (const id of ["import-target","import-link-target"]) {
      const field = $(id);
      const selected = reset ? "" : field.value;
      field.replaceChildren(h("option",{value:"",text:tr("Новый плейлист")}),
        ...lists.map(p => h("option",{value:p.id,text:p.name})));
      if (selected && !lists.some(p => p.id === selected)) {
        field.append(h("option",{value:selected,text:tr("Плейлист удалён"),disabled:true}));
      }
      if (typeof HTMLSelectedContentElement !== "undefined")
        field.prepend(h("button",{type:"button"},h("selectedcontent")));
      field.value = selected;
      field.title = field.selectedOptions?.[0]?.textContent || "";
    }
  }

  function libraryChanged() {
    if (dialogOpen() && !task?.dialog) destinations();
  }

  function selectProvider(next) {
    clearAccount();
    provider = next;
    visible($("import-job"),false);
    visible($("import-picker"),true);
    destinations(!dialogOpen());
    for (const service of ["spotify","yandex"]) {
      const button = $("import-"+service);
      button.classList.toggle("on",service === provider);
      button.setAttribute("aria-pressed",String(service === provider));
    }
  }

  function switchAccount(next,link) {
    if (task?.dialog) return showJob();
    selectProvider(next);
    if (link) {
      $("import-url").value = link;
      $("import-by-link").open = true;
    }
    return account();
  }

  function tokenFrom(value) {
    if (!value.includes("://")) return value;
    try {
      const url = new URL(value);
      if (url.origin === "https://music.yandex.ru")
        return new URLSearchParams(url.hash.slice(1)).get("access_token") || "";
    } catch {}
    return "";
  }

  async function account(action = "status") {
    const instance = S?.instance;
    if (instance == null) return;
    const service = provider, ya = service === "yandex";
    const field = $(ya ? "yandex-token" : "spotify-id"), submit = $(provider+"-connect");
    const dialog = $("spotify-login"), status = $("spotify-status"), logout = $("spotify-disconnect");
    const value = field.value.trim();
    if (action === "login" && !value) return field.focus();
    if (!dialog.open) dialog.showModal();
    const rev = ++authRevision;
    clearTimeout(authTimer);
    visible($("import-retry"),false);
    translatePicker = null;
    visible($("import-library"),false);
    submit.disabled = logout.disabled = true;
    const current = () => rev === authRevision && provider === service && S?.instance === instance && dialogOpen();
    const call = (action, data) => request(instance,action,data,service);
    const credentials = action !== "login" ? {} : ya ? {token:tokenFrom(value)} : {client_id:value};
    if (ya) field.value = "";
    message(status,() => action === "login" ? tr("Подключаю…") : "");
    let r = await call(action,credentials);
    if (!current()) return;
    if (action !== "status" && r.ok) {
      field.value = "";
      r = await call("status");
      if (!current()) return;
    }
    submit.disabled = logout.disabled = false;
    if (!r.ok) {
      visible($("import-retry"),true);
      return message(status,() => r.error || tr("Не получилось"),"err");
    }
    if (!task && r.import_job && !r.import_job.paused && r.import_job.job !== finishedJob?.job) return restore(r.import_job);
    if (!$("import-url").value) $("import-by-link").open = !r.connected && !r.pending;
    visible($(provider+"-ready"),r.connected);
    visible($("import-ready"),r.connected && !r.pending && !r.error);
    visible($(provider+"-setup"), !r.connected && !r.pending);
    visible(logout, r.connected || r.pending);
    if (!ya) {
      text("spotify-redirect",r.redirect_uri || "");
      if (!field.value && !r.pending && !r.connected) field.value = r.client_id || "";
    }
    logout.onclick = () => current() && account(r.pending ? "cancel_login" : "logout");
    statusText(logout,() => r.pending ? tr("Отменить вход") : tr("Отключить"));
    message(status,() => r.error || (r.pending ? tr("Подтвердите доступ в браузере.")
      : ""), r.error ? "err" : "");
    if (r.connected && !r.pending && retryHint) {
      retryHint();
      retryHint = null;
    }
    if (r.pending) authTimer = setTimeout(() => account(),1500);
    if (!r.connected || r.pending) return;
    const lists = $("import-lists"), more = $("lists-more"), feedback = $("library-feedback");
    lists.replaceChildren();
    visible($("import-library"),true);
    visible(more,false);
    const upgrade = !ya && r.library_access === false;
    visible($("import-liked"),!upgrade);
    visible($("spotify-upgrade"),upgrade);
    $("spotify-upgrade").onclick = () => {
      if (!current() || !upgrade) return;
      field.value = r.client_id;
      return account("login");
    };
    const all = $("import-all"), merge = $("import-merge"), actionButton = $("import-selected");
    const choices = new Map(), counts = new Map();
    function showCount(el, count) {
      counts.set(el,count);
      el.textContent = tr("{0} тр.",count);
    }
    translatePicker = () => {
      for (const [el,count] of counts) showCount(el,count);
      update();
    };
    text("liked-count","");
    let loading = true;
    all.checked = merge.checked = false;
    function selected() {
      return Array.from(choices).filter(([,box]) => box.checked).map(([url]) => url);
    }
    function update() {
      const count = selected().length;
      all.disabled = loading || choices.size === 0;
      all.checked = count > 0 && count === choices.size;
      all.indeterminate = count > 0 && count < choices.size;
      actionButton.disabled = count === 0;
      if (count !== 1) $("import-target").value = "";
      visible($("import-single"),count === 1 && !merge.checked);
      visible($("import-mode"),count > 0 && (count > 1 || merge.checked));
      text("import-mode",merge.checked ? tr("Будет создан плейлист «{0}»",serviceName(service))
        : tr("Каждый плейлист сохранится отдельно со своим названием"));
      actionButton.textContent = count ? tr("Импортировать ({0})",count) : tr("Импортировать");
    }
    function choice(url,box) {
      box.checked = false;
      box.onchange = update;
      choices.set(url,box);
    }
    if (!upgrade) choice(ya ? "https://music.yandex.ru/collection/tracks" : "https://open.spotify.com/collection/tracks",$("liked-check"));
    merge.onchange = update;
    all.onchange = () => {
      for (const box of choices.values()) box.checked = all.checked;
      update();
    };
    actionButton.onclick = () => {
      const urls = selected();
      if (current() && urls.length) return importFromDialog(urls[0],urls,merge.checked);
    };
    update();
    async function page(offset) {
      if (!current()) return;
      loading = true;
      update();
      more.disabled = true;
      message(feedback,() => tr("Загрузка…"));
      const data = await call("library",{offset});
      if (!current()) return;
      more.disabled = false;
      if (data.login_required) return account();
      if (!data.ok || (data.service && data.service !== service)) {
        loading = false;
        update();
        more.onclick = () => page(offset);
        visible(more,true);
        return message(feedback,() => data.error || tr("Не удалось загрузить список. Повторите попытку."),"err");
      }
      if (offset === 0 && Number.isInteger(data.liked_count))
        showCount($("liked-count"),data.liked_count);
      for (const row of data.lists || []) {
        const valid = ya ? yandexLink.test(row.url) : spotifyLink.test(row.url);
        if (!valid || choices.has(row.url) || (ya && row.count === 0)) continue;
        const box = h("input",{type:"checkbox"});
        choice(row.url,box);
        const count = Number.isInteger(row.count) ? h("small") : null;
        if (count) showCount(count,row.count);
        lists.append(h("label",{class:"catalog-list",title:row.title},box,icon("note"),h("span",{text:row.title}),count));
      }
      update();
      visible(more,false);
      if (Number.isInteger(data.next) && data.next > offset) return page(data.next);
      loading = false;
      update();
      message(feedback,() => data.partial ? tr("Не все сохранённые плейлисты загрузились.") : "");
    }
    await page(0);
  }

  function compact(entry, data = {}) {
    const strip = $("import-strip");
    const page = data.collections > 1 ? " · "+Math.min(data.finished + 1,data.collections)+"/"+data.collections : "";
    const song = data.error || data.current || (data.total ? data.title : "") || tr("Загружаю список треков…");
    const heading = data.resumable ? L("Продолжить импорт","Resume import") : tr("Импорт");
    const now = data.resumable ? data.name || data.result?.error || song : song;
    text("import-strip-label",heading+" · "+serviceName(entry.service)+page);
    text("import-strip-song",now);
    $("import-strip-song").title = now;
    const count = data.saved ?? data.processed;
    text("import-strip-count",data.total ? count+" / "+data.total : "");
    const bar = $("import-strip-meter");
    if (data.total) {
      bar.max = data.total;
      bar.value = count;
    } else {
      bar.removeAttribute?.("value");
    }
    visible(strip,!dialogOpen());
  }

  // The final publication wakes the dock. Read its receipt immediately
  // instead of waiting for the next progress timer. A missing job alone
  // never implies success or triggers another import.
  function restore(job) {
    if (task?.checkReceipt && (job?.job !== task.job || job.paused))
      return task.checkReceipt();
    if (parked && !job?.job && !task) {
      parked = null;
      visible($("import-strip"),false);
    }
    if (!job?.job || task || finishedJob?.job === job.job || S?.instance == null) return;
    if (job.paused && ((parked?.job === job.job && parked.attempt === job.attempt) || dialogOpen())) return;
    const entry = {instance:S.instance,service:job.service,job:job.job,attempt:job.attempt,dialog:true};
    beginDialog(entry,dialogOpen());
    return follow(entry);
  }

  function clearLink(input,origin) {
    if (input && origin === viewPl && $("pl-url").value.trim() === input) $("pl-url").value = "";
  }

  function watch(reply,input,origin,instance) {
    if (instance !== S?.instance) return;
    // The state stream can deliver this job, even its receipt, before pl_add returns.
    const attached = task || parked;
    if (attached?.job === reply.job) {
      Object.assign(attached,{input,origin,collection:true});
      return;
    }
    if (task) return;
    if (finishedJob?.job === reply.job) {
      if (finishedJob.saved) clearLink(input,origin);
      return;
    }
    const entry = {instance,input,origin,service:reply.service,job:reply.job,attempt:reply.attempt,dialog:true,collection:true};
    beginDialog(entry,false);
    return follow(entry);
  }

  function showJob() {
    visible($("import-strip"),false);
    visible($("import-picker"),false);
    visible($("import-job"),true);
    const dialog = $("spotify-login");
    if (!dialog.open) dialog.showModal();
    dialog.scrollTop = 0;
  }

  function beginDialog(entry,open = true) {
    ++authRevision;
    clearTimeout(authTimer);
    $("yandex-token").value = "";
    task = entry;
    parked = null;
    visible($("import-live"),false);
    visible($("import-recovery"),false);
    message($("import-summary"),() => "");
    $("import-results").replaceChildren();
    visible($("import-again"),false);
    $("import-progress").replaceChildren(h("progress",{"aria-label":tr("Импорт плейлиста")}));
    visible($("import-progress"),true);
    const mark = serviceIcon(entry.service);
    $("import-job-title").replaceChildren(icon(mark),serviceName(entry.service));
    $("import-strip-mark").replaceChildren(icon(mark));
    if (open) showJob();
    compact(entry);
  }

  function finishDialog(entry,reply,result) {
    visible($("import-strip"),false);
    visible($("import-live"),false);
    visible($("import-recovery"),false);
    const rows = reply.reports || [{...result,skipped:reply.skipped || 0}];
    const saved = rows.filter(row => row.ok && row.added > 0).length;
    if (reply.done) finishedJob = {job:entry.job,saved};
    const complete = result.ok && (result.kept || saved === rows.length || !!entry.destination);
    const summary = () => result.kept ? L("Сохранённые треки остались в плейлисте.","Saved tracks are still in the playlist.") : reply.reports
      ? (result.error ? result.error+" " : "") + tr("Сохранено плейлистов — {0} из {1}",saved,reply.collections)
      : result.error || (saved ? tr("Импорт завершён") : tr("Новых треков нет"));
    if (saved) {
      tick();
      clearLink(entry.input,entry.origin);
    }
    if (!dialogOpen()) {
      const name = !reply.reports && saved && result.name ? " · "+result.name : "";
      const count = reply.saved != null && !reply.reports && !result.kept ? " · "+savedCount(reply) : "";
      const extra = (result.truncated ? " · "+tr("Обработаны только первые 500 треков. ") : "")
        + (result.filling ? tr(". Названия {0} треков подтянутся в фоне",result.filling) : "");
      return toast(summary()+name+count+extra);
    }
    message($("import-summary"),summary,complete ? "ok" : "err");
    renderReports(entry,reply,rows);
    visible($("import-again"),true);
  }

  function renderReports(entry,reply,rows) {
    const results = $("import-results");
    results.replaceChildren();
    for (const [index,row] of rows.entries()) {
      if ((!reply.reports && !row.ok) || row.kept) continue;
      const title = row.name || row.title || tr("Плейлист {0} из {1}",index+1,rows.length);
      const open = () => {
        if (S?.instance !== entry.instance) return;
        $("spotify-login").close();
        return openPlaylist(row.pid);
      };
      const duplicates = row.found - row.added - (row.banned || 0);
      const detail = row.error || tr("Добавлено {0} из {1}",row.added,(row.found ?? row.added) + (row.skipped || 0))
        + (duplicates > 0 ? tr(", {0} уже были",duplicates) : "")
        + (row.banned ? tr(", {0} в чёрном списке",row.banned) : "")
        + (row.truncated ? " · "+tr("Обработаны только первые 500 треков. ") : "")
        + (row.filling ? tr(". Названия {0} треков подтянутся в фоне",row.filling) : "")
        + (row.mix_pairs != null ? " · "+L("Пар с разметкой Mix — ","Pairs with Mix timing — ")+row.mix_pairs : "")
        + (row.public_card ? " · "+tr("В открытой карточке может быть только часть списка. ") : "");
      results.append(h("li",{},row.pid ? h("button",{onclick:open},title,icon("right")) : title,
        h("small",{class:row.ok ? "" : "err",text:detail})));
    }
  }

  async function importFromDialog(raw,urls,merge = false) {
    const feedback = $("import-feedback"), field = $("import-url");
    const instance = S?.instance;
    if (task || lanes[0].submit.disabled) {
      feedback.scrollIntoView?.({block:"nearest"});
      return message(feedback,() => tr("Импорт уже идёт."));
    }
    const url = trackUrl(raw.trim()) || raw.trim();
    if ((!spotifyLink.test(url) && !yandexLink.test(url)) || /access_token=/i.test(url)) {
      field.focus();
      return message(feedback,() => tr("Вставьте ссылку на плейлист Spotify или Яндекс Музыки."),"err");
    }
    if (instance == null) return;
    const service = yandexLink.test(url) ? "yandex" : "spotify";
    const destination = merge || urls?.length > 1 ? null : $(urls ? "import-target" : "import-link-target").value || null;
    if (destination && !lib?.lists.some(p => p.id === destination)) {
      return message(feedback,() => tr("Плейлист удалён. Выберите другой."),"err");
    }
    const entry = {instance,service,destination,dialog:true,input:urls ? null : url,origin:viewPl};
    beginDialog(entry);
    const r = urls?.length > 1
      ? await request(instance,"batch",{urls,merge},service)
      : await request(instance,"import",{url,destination,merge},service);
    if (task !== entry || instance !== S?.instance) return;
    if (r.ok && r.job) return follow({...entry,job:r.job,collection:r.collection});
    task = null;
    visible($("import-progress"),false);
    if (r.login_required && dialogOpen()) {
      await switchAccount(service,url);
      if (dialogOpen() && provider === service) message(feedback,() => r.error,"err");
      return;
    }
    finishDialog(entry,r,r);
  }

  async function pasteLink() {
    const rev = authRevision, field = $("import-url");
    let raw;
    try { raw = await navigator.clipboard.readText(); } catch {}
    if (rev !== authRevision || !dialogOpen()) return;
    if (raw) return importFromDialog(raw);
    field.focus();
    message($("import-feedback"),() => tr("Вставьте ссылку в поле с помощью Ctrl+V."));
  }

  async function copy(element) {
    const status = $("spotify-status");
    try {
      await navigator.clipboard.writeText(element.textContent.trim());
      message(status,() => tr("Скопировано"),"ok");
    } catch {
      const range = document.createRange();
      range.selectNodeContents(element);
      getSelection().removeAllRanges();
      getSelection().addRange(range);
      message(status,() => tr("Скопируйте выделенный текст с помощью Ctrl+C."));
    }
  }

  function lane(queue) {
    const prefix = queue ? "q" : "pl", input = $(prefix+"-url"), found = $(prefix+"-found");
    const area = {
      queue, input, found, active:false, status:$(prefix+"-status"),
      submit:$(queue ? "q-submit" : "pl-add"), progress:$(prefix+"-progress")
    };
    const buttons = [];
    area.select = active => {
      if (active !== area.active) {
        area.active = active;
        found.replaceChildren();
        message(area.status,() => "");
      }
      for (const [index,btn] of buttons.entries()) {
        const on = (active === true) === (index === 1);
        btn.classList.toggle("on",on);
        btn.setAttribute("aria-pressed",String(on));
      }
    };
    if (!queue) {
      // A pasted link selects its own service. Keep desktop Mix files usable
      // by dropping one onto the same field, without a separate file picker.
      input.ondragover = e => { if (e.dataTransfer?.types.includes("Files")) e.preventDefault(); };
      input.ondrop = async e => {
        const file = e.dataTransfer?.files[0];
        if (!file) return;
        e.preventDefault();
        const pid = viewPl, instance = S?.instance;
        if (area.submit.disabled || task || !pid) return;
        let data;
        try {
          if (file.size <= mixLimit) data = await file.text();
        } catch {}
        if (pid !== viewPl || instance !== S?.instance || area.submit.disabled || task) return;
        area.select(true);
        await importMix(area,data,null);
      };
      return area;
    }
    const youtube = h("button",{text:"YouTube"}), spotify = h("button",{text:"Spotify"});
    buttons.push(youtube,spotify);
    $("q-sources").append(h("div",{class:"segment",role:"group","aria-label":tr("Где искать")},youtube,spotify));
    youtube.onclick = () => { if (!area.submit.disabled) area.select(false); input.focus(); };
    spotify.onclick = async () => {
      if (area.submit.disabled) return;
      area.select(true);
      input.focus();
      // Recover a still-running import after reopening the dock.
      const instance = S?.instance;
      if (task || instance == null) return;
      const r = await request(instance,"progress");
      if (instance === S?.instance && !task && r.ok && r.job && !r.done && !r.dialog)
        follow({instance,area:lanes[+r.queue],pid:r.id,job:r.job});
    };
    area.select(false);
    return area;
  }

  function searchOption(query) {
    const area = lanes[0], pid = viewPl, instance = S?.instance;
    return h("button",{class:"gbtn",onclick:() => {
      if (pid !== viewPl || instance !== S?.instance || area.input.value.trim() !== query) return;
      area.select(true);
      return start(area,query,null);
    }},icon("spotify"),tr("Найти в Spotify"));
  }

  function init() {
    lanes.push(lane(false),lane(true));
    $("pl-import-open").onclick = () => switchAccount(provider);
    $("lists-import").onclick = () => switchAccount(provider);
    for (const service of ["spotify","yandex"]) {
      $(service+"-settings").onclick = () => switchAccount(service);
      $("import-"+service).onclick = () => {
        if (service !== provider || !dialogOpen()) return switchAccount(service);
      };
    }
    $("import-again").onclick = () => {
      $("import-url").value = "";
      return switchAccount(provider);
    };
    $("import-paste").onclick = pasteLink;
    $("import-link").onclick = () => importFromDialog($("import-url").value);
    $("import-url").onkeydown = e => { if (e.key === "Enter") $("import-link").click(); };
    $("spotify-close").onclick = () => $("spotify-login").close();
    $("import-strip").onclick = () => { if (task?.dialog || parked) showJob(); };
    $("spotify-login").addEventListener("close",() => {
      if (dialogOpen()) return;
      clearAccount();
      visible($("import-strip"),!!task?.dialog || !!parked);
    });
    // Open setup links in the system browser, including from the OBS dock.
    for (const [service,action] of [["spotify","dashboard"],["yandex","guide"],["yandex","authorize"]]) {
      $(service+"-"+action).onclick = async e => {
        e.preventDefault();
        const r = await request(S.instance,action,{},service);
        if (!r.ok) message($("spotify-status"),() => r.error,"err");
      };
    }
    $("spotify-connect").onclick = $("yandex-connect").onclick = () => account("login");
    $("yandex-token").onkeydown = e => { if (e.key === "Enter" && !$("yandex-connect").disabled) account("login"); };
    $("import-retry").onclick = () => account();
    for (const id of ["import-target","import-link-target"]) {
      const field = $(id);
      field.onchange = () => { field.title = field.selectedOptions?.[0]?.textContent || ""; };
    }
    $("spotify-id").onkeydown = e => { if (e.key === "Enter" && !$("spotify-connect").disabled) account("login"); };
    $("spotify-copy").onclick = () => copy($("spotify-redirect"));
    for (const id of ["copy-name","copy-description"]) $(id).onclick = () => copy($(id));
  }
  function clearAccount() {
    ++authRevision;
    retryHint = null;
    translatePicker = null;
    visible($("import-retry"),false);
    clearTimeout(authTimer);
    $("spotify-id").value = $("yandex-token").value = "";
    if (!dialogOpen()) {
      $("import-url").value = "";
      $("import-by-link").open = true;
    }
    $("import-lists").replaceChildren();
    visible($("import-library"),false);
    visible($("yandex-setup"),false);
    visible($("import-ready"),false);
    message($("import-feedback"),() => "");
    visible($("spotify-setup"),false);
    visible($("spotify-disconnect"),false);
    message($("spotify-status"),() => "");
  }
  function reset() {
    if ($("spotify-login").open) $("spotify-login").close();
    clearAccount();
    connections({});
    clearTimeout(task?.timer);
    task = null;
    parked = null;
    finishedJob = null;
    visible($("import-strip"),false);
    for (const area of lanes) {
      area.select(false);
      area.submit.disabled = false;
      visible(area.progress,false);
    }
  }

  function isTrack(link) {
    if (/^spotify:track:[a-z0-9]{22}$/i.test(link)) return true;
    try {
      const url = new URL(link);
      return url.hostname === "open.spotify.com"
        && /^\/(?:(?:intl-[^/]+|embed)\/)?track\/[a-z0-9]{22}\/?$/i.test(url.pathname);
    } catch { return false; }
  }

  // A pasted link takes precedence over the current catalogue. Rust validates
  // the exact domain, resource type and ID, and strips share parameters.
  function submit(input,url,queue) {
    const area = lanes[+queue];
    if (input.startsWith("{") && input.includes('"luma-mix-v1"')) {
      area.select(true);
      return importMix(area,input,input);
    }
    if (/^spotify:/i.test(input)) url = input;
    if (url) {
      const spotify = spotifyLink.test(url), yandex = yandexLink.test(url);
      area.select(yandex ? "yandex" : spotify);
      if (!spotify && !yandex) return;
      if (!queue && !task && (yandex || !isTrack(url))) {
        return switchAccount(yandex ? "yandex" : "spotify",url);
      }
    } else if (!queue || area.active !== true) { area.select(false); return; }
    return start(area,input,url);
  }

  async function importMix(area,data,input) {
    if (area.queue) return message(area.status,() => L("Откройте плейлист для импорта микса.","Open a playlist to import a mix."),"err");
    let mix;
    try {
      if (data?.length<=mixLimit) mix=JSON.parse(data);
    } catch {}
    if (mix?.format!=="luma-mix-v1" || !Array.isArray(mix.tracks) || mix.tracks.length>2000)
      return message(area.status,()=>L("Нужен файл Luma Mix до 1 МБ и 2000 треков.","Choose a Luma Mix file up to 1 MB and 2000 tracks."),"err");
    return start(area,input,null,null,mix);
  }

  async function start(area,input,url,button,mix) {
    const {queue,found,status} = area, pid = viewPl, instance = S?.instance;
    const revision = authRevision;
    const service = yandexLink.test(url) ? "yandex" : "spotify";
    if (instance == null || area.submit.disabled) return;
    if (task && (url || mix)) return message(status,() => tr("Импорт уже идёт."));
    if (!button) found.replaceChildren();
    area.submit.disabled = true;
    if (button) button.disabled = true;
    message(status,() => url || mix ? tr("Подбираю записи…") : tr("Ищу «{0}»…",input));
    const r = mix ? await request(instance,"import",{mix,id:pid})
      : url ? await request(instance,"import",{url,queue,...(queue ? {} : {id:pid})},service)
      : await request(instance,"search",{q:input});
    if (instance !== S?.instance) return;
    area.submit.disabled = false;
    if (button) button.disabled = false;
    if (r.ok && r.job && r.collection) {
      message(status,() => "");
      return watch(r,input,pid,instance);
    }
    if (r.ok && r.job) return follow({instance,area,pid,job:r.job,input,button});
    if (!area.active || (!queue && pid !== viewPl)) return;
    if (input!=null && area.input.value.trim() !== input) return message(status,() => "");
    if (!r.ok) {
      message(status,() => r.error || tr("Не получилось"),"err");
      if (r.login_required || r.open_search) {
        if (url && (revision !== authRevision || dialogOpen())) return;
        if (url) selectProvider(service);
        if (url && r.login_required && service==="spotify") retryHint = () => {
          if (instance === S?.instance && area.active && (queue || pid === viewPl) && area.input.value.trim() === input)
            message(status,() => tr("Spotify подключён. Нажмите «+» ещё раз."),"ok");
        };
        if (url) await account();
        else {
          message(status,() => (r.open_search ? r.error+" " : "") +
            tr("Скопируйте ссылку в Spotify и вставьте её сюда."),r.open_search ? "err" : "");
          visible(found,true);
          found.replaceChildren(h("li",{class:"next"},
            h("button",{class:"gbtn",onclick:async () => {
              if (instance !== S?.instance || area.input.value.trim() !== input) return;
              const result = await request(instance,"open_search",{q:input});
              if (!result.ok) message(status,() => result.error,"err");
            }},tr("Найти в Spotify"),icon("open")),
            ...(r.login_required ? [h("button",{class:"gbtn",onclick:() => switchAccount("spotify")},tr("Искать внутри Luma"))] : [])));
        }
      }
      return;
    }
    if (!r.results?.length) return message(status,() => tr("В Spotify ничего не найдено."));
    message(status,() => queue ? tr("Выберите трек для очереди") : tr("Выберите трек для плейлиста"));
    visible(found,true);
    found.replaceChildren(...r.results.map(song => {
      const add = h("button",{class:"mini","aria-label":tr(queue ? "В очередь" : "В плейлист")+" · "+song.title},icon("plus"));
      const play = h("button",{class:"spotify-link"}, "Spotify",icon("open"));
      const valid = () => instance === S?.instance && (queue || pid === viewPl) && area.active;
      play.onclick = async () => {
        if (!valid()) return;
        const reply = await request(instance,"open",{id:song.id});
        if (!reply.ok && valid()) message(status,() => reply.error,"err");
      };
      add.onclick = () => valid() && start(area,input,song.url,add);
      return resultRow({title:song.title,artist:song.artists.join(", "),duration:song.seconds},add,play);
    }),h("li",{class:"next"},h("button",{class:"gbtn",onclick:() => visible(found,false)},icon("x"),tr("Скрыть"))));
  }

  function savedCount(r) {
    let label = L("Сохранено ","Saved ")+r.saved+(r.total ? L(" из "," of ")+r.total : "");
    if (r.failed) label += L(" · Ошибок — "," · Errors — ")+r.failed;
    if (r.blocked) label += tr(", {0} в чёрном списке",r.blocked);
    return label;
  }

  function showSaved(entry,r) {
    const show = !!r.pid && r.saved != null;
    visible($("import-live"),show);
    if (!show) return;
    const open = $("import-open"), rows = $("import-saved");
    const name = r.name || r.title || tr("Плейлист");
    const title = L("Открыть «"+name+"»","Open “"+name+"”");
    if (open.title !== title) {
      open.title = title;
      open.replaceChildren(icon("note"),h("span",{class:"cut",text:title}),icon("right"));
    }
    open.onclick = () => {
      if (S?.instance !== entry.instance || (entry !== task && entry !== parked)) return;
      $("spotify-login").close();
      return openPlaylist(r.pid);
    };
    const last = r.preview || [];
    rows.replaceChildren(...last.map((row,i) => {
      const song = [row.artist,row.title].filter(Boolean).join(" — ");
      return h("li",{},h("small",{text:String(r.saved-last.length+i+1)}),h("span",{class:"cut",title:song,text:song}));
    }));
  }

  function pauseDialog(entry,r) {
    parked = entry;
    const resume = $("import-resume"), keep = $("import-keep");
    visible($("import-recovery"),true);
    visible($("import-again"),true);
    const summary = $("import-summary");
    if (r.reports) renderReports(entry,r,r.reports);
    const describe = () => {
      const problem = r.result?.error || r.reports?.find(row => row.error)?.error;
      return [problem,r.saved != null && savedCount(r)].filter(Boolean).join(" · ");
    };
    entry.translate = () => {
      message(summary,describe,"err");
      resume.textContent = L("Продолжить импорт","Resume import");
      keep.textContent = L("Завершить без оставшихся треков","Finish without the remaining tracks");
      compact(entry,r);
      showSaved(entry,r);
    };
    resume.disabled = keep.disabled = false;
    const control = async action => {
      if (parked !== entry || task || S?.instance !== entry.instance || resume.disabled) return;
      resume.disabled = keep.disabled = true;
      const reply = await request(entry.instance,action,{job:entry.job,attempt:entry.attempt});
      if (parked !== entry || task || S?.instance !== entry.instance) return;
      resume.disabled = keep.disabled = false;
      if (!reply.ok) return message(summary,() => reply.error || tr("Плеер не отвечает"),"err");
      const next = {...entry,attempt:reply.attempt,dialog:true};
      beginDialog(next,dialogOpen());
      return follow(next);
    };
    resume.onclick = () => control("resume");
    keep.onclick = () => control("keep");
    entry.translate();
  }

  async function follow(entry) {
    task = entry;
    const {instance,area,job,input,pid,button} = entry;
    const {queue,status} = area || {};
    const progress = entry.dialog ? $("import-progress") : area.progress;
    const cancel = h("button",{class:"gbtn"});
    const minimize = h("span");
    entry.translate = () => {
      cancel.textContent = tr("Отменить импорт");
      minimize.textContent = tr("Свернуть");
      if (entry.dialog) {
        $("import-job-title").replaceChildren(icon(serviceIcon(entry.service)),
          serviceName(entry.service));
      }
    };
    entry.translate();
    const label = h("span"), bar = h("progress",{"aria-label":tr("Импорт плейлиста")});
    const song = entry.dialog ? h("span",{class:"import-track cut"}) : null;
    const active = () => task === entry && S?.instance === instance;
    cancel.onclick = async () => {
      if (!active()) return;
      cancel.disabled = true;
      const r = await request(instance,"cancel",{job,attempt:entry.attempt});
      if (!active()) return;
      if (r.done) return finish(r);
      cancel.disabled = false;
      if (!r.ok) label.textContent = r.error;
    };
    progress.replaceChildren(h("span",{},label,bar,song),cancel);
    if (entry.dialog) {
      progress.append(h("button",{class:"gbtn import-minimize",onclick:() => $("spotify-login").close()},
        icon("down"),minimize));
    }
    visible(progress,true);
    if (button) button.disabled = true;
    let failures = 0, polls = 0;
    async function poll() {
      if (!active()) return;
      entry.checkReceipt = null;
      const r = await request(instance,"progress",{job});
      if (!active()) return;
      // Only a completed job reports the import result. Retry reads, never
      // the import itself, and leave the cancellation control available.
      if (!r.ok && !r.done && failures < 3) {
        label.textContent = r.error || tr("Плеер не отвечает");
        if (entry.dialog) compact(entry,{error:label.textContent});
        entry.timer = setTimeout(poll,900 * 2 ** failures);
        failures++;
        return;
      }
      if (r.ok && !r.done) {
        entry.attempt = r.attempt;
        failures = 0;
        if (entry.dialog) {
          if (song.textContent !== (r.current || "")) song.title = song.textContent = r.current || "";
          compact(entry,r);
          showSaved(entry,r);
        }
        if (r.total) {
          bar.max = r.total;
          bar.value = r.saved ?? r.processed;
          label.textContent = r.saved != null ? savedCount(r) : tr("Проверено {0} из {1}, найдено — {2}",r.processed,r.total,r.matched);
        } else {
          bar.removeAttribute?.("value");
          label.textContent = tr("Загружаю список треков…");
        }
        if (r.collections > 1) label.textContent = tr("Плейлист {0} из {1}",r.finished+1,r.collections)
          + (r.title ? " · "+r.title : "") + " · "+label.textContent;
        else if (entry.dialog && r.title) label.textContent = r.title+" · "+label.textContent;
        const early = (entry.collection || r.saved != null) && polls++ < 4;
        entry.timer = setTimeout(poll,early ? (r.pid ? 250 : 120) : 900);
        if (entry.dialog && r.pid) entry.checkReceipt = () => {
          clearTimeout(entry.timer);
          return poll();
        };
        return;
      }
      return finish(r);
    }
    function finish(r) {
      if (r.done) entry.attempt = r.attempt;
      clearTimeout(entry.timer);
      entry.checkReceipt = null;
      task = null;
      visible(progress,false);
      progress.replaceChildren();
      const result = r.result || (r.done ? r : {ok:false,error:L(
        "Не удалось проверить статус импорта. Проверьте результат перед повтором.",
        "Could not check the import status. Check the result before importing again.") + (r.error ? " "+r.error : "")});
      if (r.resumable) return pauseDialog(entry,r);
      if (entry.dialog) return finishDialog(entry,r,result);
      if (result.ok) tick();
      if (button) {
        button.disabled = result.ok && !result.banned;
        if (button.disabled) { button.classList.add("ok"); button.replaceChildren(icon("check")); }
      }
      if (!area.active || (!queue && pid !== viewPl) || (input && area.input.value.trim() !== input)) {
        return toast(result.ok ? tr("Импорт завершён") : result.error);
      }
      if (result.ok && result.mix_pairs!=null) {
        toast(result.mix_pairs ? L("Пар с разметкой Mix — ","Pairs with Mix timing — ")+result.mix_pairs :
          L("Исходные пары не сохранились. Переходы рассчитает Luma.","No original pairs remain. Luma will plan the transitions."));
      }
      if (!queue) return finishPlaylistAdd(button ? null : input,pid,instance,result,r.skipped);
      if (!button && result.ok && area.input.value.trim() === input) area.input.value = "";
      message(status,() => result.ok ? tr("Добавлено в очередь") : result.error,result.ok ? "ok" : "err");
    }
    return poll();
  }
  return {init,submit,reset,connections,restore,watch,searchOption,libraryChanged,language};
})();

"use strict";

// The server selects recordings for both catalogues and owns the shared import job.
const Spotify = (() => {
  const request = (instance, action, data, service = "spotify") =>
    post("/api/cmd", {cmd:service+"_"+action, instance, ...data});
  const lanes = [];
  const L = (ru,en) => PanelI18n.lang==="en" ? en : ru;
  const mixLimit = 1024*1024;
  let authRevision = 0, authTimer, retryHint, task;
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
  const dialogOpen = () => $("spotify-login").open;

  function selectProvider(next) {
    clearAccount();
    provider = next;
    for (const service of ["spotify","yandex"]) {
      const button = $("import-"+service);
      button.classList.toggle("on",service === provider);
      button.setAttribute("aria-pressed",String(service === provider));
    }
  }

  function switchAccount(next) {
    selectProvider(next);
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
    const ya = provider === "yandex";
    const field = $(ya ? "yandex-token" : "spotify-id"), submit = $(provider+"-connect");
    const dialog = $("spotify-login"), status = $("spotify-status"), logout = $("spotify-disconnect");
    const value = field.value.trim();
    if (action === "login" && !value) return field.focus();
    if (!dialog.open) dialog.showModal();
    const rev = ++authRevision;
    clearTimeout(authTimer);
    visible($("import-library"),false);
    submit.disabled = logout.disabled = true;
    const current = () => rev === authRevision && S?.instance === instance && dialogOpen();
    const call = (action, data) => request(instance,action,data,provider);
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
    if (!r.ok) return message(status,() => r.error || tr("Не получилось"),"err");
    if (!$("import-url").value) $("import-by-link").open = !r.connected && !r.pending;
    visible($(provider+"-ready"),r.connected);
    visible($("import-ready"),r.connected && !r.pending && !r.error);
    visible($(provider+"-setup"), !r.connected && !r.pending);
    visible(logout, r.connected || r.pending);
    if (!ya) {
      text("spotify-redirect",r.redirect_uri || "");
      if (!field.value && !r.pending && !r.connected) field.value = r.client_id || "";
    }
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
    const choices = new Map();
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
      actionButton.textContent = count ? tr("Импортировать ({0})",count) : tr("Импортировать");
    }
    function choice(url,box) {
      box.checked = false;
      box.onchange = update;
      choices.set(url,box);
    }
    if (!upgrade) choice(ya ? "https://music.yandex.ru/collection/tracks" : "https://open.spotify.com/collection/tracks",$("liked-check"));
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
      if (!data.ok) {
        loading = false;
        update();
        more.onclick = () => page(offset);
        visible(more,true);
        more.textContent = tr("Повторить");
        return message(feedback,() => data.error || tr("Не получилось"),"err");
      }
      for (const row of data.lists || []) {
        if (choices.has(row.url)) continue;
        const box = h("input",{type:"checkbox"});
        choice(row.url,box);
        lists.append(h("label",{class:"catalog-list",title:row.title},box,icon("note"),
          h("span",{text:row.title}), Number.isInteger(row.count) ? h("small",{text:tr("{0} тр.",row.count)}) : null));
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

  async function importFromDialog(raw,urls,merge) {
    const feedback = $("import-feedback"), field = $("import-url");
    const area = lanes[0], pid = viewPl || S?.active, instance = S?.instance;
    if (task || area.submit.disabled) {
      feedback.scrollIntoView?.({block:"nearest"});
      return message(feedback,() => tr("Импорт уже идёт."));
    }
    const url = trackUrl(raw.trim()) || raw.trim();
    if ((!spotifyLink.test(url) && !yandexLink.test(url)) || /access_token=/i.test(url)) {
      field.focus();
      return message(feedback,() => tr("Вставьте ссылку на плейлист Spotify или Яндекс Музыки."),"err");
    }
    if (!pid) return message(feedback,() => tr("Загрузка…"));
    $("spotify-login").close();
    await openPlaylist(pid);
    if (instance !== S?.instance || pid !== viewPl) return;
    visible($("pl-import"),true);
    if (urls?.length > 1) {
      area.select(yandexLink.test(url) ? "yandex" : true);
      return start(area,null,url,null,null,{urls,merge});
    }
    area.input.value = url;
    return submit(url,url,false);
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
    const youtube = h("button",{text:"YouTube"}), spotify = h("button",{text:"Spotify"});
    const hint = h("div",{class:"hint hidden"},h("span",{text:tr("Ссылки без входа")}),
      h("button",{class:"gbtn","aria-haspopup":"dialog",text:tr("Аккаунт Spotify"),onclick:() => switchAccount("spotify")}));
    if (!queue) {
      const file=h("input",{type:"file",accept:".json,application/json",class:"hidden"});
      const open=h("button",{type:"button",class:"gbtn",
        title:L("Выберите файл .json или вставьте скопированный микс в поле добавления","Choose a JSON file or paste a copied mix in the playlist field"),
        text:L("Импорт Mix","Import Mix"),onclick:()=>{
          const pid=viewPl, instance=S?.instance;
          if (area.submit.disabled || task || !pid) return;
          file.value="";
          file.onchange=async()=>{
            const source=file.files?.[0];
            if (!source) return;
            let data;
            try {
              if (source.size<=mixLimit) data=await source.text();
            } catch {}
            if (pid===viewPl && instance===S?.instance && area.active)
              await importMix(area,data,null);
          };
          file.click();
        }});
      hint.append(open,file);
    }
    $(prefix+"-sources").append(h("div",{class:"segment",role:"group","aria-label":tr("Где искать")},
      youtube,spotify),hint);
    if (!queue) $(prefix+"-sources").append(h("button",{class:"gbtn","aria-haspopup":"dialog",
      text:tr("Импорт плейлиста"),onclick:() => switchAccount(provider)}));
    area.select = active => {
      if (active !== area.active) {
        area.active = active;
        found.replaceChildren();
        message(area.status,() => !active && !queue ? tr(importHelp) : "");
      }
      visible(hint,active === true);
      for (const [btn,on] of [[youtube,active !== true],[spotify,active === true]]) {
        btn.classList.toggle("on",on);
        btn.setAttribute("aria-pressed",String(on));
      }
    };
    youtube.onclick = () => { if (!area.submit.disabled) area.select(false); input.focus(); };
    spotify.onclick = async () => {
      if (area.submit.disabled) return;
      area.select(true);
      input.focus();
      // Recover a still-running import after reopening the dock.
      const instance = S?.instance;
      if (task || instance == null) return;
      const r = await request(instance,"progress");
      if (instance === S?.instance && !task && r.ok && r.job && !r.done)
        follow({instance,area:lanes[+r.queue],pid:r.id,job:r.job});
    };
    area.select(false);
    return area;
  }

  function init() {
    lanes.push(lane(false),lane(true));
    $("lists-import").onclick = () => switchAccount(provider);
    $("spotify-settings").onclick = $("import-spotify").onclick = () => switchAccount("spotify");
    $("yandex-settings").onclick = $("import-yandex").onclick = () => switchAccount("yandex");
    $("import-paste").onclick = pasteLink;
    $("import-link").onclick = () => importFromDialog($("import-url").value);
    $("import-url").onkeydown = e => { if (e.key === "Enter") $("import-link").click(); };
    $("spotify-close").onclick = () => $("spotify-login").close();
    $("spotify-login").addEventListener("close",() => { if (!dialogOpen()) clearAccount(); });
    // Open setup links in the system browser, including from the OBS dock.
    for (const [service,action] of [["spotify","dashboard"],["yandex","guide"]]) {
      $(service+"-"+action).onclick = async e => {
        e.preventDefault();
        const r = await request(S.instance,action,{},service);
        if (!r.ok) message($("spotify-status"),() => r.error,"err");
      };
    }
    $("spotify-connect").onclick = $("yandex-connect").onclick = () => account("login");
    $("yandex-token").onkeydown = e => { if (e.key === "Enter" && !$("yandex-connect").disabled) account("login"); };
    $("spotify-disconnect").onclick = () => account("logout");
    $("spotify-id").onkeydown = e => { if (e.key === "Enter" && !$("spotify-connect").disabled) account("login"); };
    $("spotify-copy").onclick = () => copy($("spotify-redirect"));
    for (const id of ["copy-name","copy-description"]) $(id).onclick = () => copy($(id));
  }
  function clearAccount() {
    ++authRevision;
    retryHint = null;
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
    for (const area of lanes) {
      area.select(false);
      area.submit.disabled = false;
      visible(area.progress,false);
    }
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
    } else if (area.active !== true) { area.select(false); return; }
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

  async function start(area,input,url,button,mix,batch) {
    const {queue,found,status} = area, pid = viewPl, instance = S?.instance;
    const service = yandexLink.test(url) ? "yandex" : "spotify";
    if (instance == null || area.submit.disabled) return;
    if (task && (url || mix)) return message(status,() => tr("Импорт уже идёт."));
    if (!button) found.replaceChildren();
    area.submit.disabled = true;
    if (button) button.disabled = true;
    message(status,() => url || mix ? tr("Подбираю записи…") : tr("Ищу «{0}»…",input));
    const r = batch ? await request(instance,"batch",{...batch,id:pid},service)
      : mix ? await request(instance,"import",{mix,id:pid})
      : url ? await request(instance,"import",{url,queue,...(queue ? {} : {id:pid})},service)
      : await request(instance,"search",{q:input});
    if (instance !== S?.instance) return;
    area.submit.disabled = false;
    if (button) button.disabled = false;
    if (r.ok && r.job) return follow({instance,area,pid,job:r.job,input,button});
    if (!area.active || (!queue && pid !== viewPl)) return;
    if (input!=null && area.input.value.trim() !== input) return message(status,() => "");
    if (!r.ok) {
      message(status,() => r.error || tr("Не получилось"),"err");
      if (r.login_required || r.open_search) {
        selectProvider(service);
        if (r.login_required && service==="spotify") retryHint = () => {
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

  async function follow(entry) {
    task = entry;
    const {instance,area,job,input,pid,button} = entry;
    const {queue,progress,status} = area;
    const cancel = h("button",{class:"gbtn",text:tr("Отменить импорт")});
    const label = h("span"), bar = h("progress",{"aria-label":tr("Импорт плейлиста")});
    const active = () => task === entry && S?.instance === instance;
    cancel.onclick = async () => {
      if (!active()) return;
      cancel.disabled = true;
      const r = await request(instance,"cancel",{job});
      if (!active()) return;
      if (r.done) return finish(r);
      if (!r.ok) { cancel.disabled = false; label.textContent = r.error; }
    };
    progress.replaceChildren(h("span",{},label,bar),cancel);
    visible(progress,true);
    if (button) button.disabled = true;
    let failures = 0;
    async function poll() {
      if (!active()) return;
      const r = await request(instance,"progress",{job});
      if (!active()) return;
      // Only a completed job reports the import result. Retry reads, never
      // the import itself, and leave the cancellation control available.
      if (!r.ok && !r.done && failures < 3) {
        label.textContent = r.error || tr("Плеер не отвечает");
        entry.timer = setTimeout(poll,900 * 2 ** failures);
        failures++;
        return;
      }
      if (r.ok && !r.done) {
        failures = 0;
        if (r.total) {
          bar.max = r.total;
          bar.value = r.processed;
          label.textContent = tr("Проверено {0} из {1}, найдено — {2}",r.processed,r.total,r.matched);
        } else {
          bar.removeAttribute?.("value");
          label.textContent = tr("Загружаю список треков…");
        }
        if (r.collections > 1) label.textContent = tr("Плейлист {0} из {1}",r.finished+1,r.collections)
          + (r.title ? " · "+r.title : "") + " · "+label.textContent;
        entry.timer = setTimeout(poll,900);
        return;
      }
      return finish(r);
    }
    function finish(r) {
      clearTimeout(entry.timer);
      task = null;
      visible(progress,false);
      progress.replaceChildren();
      const result = r.result || (r.done ? r : {ok:false,error:L(
        "Не удалось проверить статус импорта. Проверьте результат перед повтором.",
        "Could not check the import status. Check the result before importing again.") + (r.error ? " "+r.error : "")});
      if (r.reports) {
        tick();
        const saved = r.reports.filter(row=>row.ok && row.added>0).length;
        const summary = () => (result.error ? result.error+" " : "") + tr("Сохранено плейлистов — {0} из {1}",saved,r.collections);
        if (!area.active || pid !== viewPl) return toast(summary());
        message(status,summary,saved === r.collections ? "ok" : "err");
        visible(area.found,true);
        area.found.replaceChildren(...r.reports.map((row,index) => {
          const title = row.title || tr("Плейлист {0} из {1}",index+1,r.collections);
          const name = row.ok && row.added > 0 ? h("button",{text:title,onclick:() => openPlaylist(row.pid)}) : title;
          const detail = row.error || tr("Добавлено {0} из {1}",row.added,row.found+row.skipped)
            + (row.truncated ? " · "+tr("Обработаны только первые 500 треков. ") : "")
            + (row.public_card ? " · "+tr("В открытой карточке может быть только часть списка. ") : "");
          return h("li",{class:"import-report"},name," · "+detail);
        }));
        return;
      }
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
  return {init,submit,reset,connections};
})();

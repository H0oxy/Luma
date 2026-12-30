// Browser views keep decoded images. Luma shares the remote fetch and bounded bytes.
const Artwork = (() => {
  const cache = new Map();
  const playback = new Set();
  // Two local HTTP requests leave room for Play, state, levels and the event stream.
  const waiting = new Map(), active = new Set(), tiles = new WeakMap();
  let route, observer;
  function pump() {
    while (active.size < 2 && waiting.size) {
      // Playback can satisfy a row even when it requested a different size.
      // Let another cover use the free slot until that image is ready.
      let job;
      for (const item of waiting.keys()) {
        if (!item.tile) { job = item; break; }
        if (!job && !active.has(cache.get(item.key))) job = item;
      }
      if (!job) return;
      const {run,finish} = waiting.get(job);
      waiting.delete(job);
      active.add(job);
      run().finally(() => { active.delete(job); finish(); pump(); });
    }
  }
  function schedule(entry, run) {
    return new Promise(finish => {
      waiting.set(entry,{run,finish});
      pump();
    });
  }
  function cancel(entry) {
    entry.closed = true;
    entry.controller.abort();
    waiting.get(entry)?.finish();
    waiting.delete(entry);
    active.delete(entry);
  }

  function candidates(src) {
    const yt = /^https?:\/\/(?:i\d?\.ytimg\.com|img\.youtube\.com)\/vi(?:_webp)?\/([\w-]{11})\/((?:maxres|sd|hq|mq)?default|hq720)\.(?:jpg|webp)(?:[?#]|$)/i.exec(src);
    if (yt) {
      const base = "https://i.ytimg.com/vi/"+yt[1]+"/";
      // Some uploads have no maxres. Keep the 640×480 step for the 2× Poster.
      const max = base+"maxresdefault.jpg", sd = base+"sddefault.jpg", hq = base+"hqdefault.jpg";
      const variant = yt[2].toLowerCase();
      if (variant === "maxresdefault" || variant === "hq720") return [max,src,sd,hq];
      if (variant === "sddefault") return [max,sd,src,hq];
      return [max,sd,hq,src];
    }
    const sc = /^(https:\/\/i\d?\.sndcdn\.com\/[^?#]+)-(?:large|t(\d+)x\d+)\.jpg(?:[?#]|$)/i.exec(src);
    if (sc) {
      const size = Number(sc[2] || 0), large = sc[1]+"-t1080x1080.jpg";
      if (size >= 1080) return [src];
      return size >= 500 ? [large,src] : [large,sc[1]+"-t500x500.jpg",src];
    }
    return [src];
  }
  async function load(entry, urls, original) {
    // All upgrades share one deadline, leaving the original its own timeout.
    const deadline = Date.now()+1600;
    for (const url of new Set(urls)) {
      if (entry.closed) return;
      const budget = url === original ? 3200 : deadline-Date.now();
      if (budget <= 0) continue;
      let objectURL;
      const timer = setTimeout(() => entry.controller.abort(), budget);
      try {
        const response = await fetch("/api/artwork",{
          method:"POST", headers:{"Content-Type":"application/json","X-Luma":"1"},
          body:JSON.stringify({url}), credentials:"omit", signal:entry.controller.signal
        });
        if (entry.closed) return;
        // A provider pause covers every resolution. The local endpoint
        // normalizes both HTTP dates and durations to whole seconds.
        if (response.status === 429 || response.status === 503) {
          const wait = Number(response.headers?.get?.("Retry-After"));
          entry.paused = true;
          if (Number.isSafeInteger(wait) && wait > 0) entry.retryAt = Date.now()+wait*1000;
          break;
        }
        if (!response.ok) continue;
        const blob = await response.blob();
        if (entry.closed || blob.size > 4*1024*1024 || !/^image\/(jpeg|png|webp|avif|gif)$/i.test(blob.type)) continue;
        const img = entry.tile || new Image();
        img.src = objectURL = URL.createObjectURL(blob);
        await img.decode();
        if (entry.closed || (url !== original && img.naturalWidth <= 120)) continue;
        entry.image = img;
        entry.url = objectURL;
        return;
      } catch {
        if (entry.closed) return;
        if (entry.controller.signal.aborted) entry.controller = new AbortController();
      } finally {
        clearTimeout(timer);
        if (objectURL && !entry.url) URL.revokeObjectURL(objectURL);
      }
    }
    if (!entry.closed) {
      entry.tile?.removeAttribute("src");
      entry.retryAt ||= Date.now()+20000;
    }
  }
  // Keep the list lazy without ever handing an external URL to <img>.
  function tile(image, src, large) {
    tiles.set(image,{src,large});
    if (typeof IntersectionObserver === "undefined") {
      queueMicrotask(() => visible(image,true));
      return;
    }
    observer ||= new IntersectionObserver(rows => {
      for (const row of rows) visible(row.target,row.isIntersecting);
    }, {rootMargin:"80px"});
    observer.observe(image);
  }
  function visible(image, show) {
    const info = tiles.get(image);
    if (!info) return;
    if (!show) {
      if (info.job) cancel(info.job);
      info.job = null;
      return;
    }
    if (info.job || info.retryAt > Date.now()) return;
    const {src,large} = info;
    const urls = candidates(src);
    const job = info.job = {tile:image,key:urls[0],controller:new AbortController()};
    schedule(job, async () => {
      if (!image.isConnected) { info.job = null; return; }
      const ready = cache.get(job.key);
      if (ready?.url) image.src = ready.url;
      else {
        await load(job,large ? urls : [src],src);
        if (job.url) URL.revokeObjectURL(job.url);
      }
      if (!job.closed) {
        // Retry a paused row on a later visit, without starting a timer
        // for every thumbnail when the provider becomes available.
        if (job.paused) info.retryAt = job.retryAt;
        else observer?.unobserve(image);
        info.job = null;
      }
    });
  }
  function get(src, urls = candidates(src)) {
    const key = urls[0];
    let entry = cache.get(key);
    cache.delete(key);
    if (!entry || (entry.retryAt && entry.retryAt <= Date.now())) {
      entry = {controller:new AbortController()};
      entry.done = schedule(entry,() => load(entry,urls,src));
    } else if (entry.url && !entry.image) {
      entry.image = new Image();
      entry.image.src = entry.url;
      entry.done = entry.image.decode().catch(() => {}); // The URL remains usable if predecoding fails.
    }
    cache.set(key,entry);
    if (cache.size > 12) {
      // Scrolling through playlist tiles must not evict playback or its lookahead.
      for (const [old,item] of cache) {
        if (playback.has(old)) continue;
        discard(old,item);
        break;
      }
    }
    return entry;
  }
  function discard(key, item) {
    cache.delete(key);
    cancel(item);
    item.image?.removeAttribute?.("src");
    item.image = null;
    if (item.url?.startsWith("blob:")) URL.revokeObjectURL(item.url);
  }
  function suspend() {
    playback.clear();
    for (const [key,item] of cache) discard(key,item);
    for (const job of [...active,...waiting.keys()]) cancel(job);
  }
  function warm(s, viewer = false) {
    const next = s.instance == null ? route : s.instance+":"+s.proxy_revision;
    const changed = route !== undefined && route !== next;
    route = next;
    if (changed) {
      suspend();
      for (const image of document.querySelectorAll("img.thumb")) {
        const info = tiles.get(image);
        if (info) {
          observer?.unobserve(image);
          tile(image,info.src,info.large);
        }
      }
    }
    // Reserve all six slots before a priority track can displace an upcoming cover.
    let ahead = s.cover_preload || [];
    if (viewer) ahead = s.now?.playing ? ahead.slice(0,1) : [];
    const sources = [s.now?.thumbnail,...ahead].filter(Boolean).slice(0,6);
    const urls = sources.map(candidates);
    // Deck and Jelly display actual upcoming slots, even on pause. Keep
    // requests already in use, but let the theme start them on demand.
    const keep = new Set(urls.map(u=>u[0]));
    if (viewer && s.now && s.poster_cards) {
      const count = s.widget_theme==="deck" ? 2 : s.widget_theme==="jelly" ? 1 : 0;
      for (const card of s.poster_cards.slice(0,count)) {
        if (card?.thumbnail) keep.add(candidates(card.thumbnail)[0]);
      }
    }
    // Tiles have their own lazy jobs. Rapid skips can release old lookahead in every view.
    for (const key of playback) {
      const item = cache.get(key);
      if (item && !item.url && !keep.has(key)) discard(key,item);
    }
    playback.clear();
    for (const key of keep) playback.add(key);
    const current = s.now?.thumbnail && urls[0]?.[0];
    const prior = cache.get(current);
    sources.forEach((src,i) => get(src,urls[i]));
    // The local blob can recreate a cold decoded copy.
    for (const [key,item] of cache) {
      if (!playback.has(key) && item.url?.startsWith("blob:")) item.image = null;
    }
    // Reattach the current image after a transient miss, even when the song did not change.
    return changed || (!!prior?.retryAt && cache.get(current) !== prior);
  }
  return {get, warm, suspend, tile};
})();

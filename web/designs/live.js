// Public IDs survive settings upgrades. "vinyl" belongs to a retired design.
const variants = {
  deck:"deck", snapshot:"print", turntable:"vinyl", garden:"garden",
  pulse:"pulse", pulse_mist:"pulse", pulse_glass:"pulse", jelly:"jelly", cat:"cat",
  thorns:"neo", thorns_ink:"neo", shards:"relic", zine:"zine"
};

function mountDesign(host,frame,video,name) {
  const theme = variants[name];
  const {reduced,stopEffects,animateWidget} = createWidgetMotion();
  const widget = document.createElement("div");
  const screen = document.createElement("div");
  const cover = new Image();
  const fallback = "/icon.png";
  const picture = (index,cls) => {
    const attr = index ? 'data-next="'+(index-1)+'" hidden' : 'data-now';
    return '<img class="'+cls+'" '+attr+' alt="">';
  };
  screen.className = "screen";
  cover.className = "cover";
  cover.alt = "";
  cover.dataset.now = "";
  screen.append(cover);
  const clipReady = () => paintShardFrame(screen);
  if (theme==="relic") video?.addEventListener("loadeddata",clipReady);
  frame.className = video ? "frame" : "frame sample";
  frame.style.marginTop = "";
  frame.replaceChildren(widget);
  let current, card, lower, details, request, layout, status, lastText, cachedArt, captured;
  let playing = false, fx = false, hiding = false, closing, scrollAt = 0;
  let elapsed = 0, duration = 0;
  let levels = [0,0,0,0,0,0], slots = [];
  const english = () => document.documentElement.lang === "en";
  const animate = (event,old) => { if (fx) animateWidget(widget,theme,event,old); };
  function material(glassActive) {
    widget.dataset.material = name==="pulse_glass" && glassActive ? "glass" :
      name==="pulse_mist" ? "mist" : "solid";
  }

  // Account for artwork outside the card at either OBS canvas anchor.
  function resize() {
    if (!card || frame.hidden || !host.clientWidth) return;
    const margin = video ? 20 : 6;
    const scale = Math.min(1,(host.clientWidth-margin)/frame.offsetWidth,
      (host.clientHeight-margin)/frame.offsetHeight);
    frame.style.transform = "scale("+Math.max(.05,scale)+")";
  }

  function build(mode) {
    layout = mode;
    widget.className = "widget "+theme+" "+mode;
    if (name==="thorns_ink") widget.classList.add("ink");
    const template = document.createElement("template");
    template.innerHTML = widgetFace(theme,mode,picture);
    const markup = template.content;
    const fresh = markup.querySelector(".card");
    lower = fresh.querySelector(".lower");
    if (card) {
      // Preserve the attached video through every layout and notice change.
      for (const child of [...widget.children]) if (child!==card) child.remove();
      card.querySelector(".lower").replaceWith(lower);
      fresh.remove();
      card.before(markup);
    } else {
      card = fresh;
      card.querySelector(".screen").replaceWith(screen);
      widget.append(markup);
      if (video) {
        screen.append(video);
        if (video.getAttribute("src")) video.play().catch(()=>{});
      }
    }
    if (theme==="relic") arrangeShards(screen,mode);
    details = lower.querySelector(".details");
    request = lower.querySelector(".request");
    request.querySelector("img").removeAttribute("data-next");
    slots = [];
    status = lastText = cachedArt = null;
    resize();
  }

  function setImage(img,url) {
    if (img.getAttribute("src")===url) return;
    img.onerror = () => { img.onerror = null; img.src = fallback; };
    img.src = url;
  }
  function art(src,eid) {
    if (!card || (eid!=null && current?.eid!==eid)) return;
    const url = src || fallback;
    if (url===cachedArt) return;
    cachedArt = url;
    // Leave the outgoing still untouched. The sleeve or rising bubble uses the new artwork.
    for(const img of widget.querySelectorAll(".card:not(.outgoing,.torn) [data-now],.prop [data-now]"))
      setImage(img,url);
  }

  function upcoming(cards) {
    const count = theme==="deck" ? 2 : theme==="jelly" ? 1 : 0;
    for(let i=0; i<count; i++) {
      const url = cards?.[i]?.thumbnail || "";
      const entry = url && Artwork.get(url);
      if(slots[i]===entry) continue;
      slots[i] = entry;
      const image = widget.querySelector('[data-next="'+i+'"]');
      image.hidden = true;
      if (!url) { image.removeAttribute("src"); continue; }
      const ready = () => {
        if (slots[i]!==entry || entry.closed || !widget.contains(image)) return;
        if (!entry.url) return;
        image.onerror = () => { if (slots[i]===entry) image.hidden = true; };
        image.src = entry.url;
        image.hidden = false;
      };
      if (entry.url) ready();
      else entry.done.then(ready);
    }
  }

  // Called before the player replaces the source on the shared decoder.
  function capture() {
    captured = null;
    if (reduced.matches || layout!=="clip" || !video || video.readyState<2 || !video.videoWidth) return;
    const canvas = document.createElement("canvas");
    const scale = Math.min(1,960/video.videoWidth,540/video.videoHeight);
    canvas.width = Math.max(1,Math.round(video.videoWidth*scale));
    canvas.height = Math.max(1,Math.round(video.videoHeight*scale));
    canvas.getContext("2d").drawImage(video,0,0,canvas.width,canvas.height);
    captured = canvas;
  }

  function previousCard() {
    const old = card.cloneNode(false);
    const still = screen.cloneNode(false);
    const image = captured || cover.cloneNode();
    image.hidden = false;
    still.append(image);
    old.append(still,lower.cloneNode(true));
    old.querySelector(".request").remove();
    old.querySelector(".details").hidden = false;
    old.style.setProperty("--played",widget.style.getPropertyValue("--played"));
    return old;
  }

  function labels(n) {
    const title = n.title || (english() ? "Untitled" : "Без названия");
    const artist = (n.kind==="order" && n.user ?
      [(english() ? "requested by " : "заказал ")+n.user,n.artist] : [n.artist,n.playlist])
      .filter(Boolean).join(" · ");
    const key = JSON.stringify([title,artist]);
    if (lastText===key) return;
    lastText = key;
    const info = details.querySelector(".info");
    WidgetMotion.line(info.querySelector("strong"),title);
    WidgetMotion.line(info.lastElementChild,artist);
    scrollAt = performance.now()+1500;
  }

  function result(data) {
    request.hidden = !data;
    details.hidden = !!data;
    if (!data) { status = null; return; }
    const key = JSON.stringify([data.id,data.status,data.label,data.title,data.image]);
    if (status===key) return;
    status = key;
    const rejected = data.status==="rejected";
    request.dataset.state = data.status;
    request.querySelector("strong").textContent = data.title;
    request.querySelector(".info span").textContent = data.label;
    request.querySelector(".seal").innerHTML = outcomeIcon(!rejected);
    const image = request.querySelector(".small");
    image.hidden = rejected;
    if (!rejected) setImage(image,data.image || fallback);
    stopEffects();
    animate(rejected ? "reject" : "order");
  }

  function stamp(n) {
    n = Math.max(0,Math.floor(n || 0));
    return Math.floor(n/60)+":"+String(n%60).padStart(2,"0");
  }
  function progress(seconds,total) {
    if (!card || hiding) return;
    elapsed = seconds || 0;
    duration = total || 0;
    const percent = duration>0 ? Math.max(0,Math.min(1,elapsed/duration))*100 : 0;
    widget.style.setProperty("--played",percent+"%");
    for(const time of details.querySelectorAll("time")) {
      const t = time.className==="elapsed" ? stamp(elapsed) : !duration ? "" :
        time.className==="remaining" ? "−"+stamp(duration-elapsed) : stamp(duration);
      if(time.textContent!==t) time.textContent = t;
    }
    if (fx && playing && !status && performance.now()>=scrollAt) {
      scrollAt = performance.now()+WidgetMotion.marquee(details)+Math.max(15000,duration*100);
    }
    if (theme==="jelly") drift(widget,fx ? elapsed : 0);
  }

  function sound(values) {
    levels = values || [0,0,0,0,0,0];
    if (!details || hiding || frame.hidden || status) return;
    const peak = Math.max(...levels);
    if(theme==="pulse") drawWave(details.querySelector(".wave"),fx ? performance.now()*.004 : 0,.07+peak);
    if(theme==="vinyl") details.querySelector(".needle").style.rotate = (-46+peak*85)+"deg";
    if(theme==="cat" || theme==="deck" || theme==="neo" || theme==="zine") {
      const bars = details.querySelectorAll(".bars i");
      bars.forEach((bar,i) => {
        const f = i*(levels.length-1)/(bars.length-1);
        const j = Math.floor(f);
        const level = levels[j]+((levels[j+1] ?? levels[j])-levels[j])*(f-j);
        bar.style.height = (4+37*level).toFixed(1)+"px";
      });
    }
  }

  function hide() {
    if (hiding || frame.hidden) return;
    hiding = true;
    current = status = captured = null;
    stopEffects();
    if (fx) {
      animate("hide");
      closing = setTimeout(()=>frame.hidden=true,1050);
    } else frame.hidden = true;
  }

  function render(state,n,running,data,animateCover,cards,paused = false) {
    const allowed = !!animateCover && !reduced.matches;
    if (allowed!==fx) {
      stopEffects();
      fx = allowed;
    }
    host.toggleAttribute("data-calm",!fx);
    if (state==="hidden" || state==="pill") return hide();
    clearTimeout(closing);
    const entering = hiding || frame.hidden;
    const notice = state==="notice" && data;
    const next = notice ? (entering ? "mini" : layout) :
      state==="clip" ? "clip" : state==="expanded" ? "art" : "mini";
    const reshape = layout!==next;
    const changed = n && current && n.eid!==current.eid;
    const transport = playing!==running;
    const returning = status && !notice;
    const motion = entering ? "enter" : changed ? "skip" : reshape ? "layout" : null;
    if (motion || returning) stopEffects();
    const old = fx && motion==="skip" && !reshape ? previousCard() : null;
    captured = null;
    const size = reshape && card && !entering ? [widget.offsetWidth,widget.offsetHeight] : null;
    frame.hidden = hiding = false;
    if (reshape) build(next);
    if (entering) resize();
    playing = !!running;
    widget.classList.toggle("paused",paused);
    widget.style.setProperty("--pause-label",english() ? '"Ⅱ  Paused"' : '"Ⅱ  Пауза"');
    const clip = !!video && layout==="clip";
    cover.hidden = clip;
    if (video) video.hidden = !clip;
    if (n) {
      labels(n);
      current = n;
    }
    upcoming(cards);
    result(notice);
    if (!notice) {
      if (motion==="layout") {
        const scale = size.map((v,i)=>Math.max(.4,Math.min(1.16,v/(i?widget.offsetHeight:widget.offsetWidth))));
        animate("layout",{scale:scale.join(" ")});
      } else if (motion) animate(motion,old);
      else if (transport && !returning) animate(playing ? "resume" : "pause");
    }
    if (entering || changed || reshape || returning || transport) {
      if (entering || changed) progress(n?.elapsed,n?.duration);
      else progress(elapsed,duration);
      sound(playing ? levels : null);
    }
  }

  function destroy() {
    clearTimeout(closing);
    stopEffects();
    slots = [];
    if (theme==="relic") video?.removeEventListener("loadeddata",clipReady);
    if (video && screen.contains(video)) {
      video.hidden = false;
      document.getElementById("clipbox").append(video);
      if (video.getAttribute("src")) video.play().catch(()=>{});
    }
    frame.replaceChildren();
    frame.className = "frame";
    frame.style.removeProperty("transform");
    host.removeAttribute("data-calm");
  }

  return {name,material,resize,capture,render,art,progress,sound,destroy,
    tint:color=>frame.style.setProperty("--tone",color),
    lights(l,r) {
      widget.style.setProperty("--left-glow",MusicMeter.glow(l));
      widget.style.setProperty("--right-glow",MusicMeter.glow(r));
    },
    leaveTime:()=>180,
    leaveNotice() {
      if (fx && status) request.animate([{opacity:1},{opacity:0}],{duration:185});
    }
  };
}

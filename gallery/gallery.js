"use strict";

const {reduced, stopEffects, animateWidget} = createWidgetMotion();
const $ = selector => document.querySelector(selector);
const icons = {
  hide: '<path d="m3 3 18 18M10 5q7-1 12 7l-3 4m-3 2Q8 22 2 12l4-5m4 3a3 3 0 0 0 4 4"/>',
  reject: '<circle cx="12" cy="12" r="9"/><path d="m9 9 6 6m-6 0 6-6"/>',
  clip: '<rect x="3" y="4.5" width="18" height="15" rx="3"/><path d="m10 9 5 3-5 3z" fill="currentColor"/>',
  album: '<rect x="3" y="3" width="18" height="18" rx="4"/><circle cx="12" cy="12" r="5"/><circle cx="12" cy="12" r=".65"/>',
  mini: '<rect x="2" y="7" width="20" height="10" rx="4"/><path d="M6 12h1m4 0h6"/>',
  photo: '<rect x="3" y="3" width="18" height="18" rx="4"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="m4 18 5-5 3 3 4-5 5 6"/>',
  upload: '<path d="M12 16V3m-5 5 5-5 5 5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/>',
  expand: '<path d="M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5"/>',
  shrink: '<path d="M9 4v5H4m16 0h-5V4m0 16v-5h5M4 15h5v5"/>',
  close: '<path d="m6 6 12 12M6 18 18 6"/>',
  left: '<path d="m15 5-7 7 7 7"/>',
  right: '<path d="m9 5 7 7-7 7"/>',
  spark: '<path d="m10 4 2.4 6.6L19 13l-6.6 2.4L10 22l-2.4-6.6L1 13l6.6-2.4zM19 2v6m-3-3h6"/>',
  skip: '<path d="M5 5.5a1 1 0 0 1 1.5-.85l10 6.5a1 1 0 0 1 0 1.7l-10 6.5a1 1 0 0 1-1.5-.85zM20 5v14"/>',
  order: '<path d="M3 16V6a3 3 0 0 1 3-3h12a3 3 0 0 1 3 3v9a3 3 0 0 1-3 3h-8l-5 3v-3a2 2 0 0 1-2-2Z"/><path d="M12 7v7m-3.5-3.5h7"/>',
  pause: '<rect x="5" y="4" width="4.5" height="16" rx="1.5" fill="currentColor" stroke="none"/><rect x="14.5" y="4" width="4.5" height="16" rx="1.5" fill="currentColor" stroke="none"/>',
  play: '<path d="m6 4 13 8-13 8z" fill="currentColor"/>'
};

function icon(key) {
  return `<svg viewBox="0 0 24 24" aria-hidden="true">${icons[key]}</svg>`;
}

for (const el of document.querySelectorAll("[data-icon]")) {
  el.insertAdjacentHTML("afterbegin",icon(el.dataset.icon));
}
const rail = $("#rail");
const widget = document.createElement("div");
$("#frame").append(widget);
const screenBox = document.createElement("div");
screenBox.className = "screen";
const cover = new Image();
cover.className = "cover";
cover.alt = "";
const canvas = document.createElement("canvas");
canvas.width = 1152;
canvas.height = 648;
const video = document.createElement("video");
video.loop = video.muted = video.playsInline = true;
screenBox.append(cover, canvas, video);

let design = 0, track = 0, mode = "clip", elapsed = 76;
let paused = reduced.matches, custom = "", orderTimer, statusTimer, concealed = false;
let material = "solid";
const buttons = themes.map(([theme,label], i) => {
  const button = document.createElement("button");
  button.innerHTML = miniature(theme) + label;
  button.onclick = () => select(i);
  rail.append(button);
  return button;
});
drawWave(rail.querySelector(".wave"),2,1.05);
for(const song of tracks) new Image().src = song.art;

function fit() {
  const slot = $("#slot");
  const theme = themes[design][0];
  const extra = {deck:1.19,garden:1.13,jelly:1.22,cat:1.18}[theme] || 1.05;
  const overhead = mode === "mini" ? 30 :
    {deck:50,print:44,garden:45,cat:90,jelly:22}[theme] || 14;
  const scale = Math.min(1.16, slot.clientWidth/(widget.offsetWidth*extra),
    (slot.clientHeight-32)/(widget.offsetHeight+overhead));
  const bias = mode==="mini" ? 0 : {deck:11,print:10,cat:39}[theme] || 0;
  $("#frame").style.transform = `scale(${Math.max(.15,scale)}) translateY(${bias}px)`;
}
new ResizeObserver(fit).observe($("#slot"));

function select(i) {
  design = (i+themes.length) % themes.length;
  buttons.forEach((b,j) => b.setAttribute("aria-pressed",j===design));
  const button = buttons[design];
  if (button.offsetLeft < rail.scrollLeft || button.offsetLeft + button.offsetWidth > rail.scrollLeft+rail.clientWidth) {
    rail.scrollTo({left:button.offsetLeft + (button.offsetWidth - rail.clientWidth)/2, behavior:reduced.matches?"instant":"smooth"});
  }
  $("#materials").hidden = themes[design][0]!=="pulse";
  $("#name").textContent = themes[design][1];
  $("#counter").textContent = String(design+1).padStart(2,"0") + " / " + String(themes.length).padStart(2,"0");
  render("enter");
}

function changeMode(value) {
  mode = value;
  for (const b of $("#modes").children) b.setAttribute("aria-pressed",b.dataset.mode===mode);
  render("layout");
}

function clearOrder() {
  clearTimeout(orderTimer);
  const request = widget.querySelector(".request");
  if (request) {
    request.hidden = true;
    widget.querySelector(".details").hidden = false;
  }
}

function conceal(value) {
  concealed = value;
  widget.style.opacity = value ? "0" : "";
  widget.setAttribute("aria-hidden",value);
  $("#hide").innerHTML = value ? icon("spark")+"Вернуть" : icon("hide")+"Скрытие";
}

function render(event) {
  const size = () => {
    const scale = new DOMMatrix(getComputedStyle($("#frame")).transform).a;
    return [widget.offsetWidth*scale, widget.offsetHeight*scale];
  };
  if (concealed) event = "enter";
  conceal(false);
  const [beforeW,beforeH] = size();
  clearOrder();
  stopEffects();
  const theme = themes[design][0];
  const song = trackAt(track);
  let old;
  const card = widget.querySelector(".card");
  if (event === "skip" && !reduced.matches) {
    // No cloned videos. Hold one outgoing image even when a local video is playing.
    old = card.cloneNode(false);
    const frame = screenBox.cloneNode(false);
    frame.append(cover.cloneNode());
    if (!canvas.hidden) {
      const foreground = canvas.cloneNode();
      foreground.getContext("2d").drawImage(canvas,0,0);
      frame.append(foreground);
    }
    old.append(frame,card.querySelector(".lower").cloneNode(true));
    if (custom && video.readyState >= 2 && mode==="clip") {
      const still = document.createElement("canvas");
      still.width = canvas.width;
      still.height = canvas.height;
      const scale = Math.min(still.width/video.videoWidth,still.height/video.videoHeight);
      const w = video.videoWidth*scale, h = video.videoHeight*scale;
      still.getContext("2d").drawImage(video,(still.width-w)/2,(still.height-h)/2,w,h);
      frame.replaceChildren(still);
      frame.style.borderRadius = "0";
    }
    old.style.setProperty("--played", widget.style.getPropertyValue("--played"));
    old.style.setProperty("--tone", widget.style.getPropertyValue("--tone"));
    old.querySelector(".request").remove();
  }
  const layout = document.createElement("template");
  layout.innerHTML = widgetMarkup(theme,track,mode);
  const next = layout.content.querySelector(".card");
  if (!card) {
    next.querySelector(".screen").replaceWith(screenBox);
    widget.append(layout.content);
  } else {
    // Leave the same screen and video connected when a design or layout changes.
    for(const child of [...widget.childNodes]) if (child!==card) child.remove();
    card.querySelector(".lower").replaceWith(next.querySelector(".lower"));
    next.remove();
    card.before(layout.content);
  }
  widget.className = "widget " + theme + " " + mode;
  widget.dataset.material = material;
  widget.classList.toggle("paused",paused);
  widget.style.setProperty("--tone",song.color);
  cover.src = song.art;
  cover.style.objectPosition = track===0 ? "80%" : "center";
  cover.hidden = mode==="clip" && !!custom;
  video.hidden = mode!=="clip" || !custom;
  canvas.hidden = mode!=="clip" || !!custom;
  fit();
  syncMedia();
  paint();
  if(event==="layout") {
    const [w,h] = size();
    const factor = (from,to) => Math.min(1.16, Math.max(.4,from/to)).toFixed(3);
    old = {scale:factor(beforeW,w)+" "+factor(beforeH,h)};
  }
  animateWidget(widget,theme,event,old);
}

function showOrder(accept = true) {
  stopEffects();
  clearOrder();
  conceal(false);
  const request = widget.querySelector(".request");
  const theme = themes[design][0];
  const heading = request.querySelector("strong");
  const sub = request.querySelector("span");
  const seal = request.querySelector(".seal");
  const details = widget.querySelector(".details");
  request.hidden = false;
  details.hidden = true;
  request.dataset.state = accept ? "accepted" : "rejected";
  heading.textContent = accept ? trackAt(track+1).title : "Заказ отклонён";
  sub.textContent = accept ? "Заказ от @mira" : "Трек недоступен";
  seal.innerHTML = outcomeIcon(accept);
  animateWidget(widget,theme,accept ? "order" : "reject");
  orderTimer = setTimeout(() => {
    clearOrder();
    if (!reduced.matches) details.animate([{opacity:0,translate:"0 7px"},{}],{duration:280});
  },2700);
}

function nextTrack() {
  elapsed = 0;
  track = (track+1)%tracks.length;
  render("skip");
}

function syncMedia() {
  $("#pause").innerHTML = paused ? icon("play")+"Играть" : icon("pause")+"Пауза";
  if (video.hidden || paused) video.pause();
  else if (video.paused) video.play().catch(e => {
    if (e.name!=="AbortError" && custom) restore("Не удалось воспроизвести видео. Попробуйте другой файл.");
  });
}

function togglePlayback() {
  if (concealed) { stopEffects(); conceal(false); }
  paused = !paused;
  widget.classList.toggle("paused",paused);
  syncMedia();
  paint();
  animateWidget(widget,themes[design][0],paused?"pause":"resume");
}

function stamp(n) {
  return Math.floor(n/60) + ":" + String(Math.floor(n%60)).padStart(2,"0");
}

function paint() {
  const details = widget.querySelector(".details");
  const duration = trackAt(track).length;
  widget.style.setProperty("--played", (100*elapsed/duration)+"%");
  if (widget.classList.contains("jelly")) drift(widget,elapsed);

  for (const time of details.querySelectorAll("time")) {
    const value = stamp(time.className==="elapsed" ? elapsed : duration);
    if(time.textContent!==value) time.textContent = value;
  }
  const t = elapsed*5;
  const levels = details.querySelectorAll(".bars i");
  levels.forEach((el,i) => {
    const power = .5 + .24*Math.sin(t*1.98+i*2.7) + .26*Math.sin(t*1.6+i*.6);
    const height = 6 + (10+27*Math.sin((i+1)*Math.PI/(levels.length+1)))*power;
    el.style.height = (paused ? 4 : height) + "px";
  });
  const needle = details.querySelector(".needle");
  if(needle) needle.style.rotate = (paused ? -47 : 21*Math.sin(t)+12*Math.cos(2.7*t))+"deg";
  const trace = details.querySelector(".wave");
  if(trace) drawWave(trace, t*.7, paused ? .08 : 1);
  if (!canvas.hidden) paintClip(canvas,track,elapsed);
}

let lastFrame;
function tick(now) {
  if (lastFrame===undefined) lastFrame = now;
  const dt = now-lastFrame;
  if (dt>=32) {
    lastFrame = now;
    if (!paused) {
      elapsed += dt/1000;
      if (elapsed>=trackAt(track).length) nextTrack();
      else paint();
    }
  }
  requestAnimationFrame(tick);
}

function notify(message) {
  clearTimeout(statusTimer);
  $("#status").textContent = message;
  statusTimer = setTimeout(() => $("#status").textContent = "",3500);
}
function releaseFile() {
  if (!custom) return;
  video.pause();
  video.removeAttribute("src");
  video.load();
  URL.revokeObjectURL(custom);
  custom = "";
}
function restore(message) {
  releaseFile();
  $("#reset").hidden = true;
  render("enter");
  if (message) notify(message);
}
$("#choose").onclick = () => $("#local").click();
$("#local").onchange = e => {
  const file = e.target.files[0];
  if(!file) return;
  releaseFile();
  custom = URL.createObjectURL(file);
  video.src = custom;
  $("#reset").hidden = false;
  changeMode("clip");
  e.target.value = "";
};
$("#reset").onclick = () => restore();
video.onerror = () => {
  if(custom) restore("Браузер не смог открыть клип. Попробуйте другой формат.");
};

function menu(open) {
  $("#choices").hidden = !open;
  $("#background").setAttribute("aria-expanded",open);
}
$("#background").onclick = () => menu($("#choices").hidden);
for (const b of $("#choices").children) b.onclick = () => {
  document.body.dataset.bg = b.dataset.bg;
  for (const choice of $("#choices").children) choice.setAttribute("aria-pressed",choice===b);
  menu(false);
  $("#background").focus();
};
document.addEventListener("click", e => {
  if (!e.target.closest(".picker")) menu(false);
});
$("#expand").hidden = !document.fullscreenEnabled;
$("#expand").onclick = async () => {
  try {
    if(document.fullscreenElement) await document.exitFullscreen();
    else await document.documentElement.requestFullscreen();
  } catch { notify("Полноэкранный режим недоступен в этом окне."); }
};
document.onfullscreenchange = () => {
  const btn = $("#expand");
  btn.innerHTML = icon(document.fullscreenElement?"shrink":"expand");
  btn.title = document.fullscreenElement?"Выйти из полноэкранного режима":"На весь экран";
  btn.setAttribute("aria-label",btn.title);
};

for(const b of $("#modes").children) b.onclick = () => changeMode(b.dataset.mode);
$("#enter").onclick = () => render("enter");
$("#skip").onclick = nextTrack;
$("#order").onclick = () => showOrder(true);
$("#reject").onclick = () => showOrder(false);
$("#hide").onclick = () => {
  if (concealed) return render("enter");
  clearOrder();
  stopEffects();
  conceal(true);
  animateWidget(widget,themes[design][0],"hide");
};
for (const b of $("#materials").children) b.onclick = () => {
  material = b.dataset.material;
  widget.dataset.material = material;
  for(const other of $("#materials").children) other.setAttribute("aria-pressed",other===b);
  if (concealed) render("enter");
  else animateWidget(widget,"pulse","material");
};
$("#pause").onclick = togglePlayback;
$("#prev").onclick = () => select(design-1);
$("#next").onclick = () => select(design+1);
document.addEventListener("keydown", e => {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.key==="Escape" && !$("#choices").hidden) { menu(false); $("#background").focus(); }
  if (e.key==="ArrowLeft" || e.key==="ArrowRight") {
    e.preventDefault();
    select(design+(e.key==="ArrowLeft"?-1:1));
    if (rail.contains(document.activeElement)) buttons[design].focus({preventScroll:true});
  }
  if (e.code==="Space" && !e.target.matches("button:focus-visible")) {
    e.preventDefault();
    if(!e.repeat) togglePlayback();
  }
});
let start;
$("#stage").addEventListener("touchstart", e => { start = e.touches[0]; },{passive:true});
$("#stage").addEventListener("touchend", e => {
  if (!start) return;
  const end = e.changedTouches[0], dx = end.clientX-start.clientX;
  if (Math.abs(dx)>50 && Math.abs(dx)>Math.abs(end.clientY-start.clientY)) select(design-Math.sign(dx));
  start = null;
});
reduced.addEventListener("change", () => {
  if (reduced.matches) {
    stopEffects();
    if(!paused) togglePlayback();
  }
});
document.addEventListener("visibilitychange",() => { lastFrame=undefined; });
select(0);
requestAnimationFrame(tick);

function bars(count) {
  return `<div class="bars" aria-hidden="true">${"<i></i>".repeat(count)}</div>`;
}

// Line endpoints share a single 24 × 24 view box. No font metrics affect the center.
function outcomeIcon(accepted) {
  const d = accepted ? "M4 12l5 5L20 6" : "M5 5L19 19M19 5L5 19";
  return `<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="${d}"/></svg>`;
}

const record = '<div class="record"><i></i></div><div class="arm"></div>';
const flower = '<i class="daisy">' + Array.from({length: 9}, (_,i) =>
  `<i style="rotate:${i * 40}deg"></i>`).join("") + '</i>';
const leaves = `<svg class="leaves" viewBox="0 0 90 84" fill="#accb93">
  <path d="M88 3C28 4 9 23 5 82" stroke="#90b78d" fill="none" stroke-width="2"/>
  <path d="M65 6Q75 31 94 18Q82 5 65 6M44 11Q43 30 68 30Q64 12 44 11M32 17Q47 11 44 -9Q23 3 32 17M11 45Q29 36 20 14Q6 26 11 45M11 48Q26 26 45 45Q30 56 11 48M6 67Q28 54 32 66Q22 78 6 67"/>
</svg>`;
const bouquet = `<div class="sprig">${leaves}${flower}</div><div class="sprig opposite">${leaves}${flower}</div>`;
const wave = `<svg class="wave" viewBox="0 0 440 54" preserveAspectRatio="none" fill="none">
  <path stroke="#9473ff"/><path stroke="#ef9aff"/><path stroke="#64f9ff"/></svg>`;
const gauge = `<svg class="gauge" viewBox="0 0 92 52">
  <path fill="none" stroke="#6b4026" stroke-width="6" stroke-dasharray="1 3" d="M7 25Q43 -6 85 25"/>
  <path fill="none" stroke="#c24122" stroke-width="6" stroke-dasharray="1.5 2" d="M66 14Q77 17 85 25"/>
  <text x="46" y="34" text-anchor="middle" fill="#613416" font-size="10">VU</text>
  <path class="needle" d="M46 51V8" stroke="#321608" stroke-width="1.8"/>
  <circle cx="46" cy="51" r="6" fill="#5c2a15"/></svg>`;
const heart = `<svg class="heart" viewBox="0 0 60 50" fill="none">
  <path pathLength="1" d="M31 46Q-8 22 6 10Q19 -1 30 21Q42 -7 54 6Q65 19 29 44L14 33" stroke="currentColor" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>
</svg>`;

// Keep the video in a separate rectangle. Every ornament and notice lives outside it.
function widgetFace(theme, mode, picture, song = {}, request = {}) {
  // The standalone gallery supplies static demo strings. Live metadata is set via textContent.
  const title = `<div class="info"><strong>${song.title || ""}</strong><span>${song.artist || ""}</span></div>`;
  const small = picture(0, "small");
  const clock = '<time class="elapsed"></time>';
  const duration = '<time class="duration"></time>';
  const remaining = '<time class="remaining"></time>';
  const progress = '<div class="progress"><b></b></div>';
  const timeline = `<div class="timeline">${clock}${progress}${duration}</div>`;
  const footers = {
    deck: small + title + bars(13) + timeline,
    vinyl: `<div class="turntable">${record.replace("<i></i>", "<i>"+small+"</i>")}</div>` + title + gauge + timeline,
    print: title + heart + timeline,
    garden: flower + title + timeline,
    pulse: title + clock + wave + progress,
    neo: title + bars(6) + `<div class="timeline">${clock}${progress}${remaining}</div>`,
    relic: title + remaining,
    zine: title + bars(6) + remaining,
    jelly: title + (mode==="mini" ? clock : timeline),
    cat: title + (mode==="mini" ? bars(6) :
      `<div class="fishline">${clock}<div class="string"><i>${fish}</i></div>${duration}</div>`)
  };
  const top = {
    deck: picture(2,"back far") + picture(1,"back near"), print: '<i class="tape"></i>',
    garden: bouquet+'<div class="petals">'+'<b></b>'.repeat(9)+'</div>',
    jelly: `<div class="swimmer">${jellyfish()}</div>` + bubbles +
      `<div class="pearl">${picture(1,"next-cover")}</div>`,
    cat: tail + tabby
  };
  return `${top[theme] || nocturneDecor(theme)}
    <div class="card">
      <div class="screen"></div>
      <div class="lower">
        ${theme==="pulse"?'<i class="sweep"></i>':""}
        <div class="details">${footers[theme]}</div>
        <div class="request" hidden>${picture(1, "small")}
          <div class="info"><strong>${request.title || ""}</strong><span>${request.credit || ""}</span></div>
          <div class="seal">${outcomeIcon(true)}</div>
        </div>
      </div>
    </div>`;
}

function drawWave(svg, phase, level) {
  svg.querySelectorAll("path").forEach((path, i) => {
    let line = "";
    for (let x = 0; x <= 440; x += 2) {
      const t = x / 440;
      const shape = Math.sin(t*Math.PI) * Math.sin(t*7 + phase*.25 + i*.27);
      const y = 27 + 26 * level * shape * Math.sin(t*21 - phase + i*1.22);
      line += (x ? "L" : "M") + x + " " + y.toFixed(1);
    }
    path.setAttribute("d", line);
  });
}

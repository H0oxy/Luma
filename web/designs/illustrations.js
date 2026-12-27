function jellyfish(icon = false) {
  const id = icon ? "tiny" : "aqua";
  const arms = Array.from({length:10},(_,i) => {
    const x = 26+i*9;
    return `<path class="filament" d="M${x} 60q-12 21 3 44t-5 38"
      stroke="${["#93ffff","#a4a8ff","#e4ccff"][i%3]}" stroke-width="${i%3===0?2.3:1.1}"/>`;
  }).join("");
  return `<svg class="jellyfish" viewBox="0 0 132 182" aria-hidden="true">
    <defs>
      <radialGradient id="${id}-shell" cx=".35" cy=".2" r=".82">
        <stop stop-color="#f0ffff"/><stop offset=".18" stop-color="#83faff"/>
        <stop offset=".54" stop-color="#309ee9" stop-opacity=".85"/>
        <stop offset=".78" stop-color="#6b5bdf" stop-opacity=".72"/>
        <stop offset="1" stop-color="#c1a6ff"/>
      </radialGradient>
      <linearGradient id="${id}-silk" x2="0" y2="1">
        <stop stop-color="#92ffff"/><stop offset=".48" stop-color="#c5a5ff"/>
        <stop offset="1" stop-color="#f5a1ff" stop-opacity=".2"/>
      </linearGradient>
    </defs>
    <g fill="none" stroke-linecap="round">
      <g opacity=".86">${arms}</g>
      <g stroke="url(#${id}-silk)" opacity=".91">
        <path class="tendril" stroke-width="8" d="M55 60Q36 92 52 111T51 153"/>
        <path class="tendril" stroke-width="5" d="M72 60Q94 92 74 111T80 145"/>
        <path class="tendril" stroke-width="7" d="M87 61Q60 92 85 109T76 157"/>
      </g>
    </g>
    <g class="bell">
      <path d="M13 68C4 15 63 -7 97 14Q122 29 120 64Q120 81 110 75Q102 68 95 78Q85 85 78 77Q68 69 60 77Q51 85 41 78Q33 71 23 76Q15 79 13 68"
        fill="url(#${id}-shell)" stroke="#bafcff" stroke-width="2"/>
      <path d="M16 69C30 56 94 52 118 68M45 73C31 42 46 15 61 11M80 71Q97 31 69 11M65 70V9M24 64Q26 23 54 14M105 64Q98 25 78 14" stroke="#dcfdff" opacity=".48" fill="none"/>
      <path d="M23 62Q64 51 109 62L97 73Q83 66 66 72Q55 67 42 72Z" fill="#e6c6ff" opacity=".57"/>
      <path d="M26 37Q41 13 64 16" stroke="#e8ffff" stroke-width="4" fill="none" stroke-linecap="round"/>
      <g fill="#f0ffff">${Array.from({length:17},(_,i)=>
        `<circle cx="${26+5*i}" cy="${48+7*Math.sin(i*17)}" r="${i%3===0?1.7:.9}"/>`).join("")}</g>
    </g>
  </svg>`;
}

const bubbles = '<div class="bubbles" aria-hidden="true">' +
  Array.from({length:9},(_,i)=>`<i style="--n:${i}"></i>`).join("") + '</div>';

function drift(widget, time) {
  // A contraction travels down the strands at different speeds.
  const svg = widget.querySelector(".jellyfish");
  const phase = time*2.7;
  svg.querySelectorAll(".filament,.tendril").forEach((path,i) => {
    const x = i<10 ? 26+i*9 : 48+(i-10)*18;
    const length = i<10 ? 66+(i*29)%50 : 63+i%3*13;
    let d = "M"+x+" 59";
    for (let j=1; j<=12; j++) {
      const t = j/12;
      const dx = (5+7*t)*Math.sin(phase - 8*t + i*.84) + 10*t*Math.sin(phase*.54-2*t);
      d += " L"+(x+dx).toFixed(1)+" "+(59+t*length).toFixed(1);
    }
    path.setAttribute("d",d);
  });
  svg.querySelector(".bell").style.scale = (1+.075*Math.sin(phase))+" "+(1-.09*Math.sin(phase));
}

const tail = `<svg class="tail" viewBox="0 0 103 146" aria-hidden="true">
  <path d="M10 128C104 146 92 74 64 55C35 33 65 6 83 21" fill="none" stroke="#4b2720" stroke-width="32" stroke-linecap="round"/>
  <path d="M10 128C104 146 92 74 64 55C35 33 65 6 83 21" fill="none" stroke="#ffa746" stroke-width="25" stroke-linecap="round"/>
  <path d="M83 21Q73 13 63 18" fill="none" stroke="#fff1cd" stroke-width="25" stroke-linecap="round"/>
  <path d="M62 64 80 50 86 57 70 76ZM72 87 96 81 98 92 72 97ZM66 107 88 117 81 126 59 115Z" fill="#d76024"/>
</svg>`;
const paw = `<svg class="paw" viewBox="0 0 48 32" aria-hidden="true">
  <path d="M3 19C3 -2 41 -6 45 16C47 27 38 32 30 28Q24 32 18 28C9 32 3 26 3 19Z" fill="#fff1cf" stroke="#50291e" stroke-width="3"/>
  <path d="M17 28Q13 24 16 19M30 28Q34 24 31 19" fill="none" stroke="#50291e" stroke-linecap="round" stroke-width="2.4"/>
</svg>`;
const kitten = `<svg class="kitten" viewBox="0 0 174 121" aria-hidden="true">
  <g stroke="#49261f" stroke-linejoin="round" stroke-linecap="round" stroke-width="4">
    <path d="M24 77Q14 5 88 5Q154 5 152 77" stroke-width="12" fill="none"/>
    <path d="M24 77Q14 5 88 5Q154 5 152 77" stroke-width="5" stroke="#aa8ded" fill="none"/>
    <path d="M28 66L30 13Q31 3 40 8L66 29Q87 23 108 29L136 8Q145 3 145 15L147 68C169 133 6 133 28 66Z" fill="#ffa445"/>
    <path d="M39 21 57 34 39 44ZM136 21 118 34 136 44Z" fill="#ffad98" stroke="none"/>
    <path d="M67 31 77 30 76 46ZM82 29H93L87 50ZM99 30 109 32 97 46ZM32 57 48 64 30 68ZM145 58 128 65 145 68Z" fill="#cf5d28" stroke="none"/>
    <path d="M49 105C53 97 51 77 72 75Q87 71 102 75C124 78 119 97 125 105Q85 124 49 105Z" fill="#ffeac9" stroke="none"/>
    <g class="cat-eyes" fill="#402323" stroke="none">
      <ellipse cx="60" cy="70" rx="6" ry="8"/><ellipse cx="114" cy="70" rx="6" ry="8"/>
      <circle cx="58" cy="67" r="2" fill="#fff"/><circle cx="112" cy="67" r="2" fill="#fff"/>
    </g>
    <path class="dream" d="M52 69Q61 76 68 69M106 69Q114 76 122 69" fill="none"/>
    <path d="M83 77Q87 75 91 77L87 81Z" stroke-width="2.5" fill="#5b3122"/>
    <path d="M76 84Q81 91 87 81Q94 91 99 84" stroke-width="3" fill="none"/>
    <g stroke="none" fill="#ef754a"><ellipse cx="50" cy="83" rx="9" ry="4"/><ellipse cx="124" cy="83" rx="9" ry="4"/></g>
    <path d="M37 78 14 74M38 85 17 89M137 78 160 74M137 85 157 89" stroke-width="2.8"/>
    <g fill="#a28ae2">
      <rect x="8" y="49" width="23" height="39" rx="10"/><rect x="143" y="49" width="23" height="39" rx="10"/>
      <path d="M16 57V76M151 57V76" stroke="#e6dcff" stroke-width="4"/>
    </g>
  </g>
</svg>`;
const tabby = `<div class="tabby">${kitten}${paw}${paw}<i class="sleep">z</i></div>`;
const fish = `<svg class="fish" viewBox="0 0 40 24"><path d="M0 2 11 8Q25 -7 40 12Q26 30 11 16L0 22Z" fill="currentColor"/><circle cx="30" cy="10" r="2" fill="white"/></svg>`;

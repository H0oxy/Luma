// The same physical action introduces the design and hands off between songs.
// An outgoing card is a still. The only live decoder stays in the destination.
function changeScene(widget, theme, old, helpers) {
  const {effect, reveal, lift, smooth, spring, swift, scatter} = helpers;
  const card = widget.querySelector(".card");
  const part = selector => card.querySelector(selector);
  const W = widget.offsetWidth, H = widget.offsetHeight;
  const mini = widget.classList.contains("mini");
  const linear = "linear";
  if (old) {
    old.classList.add("outgoing");
    old.setAttribute("aria-hidden","true");
    widget.append(old);
  }
  function prop(name, content="") {
    const layer = document.createElement("div");
    layer.className = "prop "+name;
    layer.setAttribute("aria-hidden","true");
    if (typeof content==="string") layer.innerHTML = content;
    else layer.append(content);
    widget.append(layer);
    return layer;
  }
  function retire(el, frames, duration, delay=0, easing=smooth) {
    if (!el) return;
    effect(el, frames, duration, delay, easing).onfinish = () => el.remove();
  }
  const cover = () => {
    const image = part(".cover").cloneNode();
    image.hidden = false;
    image.style.removeProperty("object-position");
    image.className = "album";
    return image;
  };

  function deal() {
    if (old) {
      retire(old,[{}, {translate:"-54% -8%",rotate:"-17deg",offset:.47},
        {translate:"-74% 8%",rotate:"-25deg",scale:".84",opacity:0}],790,0,swift);
      reveal(card,{transform:"translate(-3%,-4%) rotate(-7deg) scale(.96)"},890,45,spring);
      reveal(".near",{transform:"translate(3%,-4%) rotate(7deg)"},800,85);
      reveal(".far",{scale:".72",opacity:0},550,135);
    } else {
      reveal(widget,{translate:"0 65px",scale:".72",opacity:0},620,0,spring);
      for(const [i,sel] of [".near",".far"].entries()) reveal(sel,{transform:"none"},650,200+i*90,spring);
    }
  }

  function develop() {
    // Paper advances at the exact rate at which it is unmasked below the rollers.
    const slot = prop("printer",'<i></i><b></b>');
    retire(slot,[{scale:".12 .7",opacity:0},{scale:"1",opacity:1,offset:.12},
      {scale:"1",opacity:1,offset:.79},{scale:".68 .3",opacity:0}],1260,0,linear);
    retire(old,[{}, {translate:"0 5%",rotate:"2deg",offset:.31},
      {translate:"16% 98%",rotate:"14deg",opacity:0}],640,0,swift);
    const feed = [0,.08,.32,.54,.73,.92,1].map((p,i) => ({
      offset:[0,.13,.29,.51,.69,.83,1][i], translate:"0 "+(p-1)*100+"%",
      clipPath:"inset("+(1-p)*100+"% 0 0)"
    }));
    effect(card,feed,860,155,linear);
    reveal(".tape",{scale:"0 1",rotate:"14deg",opacity:0},420,1010);
    reveal(part(".screen"),{filter:"saturate(0) brightness(2.4) contrast(.45)"},1020,640);
    reveal(part(".info"),{clipPath:"inset(0 100% 0 0)"},710,470);
    reveal(part(".heart path"),{strokeDashoffset:1},650,830,linear);
  }

  function exchangeRecord() {
    const deck = part(".turntable");
    const start = deck.offsetWidth;
    const size = mini ? 107 : Math.min(213,W*.46);
    const left = card.offsetLeft + part(".lower").offsetLeft + part(".details").offsetLeft + deck.offsetLeft;
    const top = card.offsetTop + part(".lower").offsetTop + part(".details").offsetTop + deck.offsetTop;
    const dock = `translate(${left+start/2-size/2}px,${top+start/2-size/2}px) scale(${start/size})`;
    const place = (x,r=0) => `translate(${W*x-size/2}px,${(H-size)/2}px) rotate(${r}deg)`;
    if (old) {
      effect(old.querySelector(".arm"),[{},{rotate:"-9deg"},{rotate:"-9deg"}],830);
      effect(old.querySelector(".record"),[{}, {scale:"1.18",offset:.25},
        {translate:"-240% -18%",rotate:"-225deg",offset:.86},{opacity:0,translate:"-240% -18%"}],650,130);
      retire(old,[{opacity:1},{opacity:0}],240,530);
    } else reveal(card,{clipPath:"inset(0 0 100%)"},550);
    // The label in the sleeve and on the turntable is the same album image.
    const lp = prop("pressing", part(".record").cloneNode(true));
    const sleeve = prop("jacket",cover());
    for (const el of [sleeve,lp]) el.style.width = size+"px";
    const unpack = [{transform:place(.86,9)+" scale(.36)",opacity:0},
      {transform:place(.56),opacity:1,offset:.29}];
    retire(sleeve,[...unpack, {transform:place(.74,4),offset:.56,opacity:1},
      {transform:place(.93,13)+" scale(.42)",offset:.84,opacity:0},
      {transform:place(.93,13)+" scale(.42)",opacity:0}],1300,85,linear);
    retire(lp,[...unpack,{transform:place(.32,-97),offset:.56},
      {transform:dock+" rotate(-360deg)"}],1300,85,linear);
    effect(part(".record"),[{opacity:0},{opacity:1}],45,1360);
    reveal(part(".arm"),{rotate:"-9deg"},500,1350,swift);
    reveal(part(".needle"),{rotate:"-42deg"},720,1340,spring);
    reveal(part(".info"),{clipPath:"inset(0 100% 0 0)"},590,820);
  }

  function bloom() {
    const blossom = prop("blossom");
    const petals = 14;
    const radius = Math.hypot(W,H)*.55;
    blossom.style.setProperty("--size",radius+"px");
    for(let i=0;i<petals;i++) {
      const petal = document.createElement("i");
      blossom.append(petal);
      const turn = 360*i/petals;
      const pose = (scale,distance,angle) =>
        `rotate(${turn+angle}deg) translateY(-${distance}px) scale(${scale})`;
      effect(petal,[{transform:pose(.025,0,-38),opacity:0},
        {transform:pose(.36,0,-16),opacity:1,offset:.17},
        {transform:pose(1,0,0),offset:.44},
        {transform:pose(1,0,3),offset:.51},
        {transform:pose(.86,radius*.57,6),opacity:1,offset:.76},
        {transform:pose(.49,radius*1.25,28),opacity:0}],1160,40*(i%3),linear);
    }
    const pollen = document.createElement("b");
    blossom.append(pollen);
    effect(pollen,[{scale:"0"},{scale:"1.06",offset:.51},{scale:"0"}],915,0,linear);
    retire(blossom,[{opacity:1},{opacity:1,offset:.86},{opacity:0}],1250,0,linear);
    if(old) retire(old,[{opacity:1},{opacity:0}],65,540);
    else effect(card,[{clipPath:"circle(0%)"},{clipPath:"circle(80%)"}],920,210);
    for(const [i,sel] of [".sprig",".opposite"].entries()) {
      reveal(sel,{rotate:"-110deg",scale:".05"},770,530+135*i,spring);
    }
    scatter(650);
  }

  function scan() {
    // The mask and luminous trace use the same timeline and easing.
    const beam = prop("scanner");
    const bars = mini ? 24 : 62;
    for(let i=0;i<bars;i++) {
      const bar = document.createElement("i");
      const phase = i*.69;
      const width = 8+Math.pow(Math.cos(phase),2)*28+Math.pow(Math.sin(i*.18),4)*64;
      bar.style.width = width+"px";
      bar.style.background = `hsl(${185+125*i/bars} 100% 79%)`;
      beam.append(bar);
      effect(bar,Array.from({length:10},(_,k)=>({
        scale:(.16+.84*Math.abs(Math.sin(k*1.2+phase)))+" 1"
      })),980,0,linear);
    }
    const traverse = "cubic-bezier(.36,.09,.58,.96)";
    if (old) retire(old,[{clipPath:"inset(0 0 0 0)"},{clipPath:"inset(0 0 0 100%)"}],1020,0,traverse);
    effect(card,[{clipPath:"inset(0 100% 0 0)"},{clipPath:"inset(0 0 0 0)"}],1020,0,traverse);
    retire(beam,[{left:"0%"},{left:"100%"}],1020,0,traverse);
    effect(beam,[{opacity:0},{opacity:1,offset:.12},{opacity:1,offset:.84},{opacity:0}],1020,0,linear);
    reveal(part(".wave"),{scale:"1 3",filter:"brightness(2)"},690,510);
  }

  function surface() {
    // Surface the bubble that held the next cover. A new small one takes its place.
    const preview = widget.querySelector(".pearl");
    const diameter = preview.offsetWidth;
    const pos = (x,y,scale) =>
      `translate(${x-diameter/2}px,${y-diameter/2}px) scale(${scale})`;
    const source = pos(preview.offsetLeft+diameter/2,preview.offsetTop+diameter/2,1);
    const target = pos(W/2,H/2,mini ? 1.8 : 3.2);
    const bubble = prop("pearl rising",cover());
    const pop = prop("pop");
    const size = Math.hypot(W,H)*1.12;
    pop.style.width = size+"px";
    retire(bubble,[{transform:source,opacity:1},
      {transform:pos(W*.57,H*.48,mini?1.2:1.75),offset:.36},
      {transform:target,offset:.81,opacity:1},
      {transform:target+" scale(1.31)",opacity:0}],890,0,swift);
    retire(pop,[{scale:".11",opacity:0},{scale:".25",opacity:.93,offset:.14},
      {scale:"1",opacity:0}],720,650);
    reveal(preview,{scale:"0",translate:"15px 20px"},680,840,spring);
    effect(".swimmer",[{}, {translate:"-10px -9px",rotate:"-22deg",offset:.37},
      {translate:"7px 4px",rotate:"12deg",offset:.75},{}],1300);
    if(old) {
      old.style.zIndex = "-1";
      retire(old.querySelector(".lower"),[{opacity:1},{opacity:0}],180,mini?380:575);
      reveal(part(".lower"), {opacity:0,translate:"0 7px"},320,760);
      retire(old,[{opacity:1},{opacity:0}],130,1080);
    }
    effect(card,[{clipPath:"circle(0% at 50% 50%)"},{clipPath:"circle(78% at 50% 50%)"}],610,680);
    for(let i=0;i<18;i++) {
      const drop=prop("drop");
      const a=i*2*Math.PI/18;
      const to = d => `translate(${Math.cos(a)*d*W}px,${Math.sin(a)*d*H}px)`;
      retire(drop,[{transform:to(.07),opacity:0},
        {transform:to(.27)+" scale("+(1+i%3*.45)+")",opacity:1,offset:.38},
        {transform:to(.52)+" scale(.2)",opacity:0}],560+i%4*85,685+i%3*35);
    }
  }

  function scratch() {
    // Split the outgoing still along the actual path of the paw.
    const art = widget.classList.contains("art");
    const ax = W*(mini ? .17 : art ? .94 : .62), ay = H*(mini ? .49 : art ? .19 : -.025);
    const dx = W*(mini ? .73 : art ? -.84 : -.45), dy = H*(mini ? .07 : art ? .66 : .96);
    const length = Math.hypot(dx,dy);
    const angle = Math.atan2(-dx,dy)*180/Math.PI;
    const reach = prop("reach",paw);
    const marks = prop("claws","<i></i><i></i><i></i>");
    for (const layer of [reach,marks]) {
      layer.style.left = ax+"px";
      layer.style.top = ay+"px";
      layer.style.rotate = angle+"deg";
    }
    // The paw pulls back while the scratches run on across the image.
    const short = Math.min(length*.47,mini ? 113 : 171);
    retire(reach,[{height:"0px",opacity:0},{height:"34px",opacity:1,offset:.19},
      {height:short+"px",offset:.5,opacity:1},{height:"56px",offset:.85,opacity:1},
      {height:"0px",opacity:0}],670,0,linear);
    retire(marks,[{height:"0px",opacity:0},{height:"26px",opacity:1,offset:.2},
      {height:length+"px",offset:.62,opacity:1},{height:length+"px",opacity:0}],800,0,linear);
    const jagged = Array.from({length:47},(_,j)=>{
      const p = j/46;
      const jag = Math.sin(j*23)*4 + Math.sin(j*3)*6;
      const x = mini ? p*W : ax+dx*(p*H-ay)/dy+jag;
      const y = mini ? ay+dy*(p*W-ax)/dx+jag : p*H;
      return x.toFixed(1)+"px "+y.toFixed(1)+"px";
    }).join(",");
    if (old) {
      const half = old.cloneNode(true);
      const sources = old.querySelectorAll("canvas");
      half.querySelectorAll("canvas").forEach((el,i)=>el.getContext("2d").drawImage(sources[i],0,0));
      widget.append(half);
      reveal(part(".info"),{opacity:0},230,810);
      old.style.clipPath = "polygon("+jagged+(mini?",100% 0,0 0)":",0 100%,0 0)");
      half.style.clipPath = "polygon("+jagged+(mini?",100% 100%,0 100%)":",100% 100%,100% 0)");
      half.classList.replace("outgoing","torn");
      for(const [i,piece] of [old,half].entries()) {
        const d = i ? 1 : -1;
        retire(piece,[{}, {translate:mini?"0 "+d*23+"%":d*9+"% 0",offset:.44,opacity:1},
          {translate:d*26+"% "+d*55+"%",rotate:d*13+"deg",opacity:0}],670,455,"cubic-bezier(.36,.04,.5,.95)");
      }
    } else {
      reveal(card,{clipPath:mini?"inset(0 100% 0 0)":"inset(0 0 100% 0)"},500,90,swift);
      reveal(".tabby",{translate:"0 -24px",scale:".35",opacity:0},435,0,spring);
    }
    lift(".kitten",[{rotate:mini?"15deg":"-15deg",translate:"0 6px"},{rotate:"6deg"}],1010);
    lift(".tail",[{rotate:"-28deg"},{rotate:"13deg"}],1110);
    effect(".tabby .paw:nth-child(3)",[{opacity:0},{opacity:0,offset:.8},{opacity:1}],680,0,linear);
  }

  const change = {deck:deal,print:develop,vinyl:exchangeRecord,garden:bloom,
    pulse:scan,jelly:surface,cat:scratch};
  change[theme]();
}

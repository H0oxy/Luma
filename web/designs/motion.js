function createWidgetMotion() {
  // One set of effects at a time, including on rapid repeats or a new selection.
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  let effects = [];
  let active;
  function stopEffects() {
    for (const effect of effects) effect.cancel();
    effects = [];
    active?.querySelectorAll(".outgoing,.torn,.prop").forEach(node => node.remove());
  }

  function animateWidget(widget, theme, event, old) {
    if (reduced.matches) return;
    active = widget;
    const node = selector => widget.querySelector(selector);
    const smooth = "cubic-bezier(.2,.8,.25,1)";
    const spring = "cubic-bezier(.2,1.32,.42,1)";
    const swift = "cubic-bezier(.55,.02,.23,1)";
    const effect = (target, frames, ms=600, delay=0, easing=smooth) => {
      const part = typeof target === "string" ? node(target) : target;
      if (!part) return;
      const fill = event === "hide" ? "both" : "backwards";
      const animation = part.animate(frames,{duration:ms, delay, easing, fill});
      effects = effects.filter(a=>a.playState!=="finished");
      effects.push(animation);
      return animation;
    };
    const reveal = (part,from,ms,delay,easing) => {
      // Clip paths only interpolate between matching shapes.
      const to = from.clipPath ? {clipPath:"inset(0)"} : {};
      return effect(part,[from,to],ms,delay,easing);
    };
    const lift = (part, frames, ms=820) => effect(part,[{},...frames,{}],ms,0,swift);

    const sweep = () => effect(".sweep",[{translate:"-80% 0",opacity:0},
      {opacity:.85,offset:.46},{translate:"80% 0",opacity:0}],790);
    const scatter = (delay=0) => widget.querySelectorAll(".petals b").forEach((leaf,i) => {
      const right = i%2;
      const dx = (right ? -1 : 1)*(32+i*8);
      leaf.style.left = right ? "99%" : "0";
      leaf.style.top = right ? "90%" : "6%";
      effect(leaf,[{opacity:0,translate:"0 0",rotate:"0deg"},
        {opacity:1,translate:dx/3+"px -20px",rotate:"57deg", offset:.26},
        {opacity:.84,translate:dx+"px 10px",rotate:"174deg",offset:.64},
        {opacity:0,translate:dx*1.25+"px 62px",rotate:"315deg"}],930+i*40,delay+65*i);
    });

    if (theme==="neo" || theme==="relic" || theme==="zine") {
      nocturneMotion(widget,theme,event,old,{effect,reveal,lift,spring,swift});
      return;
    }
    if (event === "skip" || event === "enter") {
      changeScene(widget,theme,old,{effect, reveal, lift, smooth, spring, swift, scatter});
      return;
    }
    if (event === "hide") {
      // conceal() has set the final opacity. Keep it visible during the exit only.
      const mini = widget.classList.contains("mini");
      const vanish = (ms,delay=0) => effect(widget,[{opacity:1},{opacity:0}],ms,delay);
      switch(theme) {
        case "deck":
          for(const sel of [".near",".far"]) effect(sel,[{},{transform:"none"}],360);
          effect(widget,[{opacity:1},{opacity:1,offset:.46},
            {translate:"0 45px",scale:".65",rotate:"6deg",opacity:0}],730,0,swift);
          break;
        case "print":
          effect(".tape",[{},{translate:"-40% -16px",rotate:"-22deg",scale:"0 1"}],320);
          effect(".card",[{transformOrigin:"78% 0",rotate:"0deg"},
            {transformOrigin:"78% 0",rotate:"-12deg",translate:"0 8%",offset:.45},
            {rotate:"-21deg",translate:"-15% 104%"}],640,190,"ease-in");
          vanish(200,640);
          break;
        case "vinyl": {
          const pivot = mini ? "52px 41px" : "65px calc(100% - 57px)";
          effect(".arm",[{}, {rotate:"-12deg"}],260);
          effect(".record",[{}, {rotate:"-300deg"}],810,0,"ease-out");
          effect(".card",[{clipPath:"circle(130% at "+pivot+")"},
            {clipPath:"circle(45px at "+pivot+")",offset:.72},
            {clipPath:"circle(0px at "+pivot+")"}],800,80,swift);
          vanish(70,810);
          break;
        }
        case "garden":
          scatter();
          effect(".card",[{clipPath:"circle(140% at 96% 95%)"},
            {clipPath:"circle(0% at 96% 95%)"}],700,0,swift);
          effect(".sprig",[{}, {scale:".01",rotate:"84deg"}],380);
          effect(".opposite",[{}, {scale:"1.3",offset:.53},{scale:"0",rotate:"-110deg"}],720,190);
          vanish(180,760);
          break;
        case "pulse":
          effect(".wave",[{},{scale:"1 .045"}],290);
          effect(widget,[{opacity:1},{opacity:1,clipPath:"inset(0)",offset:.21},
            {opacity:1,clipPath:"inset(49.5% 0)",filter:"brightness(3)",offset:.64},
            {opacity:0,clipPath:"inset(50% 48%)",filter:"brightness(4)"}],650,0,"ease-in-out");
          break;
        case "jelly":
          effect(".card",[{clipPath:"circle(80%)"},{clipPath:"circle(0%)"}],620,0,swift);
          effect(".pearl",[{}, {translate:"5px -95px",scale:"0"}],690);
          effect(".bell",[{scale:"1"},{scale:"1.3 .74"},{scale:".71 1.35"}],570,0,swift);
          effect(".swimmer",[{}, {translate:"0 14px",offset:.37},
            {translate:"-34px -210px",rotate:"-21deg"}],960,0,"ease-in");
          vanish(290,715);
          break;
        case "cat":
          if(!mini) {
            effect(".card",[{clipPath:"inset(0)"},{clipPath:"inset(100% 0 0)"}],490,150,swift);
            effect(".tabby",[{}, {translate:"0 "+widget.offsetHeight+"px"}],490,150,swift);
          } else effect(".card",[{clipPath:"inset(0)"}, {clipPath:"inset(0 100% 0 0)"}],540,70,swift);
          effect(".tail",[{}, {rotate:"-67deg",scale:"0"}],380);
          effect(".kitten",[{}, {scale:"1.18 .82",offset:.74},{translate:"0 56px"}],825,0,"ease-in");
          vanish(200,645);
          break;
      }
      return;
    }
    if (event === "layout") {
      // The media stays connected. Each theme settles around the new frame.
      switch(theme) {
        case "deck":
          reveal(widget,{rotate:"-5deg",scale:old.scale},530,0,spring);
          for(const sel of [".near",".far"]) reveal(sel,{transform:"none"},720,70,spring);
          break;
        case "print":
          reveal(".card",{transform:"perspective(850px) rotateY(-84deg)"},560,0,swift);
          reveal(".tape",{scale:"0 1"},490,360);
          reveal(".heart path",{strokeDashoffset:1},620,300,"linear");
          break;
        case "vinyl":
          effect(".card",[{clipPath:"inset(100% 0 0 0)"},{clipPath:"inset(0)"}],580,0,swift);
          reveal(".record",{rotate:"-180deg"},820);
          reveal(".arm",{rotate:"-11deg"},450,300);
          break;
        case "garden":
          effect(".card",[{clipPath:"ellipse(0% 0% at 5% 95%)"},{clipPath:"ellipse(140% 140% at 5% 95%)"}],670);
          reveal(".opposite",{rotate:"-108deg",scale:"0"},520,190,spring);
          scatter();
          break;
        case "pulse":
          reveal(".card",{scale:old.scale,filter:"brightness(1.7)"},410);
          reveal(".wave",{scale:"1 .1"},540,120,spring);
          sweep();
          break;
        case "jelly":
          effect(".card",[{clipPath:"circle(0%)"},{clipPath:"circle(80%)"}],610);
          reveal(".swimmer",{rotate:"-32deg",translate:"20px 70px"},770,0,spring);
          reveal(".pearl",{scale:"0"},500,210,spring);
          break;
        case "cat":
          reveal(".card",{scale:"1.05 .52",transformOrigin:"50% 100%"},510,0,spring);
          reveal(".tabby",{translate:"0 30px",scale:".7",opacity:0},560,100,spring);
          reveal(".tail",{rotate:"-64deg"},640,110,spring);
          break;
      }
      return;
    }
    if (event === "order" || event === "reject") {
      // Animate the receipt, never the playing clip. The result is final on the first frame.
      const rejected = event === "reject";
      switch(theme) {
        case "deck":
          lift(".near",[{translate:rejected?"-2% 2%":"-12% 1%",rotate:rejected?"4deg":"-7deg"}]);
          reveal(".request",{transform:"perspective(360px) rotateX(-76deg)"},560,0,spring);
          break;
        case "print":
          reveal(".request .info",{clipPath:"inset(0 100% 0 0)"},510,0,"linear");
          reveal(".request .small",{rotate:"-22deg",scale:"1.3",opacity:0},410);
          break;
        case "vinyl":
          reveal(".request .small",{rotate:"-275deg",translate:"125px 0",borderRadius:"50%"},640);
          reveal(".request .info",{translate:"0 -18px",opacity:0},420);
          break;
        case "garden":
          scatter();
          reveal(".request .info",{scale:".55",opacity:0},570,0,spring);
          lift(".opposite",[{rotate:"20deg",scale:"1.23"}]);
          break;
        case "pulse":
          sweep();
          reveal(".request",{clipPath:"inset(48% 0 48%)",filter:"brightness(2)"},480);
          break;
        case "jelly":
          reveal(".request",{filter:"blur(7px)",translate:"0 16px",opacity:0},490);
          lift(".swimmer",[{rotate:"-13deg",translate:"-8px -15px"}]);
          break;
        case "cat":
          lift(".kitten",rejected ? [{rotate:"-11deg"},{rotate:"12deg"}] : [{translate:"0 -14px"}],570);
          reveal(".request .info",{translate:"-30px 0",opacity:0},450,0,spring);
          break;
      }
      const seal = node(".request .seal");
      if (theme==="print") reveal(seal,{scale:"1.75",opacity:0},310,95,spring);
      else lift(seal,[{scale:"1.19"}],380);
      return;
    }
    if (event === "material") { sweep(); return; }
    if (event === "pause" || event === "resume") {
      const target = node(".request").hidden ? ".details .info" : ".request .info";
      reveal(target + " span",{opacity:0,translate:"0 -9px"},330);
      const pause = event === "pause";
      switch (theme) {
        case "deck":
          lift(".near",[{rotate:pause ? "5deg" : "-4deg"}],530);
          lift(".far",[{rotate:pause ? "-5deg" : "4deg"}],530);
          break;
        case "vinyl":
          lift(".gauge",[{filter:"brightness(1.55)"}],430);
          break;
        case "print":
          reveal(".heart path",{strokeDasharray:1,strokeDashoffset:1},570);
          break;
        case "garden":
          lift(".sprig",[{rotate:pause ? "14deg" : "-17deg"}],740);
          lift(".opposite",[{rotate:pause ? "12deg" : "-20deg"}],650);
          break;
        case "pulse":
          lift(".wave",[{filter:"drop-shadow(0 0 9px cyan)",scale:"1 1.4"}],450);
          break;
        case "jelly":
          lift(".bell",[{scale:pause ? "1.14 .76" : ".8 1.16"}],570);
          break;
        case "cat":
          lift(".kitten",[{rotate:pause ? "9deg" : "-8deg",translate:"0 -6px"}],570);
          break;
      }
      return;
    }
  }
  return {reduced, stopEffects, animateWidget};
}

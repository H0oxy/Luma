// Static shapes from the three approved Nocturne designs. Each viewer has a shadow root.
const ornamentSvg=(w,h,markup,cls="")=>'<svg aria-hidden="true" class="'+cls+'" viewBox="0 0 '+w+' '+h+'" preserveAspectRatio="none">'+markup+'</svg>';
const metalStops='<stop stop-color="#504c54"/><stop offset=".18" stop-color="#fcfafb"/><stop offset=".36" stop-color="#797581"/><stop offset=".56" stop-color="#35333e"/><stop offset=".76" stop-color="#ececed"/><stop offset="1" stop-color="#736e79"/>';
const hookPath='M118 2Q57 13 40 77Q35 41 61 8Q28 26 23 84C18 109 10 119 1 124Q24 118 36 99C23 135 3 176 8 216Q17 171 38 151Q20 195 36 254Q29 188 63 146Q36 159 56 93Q73 112 57 133Q92 107 77 63Q71 91 56 76Q72 20 118 2ZM39 47Q21 94 32 91Z';
const inkPath="M51 32Q28 2 0 5C25 6 28 28 20 46Q39 25 21 12Q48 27 33 51Q31 36 18 45Q6 49 1 78C8 58 26 48 27 72Q28 60 41 59Q34 71 45 93Q33 49 51 60L51 46Q31 26 41 28L51 42ZM48 5Q42 22 32 7Q28 15 48 31ZM15 29Q22 21 4 15Q17 31 1 47Q19 37 15 29Z";
const inkmark=ornamentSvg(100,100,'<path d="'+inkPath+'"/><path transform="translate(100) scale(-1 1)" d="'+inkPath+'"/><path d="M50 0L53 40 64 54 53 62 50 100 47 62 36 54 47 40Z"/>',"inkmark");
function hook(right){
  const g="thorn"+Number(right);
  return ornamentSvg(118,254,'<defs><linearGradient id="'+g+'" x2="0.9" y2="0.35">'+metalStops+'</linearGradient></defs><path d="'+hookPath+'" fill="url(#'+g+')" fill-rule="evenodd" stroke="#ccc7d5" stroke-width=".65"/><path fill="#ffffffaf" d="M11 196Q19 155 43 114Q39 145 38 146Q37 131 11 196M35 220Q35 170 58 151Q27 177 35 220M47 64Q58 24 104 8Q61 20 47 64"/>',"hook"+(right?" r":""));
}
function nocturneDecor(theme) {
  if (theme==="neo") return hook(false)+hook(true)+
    '<div class="crest"><i class="sprite halfA"></i><i class="sprite halfB"></i>'+inkmark+'<i class="flare"></i></div>';
  if (theme==="zine") return '<div class="paper"></div><div class="cut-tape"></div><i class="sprite pin"></i>'+
    ornamentSvg(82,80,'<path pathLength="1" d="M6 36L74 17 18 71 31 1 61 72 5 35 78 22 16 74" fill="none" stroke="#ff1670" stroke-width="4"/>',"scribble");
  return "";
}

// Shared vertices keep the stationary seams aligned with the two-sided fragments.
function shardGeometry(clip){
  const edge=clip?[[0,0],[36,0],[72,0],[97,0],[100,0],[100,41],[100,70],[100,100],[79,100],[56,100],[28,100],[0,100],[0,46]]:
  [[5,14],[37,2],[72,5],[94,0],[100,37],[96,55],[98,71],[100,87],[78,92.5],[56,98],[28,100],[4,91],[0,46]];
  const [a,b,c,d,e,f,g,h,i,j,k,l,m]=edge;
  const u=[25,32],v=[71,27],x=[31,73],y=[82,61];
  const tiles=[[a,b,u,m],[b,c,d,v,u],[d,e,v],[m,u,x,l],[u,v,y,x],[v,e,f,g,y],[l,x,j,k],[x,y,i,j],[y,g,h,i]];
  const joins=[[b,u,m],[u,x,l],[x,j],[x,y,i],[y,g],[y,v,d],[v,e],[u,v]];
  return {edge,tiles,joins};
}
const polygon=points=>"polygon("+points.map(pt=>pt.join("% ")+"%").join(",")+")";
function arrangeShards(screen,mode) {
  screen.querySelectorAll(".prism,.drift").forEach(layer=>layer.remove());
  const clip=mode==="clip";
  const shape=shardGeometry(clip);
  screen.style.setProperty("--outline",clip ? "none" : polygon(shape.edge));
  const facets=clip ? [
    ["5% 11%",[[0,24],[8,1],[9,27]],-36,-10,-14],
    ["19% 10%",[[10,2],[31,2],[26,18]],-19,-46,-6],
    ["83% 8%",[[75,13],[89,1],[88,19]],21,-44,8],
    ["97% 26%",[[89,13],[100,19],[91,41]],41,-16,11],
    ["97% 78%",[[93,66],[100,75],[95,93]],34,9,10]
  ] : [
    ["6% 14%",[[4,14],[25,4],[12,21]],-31,-26,-9],
    ["90% 9%",[[69,5],[95,0],[86,19]],27,-21,14],
    ["13% 64%",[[3,43],[15,64],[7,85]],-38,1,-7],
    ["83% 45%",[[85,33],[98,22],[96,50]],32,7,18],
    ["45% 7%",[[31,1],[52,5],[35,14]],-2,-30,-17],
    ["5% 90%",[[12,76],[19,90],[0,98]],-23,16,24],
    ["95% 66%",[[94,47],[88,62],[100,72]],42,7,31]
  ];
  const reach=mode==="mini" ? .34 : 1;
  const chips=facets.map(([origin,points,x,y,tilt],i)=>
    `<div class="piece" style="--origin:${origin};--wait:-${i*.67}s;clip-path:${polygon(points)};
      transform:translate(${x*reach}em,${y*reach}em) rotate(${tilt}deg)"><img alt="" data-now></div>`);
  screen.insertAdjacentHTML("beforeend",`<div class="drift">${chips.join("")}</div>`);
  if (clip) return;
  const seams=shape.joins.map(line=>"M"+line.join("L")).join("");
  const drawing=`<path d="${seams}" stroke="#19070aba" stroke-width=".66" fill="none"/>
    <path d="${seams}" stroke="#fff1e899" stroke-width=".25" transform="translate(-.38 -.18)" fill="none"/>`;
  screen.insertAdjacentHTML("beforeend",`<div class="prism">${ornamentSvg(100,100,drawing)}</div>`);
}

// Read one frame from the existing decoder. All nine faces turn over to the
// same still, falling back to the incoming cover until the clip is ready.
function paintShardFrame(screen) {
  const video=screen.querySelector("video:not([hidden])");
  if (!video || video.readyState<2 || !video.videoWidth) return;
  const pictures=screen.querySelectorAll(".burst .face img[data-now]");
  if (!pictures.length) return;
  const frame=document.createElement("canvas");
  const scale=Math.min(1,768/video.videoWidth,432/video.videoHeight);
  frame.width=Math.max(1,Math.round(video.videoWidth*scale));
  frame.height=Math.max(1,Math.round(video.videoHeight*scale));
  frame.getContext("2d").drawImage(video,0,0,frame.width,frame.height);
  pictures.forEach((img,i)=>{
    const still=i ? frame.cloneNode() : frame;
    if (i) still.getContext("2d").drawImage(frame,0,0);
    img.replaceWith(still);
  });
}

function nocturneMotion(widget,theme,event,previous,{effect,reveal,lift,spring,swift}) {
  const screen=widget.querySelector(".screen");
  const old=previous?.querySelector?.(".screen > :first-child");
  const element=cls=>{
    const node=document.createElement("div");
    node.className=cls;
    return node;
  };
  const temporary=(cls,duration)=>{
    const layer=element("prop "+cls);
    screen.append(layer);
    // stopEffects also removes the layer immediately on a second skip or layout change.
    effect(layer,[{opacity:1},{opacity:1}],duration).onfinish=()=>layer.remove();
    return layer;
  };
  function shutter(){
    const fx=temporary("change",1280);
    old.removeAttribute("data-now");
    fx.append(old);
    effect(old,[{visibility:"visible"},{visibility:"hidden"}],1,620).onfinish=()=>old.remove();
    for(let i=0;i<8;i++){
      const blade=element("iris");
      blade.style.rotate=(i*45)+"deg";
      fx.append(blade);
      const closed="translateY(4%) rotate(0)";
      effect(blade,[{transform:"translateY(-56%) rotate(-38deg)"},{transform:closed,offset:.4},
        {transform:closed,offset:.57},{transform:"translateY(-57%) rotate(55deg)"}],1280,0,"cubic-bezier(.44,.03,.5,1)");
    }
    const emblem=element("emblem");
    emblem.innerHTML=widget.classList.contains("ink") ? inkmark : '<i class="sprite"></i>';
    fx.append(emblem);
    effect(emblem,[{scale:0,opacity:0},{scale:1.05,opacity:1,filter:"brightness(1.8)"},{scale:0,opacity:0}],610,330,"ease-in-out");
    widget.querySelectorAll(".crest .sprite").forEach((part,i)=>
      lift(part,[{transform:"translateX("+(i?20:-20)+"%) rotate("+(i?33:-33)+"deg)"}],1120));
    effect(".crest .inkmark",[{rotate:"0deg"},{rotate:"360deg"}],1080);
    widget.querySelectorAll(".hook").forEach((part,i)=>lift(part,[{translate:(i?-25:25)+"% 0"}],1110));
  }
  function puzzle(){
    const clip=widget.classList.contains("clip"), mini=widget.classList.contains("mini");
    const spread=mini ? 1.12 : clip ? .61 : .82;
    const pieces=shardGeometry(clip).tiles;
    const incoming=screen.querySelector(".cover");
    const burst=temporary("burst",old?1590:970);
    function surface(source,reverse){
      const face=element(reverse?"face reverse":"face");
      const picture=source.cloneNode(false);
      picture.hidden=false;
      if(source===old) picture.removeAttribute("data-now");
      if(source.tagName==="CANVAS") picture.getContext("2d").drawImage(source,0,0);
      face.append(picture,element("glint"));
      return face;
    }
    pieces.forEach((points,i)=>{
      const shard=element("fragment");
      const x=points.reduce((sum,p)=>sum+p[0],0)/points.length;
      const y=points.reduce((sum,p)=>sum+p[1],0)/points.length;
      shard.style.transformOrigin=x+"% "+y+"%";
      shard.style.setProperty("--cut",polygon(points));
      if(old){
        shard.style.transform="rotateY(180deg)";
        shard.append(surface(old,false));
      }
      shard.append(surface(incoming,!!old));
      burst.append(shard);
      const dir=i%2?-1:1,dx=(i===4?8:(x-50)*.61)*spread,dy=(i===4?-9:(y-50)*(y>70?.45:.56))*spread;
      const tilt=[-19,12,24,-15,9,16,-24,14,20][i];
      const pose=(out,spin,roll,zoom,offset,easing)=>({
        transform:"perspective(650em) translate3d("+(dx*out)+"%,"+(dy*out)+"%,"+((i%3-1)*25*out)+"em) rotateZ("+(roll*tilt)+"deg) rotateY("+(spin*dir)+"deg) scale("+zoom+")",
        offset,easing
      });
      const glide="cubic-bezier(.27,.66,.29,1)";
      const frames=old?[
        pose(0,0,0,1,0,"cubic-bezier(.44,0,.7,.42)"),
        pose(.13,3,.1,1,.13,glide),
        pose(1,38,1,.89,.38,"ease-in-out"),
        pose(.92,144,-.68,.92,.63,glide),
        pose(0,180,0,1,1,"linear")
      ]:[pose(1,-85,-1,.86,0,glide),pose(0,0,0,1,1,"linear")];
      const delay=[44,145,78,115,0,165,84,38,124][i];
      const duration=old?1420:802;
      effect(shard,frames,duration,delay,"linear");
      shard.querySelectorAll(".glint").forEach(a=>effect(a,[{opacity:0},{opacity:.57,offset:.37},{opacity:.12,offset:.69},{opacity:0}],duration,delay,"linear"));
    });
    if (clip) paintShardFrame(screen);
    screen.querySelectorAll(".piece").forEach((a,i)=>{
      const dx=i%2?7:-7;
      effect(a,old?[{scale:1,opacity:1},{translate:dx+"em -8em",scale:1.24,opacity:.9,offset:.29},
        {scale:.1,opacity:0,offset:.48},{scale:.1,opacity:0,offset:.58},{translate:"0",scale:1,opacity:1}]:
        [{scale:.1,opacity:0},{scale:1,opacity:1}],old?1510:780,i*9,"ease-in-out");
    });
  }
  function tear(){
    const fx=temporary("change",950);
    const paper=element("paper-edge");
    old.removeAttribute("data-now");
    fx.append(paper,old);
    const jag=Array.from({length:27},(_,i)=>(107-(i*47)%7)+"% "+(i/26*100)+"%").join(",");
    paper.style.clipPath=old.style.clipPath="polygon(0 0,"+jag+",0 100%)";
    const frames=[{transform:"translateX(0)"},{transform:"translate(-12%,-1%) rotate(-2deg)",offset:.26},
      {transform:"translate(-130%,24%) rotate(-19deg)"}];
    for(const [part,delay] of [[paper,202],[old,160]]) {
      effect(part,frames,745,delay,"ease-in").onfinish=()=>part.remove();
    }
    lift(".cut-tape",[{transform:"translate(-42%,-55%) rotate(30deg)"},{transform:"translate(15%,-5%) rotate(-7deg)"}],1250);
    lift(".pin",[{transform:"translate(32%,-15%) rotate(94deg)"},{transform:"scale(1.2) rotate(-23deg)"}],1230);
    reveal(".scribble path",{strokeDashoffset:1},450,752,"linear");
  }

  const accent=theme==="neo"?".crest":theme==="relic"?".screen":".pin";
  if (event==="hide") {
    const exit=theme==="neo"?{scale:"1 .01"}:theme==="relic"?{scale:1.27}:{rotate:"-22deg",translate:"-40% 50%"};
    effect(widget,[{opacity:1},{...exit,opacity:0}],520,0,swift);
  } else if (event==="pause" || event==="resume") {
    lift(accent,[event==="pause"?{scale:.82}:{scale:1.16}],480);
  } else if (event==="order" || event==="reject") {
    reveal(".seal",{scale:.14,rotate:"-42deg"},460,30,spring);
    lift(accent,[{rotate:event==="order"?"15deg":"-15deg"}],560);
  } else if (event==="skip" && old) {
    if (theme==="neo") shutter();
    else if (theme==="relic") puzzle();
    else tear();
    reveal(".details",{opacity:0,translate:"0 5px"},330,440);
  } else if (theme==="neo") {
    reveal(".card",{scale:"0.15 0.02",opacity:0},550,0,swift);
    widget.querySelectorAll(".hook").forEach((a,i)=>reveal(a,{translate:(i?60:-60)+"% 0",opacity:0},640,150));
    reveal(".crest",{scale:.1,opacity:0},780,240,spring);
  } else if (theme==="relic") {
    puzzle();
    reveal(".lower",{opacity:0},470,230);
  } else {
    reveal(".card",{transform:"translate(-7%,-20%) rotate(-14deg) scale(1.3)",opacity:0},510,0,spring);
    reveal(".cut-tape",{scale:"0 1"},400,270);
    reveal(".pin",{scale:3,opacity:0},380,430,spring);
    reveal(".scribble path",{strokeDashoffset:1},450,530,"linear");
  }
}

// Original silent loops. Only the foreground moves, so every edge of the scene stays in view.
function paintClip(canvas, index, seconds) {
  const g = canvas.getContext("2d");
  const {sin, cos, PI} = Math;
  const seed = i => (Math.sin(i*53.47 + 2.71)*1369.34 % 1 + 1) % 1;
  g.clearRect(0,0,1152,648);

  function light(x,y,size,color,alpha) {
    const grad = g.createRadialGradient(x,y,0,x,y,size);
    grad.addColorStop(0,color);
    grad.addColorStop(1,"transparent");
    g.globalAlpha = alpha;
    g.fillStyle = grad;
    g.fillRect(x-size,y-size,size*2,size*2);
  }

  function sea(x,y,h,w) {
    for(let i=0;i<110;i++) {
      const row = seed(2*i);
      const phase = seconds*(2+seed(i)) + i*7;
      const shine = Math.max(0,cos(phase));
      const xx = x + w*(seed(i+8)-.5)*(.35+row) + 6*sin(phase);
      const yy = y + row*h + 1.8*cos(phase);
      g.globalAlpha = shine;
      g.fillStyle = "#fffde6";
      g.fillRect(xx, yy, 3 + shine*row*14, 1 + seed(i+9)*2);
      if (i%6===0) light(xx,yy,13,"#fff7b4",shine);
    }
  }

  function birds() {
    g.globalAlpha = .85;
    g.fillStyle = "#242038";
    for (let i=0; i<7; i++) {
      const x = ((seconds*61 + 225 + i*41) % 1170) - 350;
      const y = 201 + 100*seed(i) - .16*x + 20*sin(seconds*.9 + i*.27);
      const radius = 7+seed(i+17)*10;
      const flap = radius*.68*sin(seconds*5+i*2);
      g.globalAlpha = .87 * Math.min(1, Math.max(0,(810-x)/110));
      g.beginPath();
      g.moveTo(x-radius,y-flap);
      g.quadraticCurveTo(x-radius*.48,y-flap*.85-3,x,y);
      g.quadraticCurveTo(x+radius*.4,y-flap-4,x+radius,y-flap);
      g.quadraticCurveTo(x+radius*.5,y-flap-1,x,y+3);
      g.quadraticCurveTo(x-radius*.4,y-flap*.8,x-radius,y-flap);
      g.fill();
    }
  }

  function wind(count, palette) {
    for (let i=0; i<count; i++) {
      const depth = seed(i+7), speed = 49 + 119*depth;
      const spin = seconds*(1.9+depth)+i*17;
      const x = (seed(i+5)*1220 + seconds*speed) % 1220 - 34;
      const y = seed(i+11)*660 + 29*sin(spin*.63) - .08*x;
      const length = 2+depth*depth*13;
      g.save();
      g.translate(x,y);
      g.rotate(.8*cos(spin)-.26);
      g.fillStyle = palette[i%palette.length];
      g.globalAlpha = .55+.3*depth;
      g.scale(length,length*(.12 + Math.abs(sin(spin))*.48));
      g.beginPath();
      g.moveTo(-1,0);
      g.bezierCurveTo(-.5,-1,.52,-1,1,0);
      g.bezierCurveTo(.4,.25,.15,1,-1,0);
      g.fill();
      g.restore();
    }
  }

  g.globalCompositeOperation = "lighter";
  if (index===0) {
    sea(192,398,136,137);
    light(201,320,165,"#ff973c",.12+.05*sin(seconds*2));
  }
  if (index===1) {
    sea(210,484,84,105);
    for(let i=0;i<112;i++) {
      const x = seed(i)*1152+Math.cos(i+seconds)*13;
      const y = 680 - ((seed(i+1)*730 + seconds*(15+seed(i)*49))%730);
      const glow = .5+.5*sin(i+seconds*2.7);
      light(x,y,4+12*seed(i+2),"#3dfdfb",glow*.42);
      g.fillStyle = "#eaffff";
      g.globalAlpha = glow;
      g.beginPath();
      g.arc(x,y,1+seed(i+5)*2,0,PI*2);
      g.fill();
    }
  }
  if (index===2) {
    sea(1091,393,77,82);
    const power = .45+.32*sin(seconds*3.1)+.14*sin(seconds*6.2);
    for (const x of [98,363]) {
      light(x,368,98,"#ff1305",power);
      light(x,368,49,"#ff6e14",power);
    }
    for (let i=0;i<6;i++) {
      const x = 1300 - ((seconds*310 + i*457)%1410);
      const y = 150*seed(i+61)+(.16*(1040-x));
      const tail = g.createLinearGradient(x,y,x+129,y-21);
      tail.addColorStop(0,"#fff8c4"); tail.addColorStop(1,"transparent");
      g.globalAlpha = .72;
      g.fillStyle = tail;
      g.beginPath(); g.moveTo(x,y); g.lineTo(x+129,y-21); g.lineTo(x+2,y+2); g.fill();
    }
  }
  g.globalCompositeOperation = "source-over";
  if (index===0 || index===3) birds();
  if (index===0) wind(28,["#ffe3d7","#ffb5a2","#fff2dd"]);
  if (index===3) wind(42,["#fffddf","#fe593a","#fffde9","#ff9840"]);
  g.globalAlpha = 1;
}

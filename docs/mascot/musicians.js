// Render from the generated poses at four samples per pixel on each axis.
// Work in atlas coordinates until the face patches have been registered.
const SS = 4;
const tileW = W * SS, tileH = H * SS;
const poses = document.getElementById('poses');
const performing = document.getElementById('performing');
const expressionCache = new Map();

function surface(w, h) {
  const c = document.createElement('canvas');
  c.width = w; c.height = h;
  return c.getContext('2d', {willReadFrequently: true});
}

// Take facial features from the same musician's other expression. A narrow
// feather around the patch softens the transition between the two skin tones.
function transplant(ctx, source, dest) {
  const [x,y,w,h] = dest;
  const patch = surface(w,h);
  patch.drawImage(poses, ...source, 0,0,w,h);
  patch.globalCompositeOperation = 'destination-in';
  patch.save();
  patch.scale(w/2,h/2);
  const edge = patch.createRadialGradient(1,1,0,1,1,1.22);
  edge.addColorStop(0.7,'white'); edge.addColorStop(1,'transparent');
  patch.fillStyle = edge;
  patch.fillRect(0,0,2,2);
  patch.restore();
  ctx.drawImage(patch.canvas,x,y);
}

function expression(pose, eyes, mouth, night) {
  const key = [pose,eyes,mouth,night].join('/');
  if (expressionCache.has(key)) return expressionCache.get(key);
  const rig = night ? musician.night : musician.day;
  const play = pose === 'play', cheer = pose === 'cheer';
  const base = play ? performing : poses;
  const box = play ? [0,0,base.naturalWidth,base.naturalHeight] : cheer ? rig.cheer : rig.idle;
  const [left,top,width,height] = box;
  const local = surface(width,height);
  local.translate(-left,-top);
  local.drawImage(base, ...box, ...box);
  if (eyes === 'shut') {
    const targets = play ? musician.playEyes : rig.eyes;
    targets.forEach((rect,i) => transplant(local,rig.lids[i],rect));
  }
  if (cheer && mouth < 3) {
    // Replace the entire open mouth, including the space below the lower lip.
    const [x,y,w,h] = rig.open;
    const [mx,my,mw,mh] = rig.mouth;
    transplant(local,[mx-3,my-3,mw+6,mh+9],[x-3,y-3,w+6,h+9]);
    if (mouth === 2) transplant(local,rig.open,[x,y+1,w,Math.round(h*0.68)]);
  } else if (!cheer && !play && mouth > 1) {
    const [x,y,w,h] = rig.mouth;
    const openHeight = mouth === 2 ? Math.round(h*0.93) : Math.round(h*1.52);
    transplant(local,rig.open,[x-1,y-2,w+2,openHeight]);
  }

  const scale = Math.min(67/width,75/height);
  const dx = (W-width*scale)/2, dy = H-1.6-height*scale;
  const small = surface(tileW,tileH);
  small.imageSmoothingQuality = 'high';
  small.scale(SS,SS);
  small.drawImage(local.canvas,dx,dy,width*scale,height*scale);
  if (play && night) {
    const [px,py] = musician.pouchAnchor;
    small.save();
    // Clip around the silk pouch to exclude the reader's sleeve.
    small.beginPath(); small.ellipse(px+4.5,py+5.7,4.4,5.6,0,0,Math.PI*2); small.clip();
    small.drawImage(poses,...musician.pouch,px,py,9,11);
    small.restore();
  }
  const pixels = small.getImageData(0,0,tileW,tileH).data;
  const anchor = ([ax,ay]) => [dx+(ax-left)*scale,dy+(ay-top)*scale];
  const accent = anchor(play ? musician.playAccent : cheer ? rig.raisedHand : rig.accent);
  if (night) {
    const light = play ? musician.pouchAnchor.map((v,i)=>v+(i ? 7 : 4)) : accent;
    for (let k=0;k<pixels.length;k+=4) {
      if (!pixels[k+3]) continue;
      const x=(k/4%tileW)/SS, y=Math.floor(k/4/tileW)/SS;
      const glow=Math.exp(-((x-light[0])**2+(y-light[1])**2)/190);
      pixels[k] *= .87+.15*glow;
      pixels[k+1] *= .84+.19*glow;
      pixels[k+2] = pixels[k+2]*.94+6-7*glow;
    }
  }
  const result = {pixels, accent, hand:play ? anchor(musician.playHand) : null};
  expressionCache.set(key,result);
  return result;
}

function drawMusician(ctx,row,frame,pose,eyes,mouth,night) {
  const {pixels,accent,hand} = expression(pose,eyes,mouth,night);
  const phase = TAU*frame/N;
  const wave = Math.sin(phase), lift=(1-Math.cos(phase))/2;
  const playing=pose==='play', cheering=pose==='cheer';
  const result = ctx.createImageData(W,H);
  for (let y=0;y<H;y++) for (let x=0;x<W;x++) {
    // Leave the seated hem fixed; the shoulders rise and the sleeve follows.
    const upper = Math.max(0,(71-y)/65);
    const local = Math.exp(-((x-accent[0])**2+(y-accent[1])**2)/80);
    const fingers = hand ? Math.exp(-((x-hand[0])**2+(y-hand[1])**2)/44) : 0;
    const moveX = upper*wave*(cheering ? 1.15 : .55) + local*Math.sin(phase-.5)*.8;
    const moveY = -upper*lift*(cheering ? 2 : 1) - local*lift*(cheering ? 1.6 : .45)
      + fingers*Math.sin(phase*2)*(playing ? 1.35 : 0);
    const sx=Math.round((x-moveX)*SS), sy=Math.round((y-moveY)*SS);
    let alpha=0, red=0, green=0, blue=0;
    for (let j=0;j<SS;j++) for (let i=0;i<SS;i++) {
      if(sx+i<0 || sx+i>=tileW || sy+j<0 || sy+j>=tileH) continue;
      const k=((sy+j)*tileW+sx+i)*4, a=pixels[k+3];
      alpha+=a; red+=a*pixels[k]; green+=a*pixels[k+1]; blue+=a*pixels[k+2];
    }
    const p=(y*W+x)*4;
    if(alpha<SS*SS*4) continue;
    result.data[p]=red/alpha; result.data[p+1]=green/alpha; result.data[p+2]=blue/alpha;
    result.data[p+3]=alpha/(SS*SS);
  }
  ctx.putImageData(result,frame*W,row*H);
}

// Draws assets/mascot/sheet.png from sprite.js in headless Edge (Windows):
//   node docs/mascot/export.mjs
// Its rows are `Row` in src/mascot.rs, its frames 70 x 78 pixels, 12 in a row.
import fs from 'fs'; import http from 'http'; import {spawn} from 'child_process'; import os from 'os'; import path from 'path';
const here=import.meta.dirname, out=path.join(here,'../../assets/mascot/sheet.png'), profile=fs.mkdtempSync(path.join(os.tmpdir(),'mascot-'));
const js=fs.readFileSync(path.join(here,'sprite.js'),'utf8');
const page=`<!doctype html><meta charset=utf-8><body><script>${js}
const ROWS=[['idle','open',0],['idle','shut',0],['idle','open',1],['idle','open',2],['idle','open',3],['cheer','happy',1],['cheer','happy',2],['cheer','happy',3],['play','shut',-1]];
const c=document.createElement('canvas');c.width=W*N;c.height=H*ROWS.length;const x=c.getContext('2d'),im=x.createImageData(c.width,c.height);let box=[W,H,0,0];
ROWS.forEach(([p,e,m],r)=>{for(let i=0;i<N;i++){const g=frameOf(p,i,e,m);for(let y=0;y<H;y++)for(let X=0;X<W;X++){let q=g.get(X,y);if(!q&&(g.get(X-1,y)||g.get(X+1,y)||g.get(X,y-1)||g.get(X,y+1)))q='#e6e9f5';if(!q)continue;box=[Math.min(box[0],X),Math.min(box[1],y),Math.max(box[2],X),Math.max(box[3],y)];const k=((r*H+y)*c.width+i*W+X)*4,v=rgb(q);im.data[k]=v[0];im.data[k+1]=v[1];im.data[k+2]=v[2];im.data[k+3]=255;}}});
x.putImageData(im,0,0);
fetch('/save',{method:'POST',body:JSON.stringify({w:W,h:H,n:N,box,png:c.toDataURL('image/png').split(',')[1]})});
</script>`;
const srv=http.createServer((q,r)=>{ if(q.url==='/save'){let b='';q.on('data',d=>b+=d);q.on('end',()=>{const o=JSON.parse(b);fs.writeFileSync(out,Buffer.from(o.png,'base64'));console.log(o.w,o.h,o.n,o.box,fs.statSync(out).size);r.end();process.exit(0);});return;} r.setHeader('content-type','text/html; charset=utf-8'); r.end(page);}).listen(8799,'127.0.0.1',()=>{
 spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',['--headless','--disable-gpu','--no-first-run','--user-data-dir='+profile,'--timeout=15000','--dump-dom','http://127.0.0.1:8799/'],{stdio:'ignore'}); });
setTimeout(()=>{console.log('timeout');process.exit(1)},40000);

// Draws assets/mascot/sheet.png (sprite.js) and night.png (night.js) in
// headless Edge (Windows):
//   node docs/mascot/export.mjs
// Use --pipa to export the companion as pipa-day.png and pipa-night.png.
// Use --reed to export the additional flautist as reed-day.png and reed-night.png.
// Their rows are `Row` in src/mascot.rs, their frames 70 x 78 pixels, 12 in a row.
import fs from 'fs'; import http from 'http'; import {spawn} from 'child_process'; import os from 'os'; import path from 'path';
const here=import.meta.dirname, out=n=>path.join(here,'../../assets/mascot/'+n+'.png'), profile=fs.mkdtempSync(path.join(os.tmpdir(),'mascot-'));
const variant=process.argv.includes('--pipa') ? 'pipa' : process.argv.includes('--reed') ? 'reed' : null;
const sources=['sprite.js','night.js'];
if(variant) sources.push(variant+'.js','musicians.js');
const js=sources.map(f=>fs.readFileSync(path.join(here,f),'utf8')).join('\n');
const imageTag=(id,file)=>'<img hidden id="'+id+'" src="data:image/png;base64,'+fs.readFileSync(path.join(here,file)).toString('base64')+'">';
const artwork=variant ? imageTag('poses',variant+'-poses.png')+imageTag('performing','../../assets/mascot/'+variant+'-left.png') : '';
const page=`<!doctype html><meta charset=utf-8><body>${artwork}<script>${js}
window.addEventListener('load',()=>{
const ROWS=[['idle','open',0],['idle','shut',0],['idle','open',1],['idle','open',2],['idle','open',3],['cheer','happy',1],['cheer','happy',2],['cheer','happy',3],['play','shut',-1]];
const sheets=[];
${variant ? `for(const night of [false,true]){
 const c=document.createElement('canvas');c.width=W*N;c.height=H*ROWS.length;
 const ctx=c.getContext('2d');
 ROWS.forEach(([pose,eyes,mouth],row)=>{for(let frame=0;frame<N;frame++) drawMusician(ctx,row,frame,pose,eyes,mouth,night);});
 sheets.push({name:'${variant}-'+(night?'night':'day'),png:c.toDataURL('image/png').split(',')[1]});
}` : `for(const [name,frames,rim] of [['sheet',frameOf,'#e6e9f5'],['night',frameNight,RIM_N]]){
const c=document.createElement('canvas');c.width=W*N;c.height=H*ROWS.length;const x=c.getContext('2d'),im=x.createImageData(c.width,c.height);let box=[W,H,0,0];
ROWS.forEach(([p,e,m],r)=>{for(let i=0;i<N;i++){const g=frames(p,i,e,m);for(let y=0;y<H;y++)for(let X=0;X<W;X++){let q=g.get(X,y);if(!q&&(g.get(X-1,y)||g.get(X+1,y)||g.get(X,y-1)||g.get(X,y+1)))q=rim;if(!q)continue;box=[Math.min(box[0],X),Math.min(box[1],y),Math.max(box[2],X),Math.max(box[3],y)];const k=((r*H+y)*c.width+i*W+X)*4,v=rgb(q);im.data[k]=v[0];im.data[k+1]=v[1];im.data[k+2]=v[2];im.data[k+3]=255;}}});
x.putImageData(im,0,0);
sheets.push({name,box,png:c.toDataURL('image/png').split(',')[1]});
}`}
fetch('/save',{method:'POST',body:JSON.stringify(sheets)});
});
</script>`;
const srv=http.createServer((q,r)=>{ if(q.url==='/save'){let b='';q.on('data',d=>b+=d);q.on('end',()=>{for(const o of JSON.parse(b)){fs.writeFileSync(out(o.name),Buffer.from(o.png,'base64'));console.log(o.name,...(o.box ? [o.box] : []),fs.statSync(out(o.name)).size);}r.end();process.exit(0);});return;} r.setHeader('content-type','text/html; charset=utf-8'); r.end(page);}).listen(8799,'127.0.0.1',()=>{
 spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',['--headless','--disable-gpu','--no-first-run','--user-data-dir='+profile,'--timeout=15000','--dump-dom','http://127.0.0.1:8799/'],{stdio:'ignore'}); });
setTimeout(()=>{console.log('timeout');process.exit(1)},40000);

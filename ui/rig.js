// Live portraits. One picture becomes a puppet: the head sways, leans and nods, the chest breathes,
// the eyes blink and follow the cursor, the mouth moves while she talks, and small effects mark her state.
// The picture is cut into thin horizontal strips, each shifted on its own (a cheap deformer that
// Canvas 2D can do anywhere, WebKitGTK included); eyes and mouth are drawn over it from
// portraits/<name>/rig.json. Without a rig.json only the body moves.
(function(){
const clamp=(x,a,b)=>Math.max(a,Math.min(b,x)),mix=(a,b,k)=>a+(b-a)*k
const smooth=(a,b,x)=>{const t=clamp((x-a)/(b-a),0,1);return t*t*(3-2*t)}
const cache=new Map()  // url → Promise<{img,ok}>
const load=url=>{if(!cache.has(url))cache.set(url,new Promise(r=>{const i=new Image();i.onload=()=>r({img:i,ok:true});i.onerror=()=>r({img:null,ok:false});i.src=url}));return cache.get(url)}
const rigs=new Map()   // name → Promise<rig|null>
const rigOf=n=>{if(!rigs.has(n))rigs.set(n,fetch(`portraits/${n}/rig.json`).then(r=>r.ok?r.json():null).catch(()=>null));return rigs.get(n)}
// What each state does to the body, the eyes and the effects.
const MOOD={
  standby:{breath:4.2},
  docked:{breath:6,pitch:.45,close:1,fx:'z'},
  thinking:{breath:4,pitch:-.35,roll:.22,drift:.5,fx:'dots'},
  working:{breath:3,bob:1,fx:'spark'},
  waiting:{breath:3.6,roll:-.18,wide:1,fx:'?'},
  error:{breath:2.4,roll:.1,fx:'sweat'}}
const all=new Set()
let mouse={x:0,y:0,at:0}
addEventListener('mousemove',e=>{mouse={x:e.clientX,y:e.clientY,at:performance.now()}},{passive:true})

class Puppet{
  constructor(canvas,name){
    this.c=canvas;this.x=canvas.getContext('2d');this.name=name;this.state='standby'
    this.p={yaw:0,pitch:0,roll:0,close:0,bob:0,shake:0,talk:0,blush:0,happy:0}
    this.blinkAt=performance.now()+1500;this.blink=0;this.talkUntil=0;this.gaze={x:0,y:0,next:0}
    this.cur=null;this.prev=null;this.fade=1;this.fx=[];this.fxAt=0;this.ownFx=false
    rigOf(name).then(r=>{this.rig=r||{}});all.add(this);start();this.setState('standby')}
  async setState(st){
    if(st===this.state&&this.cur)return
    const was=this.state;this.state=st
    if(st==='error'&&was!=='error')this.p.shake=1
    // The state's own picture when there is one (its painted effects included), else the default one.
    // A rig may show another picture for a state, e.g. the open-eyed default for standby, so she blinks and looks around.
    this.rig=this.rig||await rigOf(this.name)||{}
    // A layered portrait (portraits/<name>/layers/, from tools/portrait-kit) has one base and its expressions:
    // states are moods drawn from them, not pictures.
    if(this.rig.layers){if(!this.cur)await this.layered();return}
    const pic=this.rig.use?.[st]||st
    let r=await load(`portraits/${this.name}/${pic}.png`),own=r.ok&&pic===st,found=r.ok
    if(!r.ok)r=await load(`portraits/${this.name}/default.png`)
    if(!r.ok||this.state!==st)return
    if(this.cur?.img===r.img)return
    this.prev=this.cur;this.cur={img:r.img,state:st,pic:found?pic:'default',own};this.fade=this.prev?0:1
    this.sample(r.img)}
  async layered(){
    const L=this.rig.layers,dir=`portraits/${this.name}/layers`,base=await load(`${dir}/base.png`)
    if(!base.ok){this.rig.layers=null;return this.setState(this.state)}
    this.lay={};await Promise.all(Object.keys(L).map(async k=>{const r=await load(`${dir}/${k}.png`);if(r.ok)this.lay[k]=r.img}))
    const i=base.img,face=document.createElement('canvas');face.width=i.naturalWidth;face.height=i.naturalHeight
    this.face=face;this.cur={img:face,base:i,state:'layered',pic:'layered',own:false,layered:true};this.fade=1}
  // The expression of this frame: each layer's weight, from the mood, the blink, the speech and the gaze.
  weights(){
    const p=this.p,st=this.state,L=this.lay,b=this.blink,wide=st==='waiting'
    const closed=Math.max(clamp(b*2-1,0,1),p.close),half=Math.max(clamp(b*2,0,1),st==='thinking'?.35:0,p.close)
    const t=p.talk,w={
      eyes_left:clamp(-p.yaw*1.6,0,1),eyes_right:clamp(p.yaw*1.6,0,1),eyes_up:st==='thinking'?1:clamp(-p.pitch*1.5-.3,0,1),
      eyes_half:wide?clamp(b*2,0,1):half,eyes_closed:closed,eyes_smile:p.happy,
      brows_worried:st==='error'?1:wide?.6:0,brows_focus:st==='working'?1:st==='thinking'?.5:0,
      mouth_half:Math.max(clamp(t*2,0,1),wide?.7:0),mouth_open:clamp(t*2-1,0,1),mouth_smile:p.happy*(1-clamp(t*3,0,1)),
      blush:p.blush}
    // A missing layer falls back on its neighbour: no eyes_half, the closed eyes come in at half a blink.
    if(!L.eyes_half&&L.eyes_closed)w.eyes_closed=Math.max(w.eyes_closed,clamp(b*2-.6,0,1))
    if(!L.mouth_half&&L.mouth_open)w.mouth_open=Math.max(w.mouth_open,clamp(t*1.4-.2,0,1))
    return w}
  compose(){
    const f=this.face,g=f.getContext('2d'),w=this.weights()
    g.clearRect(0,0,f.width,f.height);g.globalAlpha=1;g.drawImage(this.cur.base,0,0)
    // Eyelids and lips snap rather than fade: a half-transparent closed eye over an open one reads as a ghost.
    for(const k of ORDER){let a=w[k];if(!SNAP.has(k)||k==='eyes_smile'||k==='mouth_smile'){}else a=smooth(.3,.7,a)
      if(a>.02&&this.lay[k]){g.globalAlpha=Math.min(1,a);g.drawImage(this.lay[k],0,0)}}
    g.globalAlpha=1}
  // Skin and lash colours, read once per picture, so the eyelids match the painting.
  sample(img){
    const e=this.rig?.eyes;if(!e||img.samples)return
    const k=document.createElement('canvas');k.width=img.naturalWidth;k.height=img.naturalHeight
    const g=k.getContext('2d',{willReadFrequently:true});g.drawImage(img,0,0)
    const px=(x,y)=>g.getImageData(clamp(x|0,0,k.width-1),clamp(y|0,0,k.height-1),1,1).data
    img.samples=e.map(o=>{const s=px(o.x,o.y+o.ry*(o.skin??2.2));let d=[255,255,255]
      for(let i=-6;i<=6;i++){const q=px(o.x+o.rx*i/7,o.y-o.ry*.85);if(q[0]+q[1]+q[2]<d[0]+d[1]+d[2])d=q}
      return{skin:`rgb(${s[0]},${s[1]},${s[2]})`,lash:`rgb(${d[0]},${d[1]},${d[2]})`}})}
  say(text){const n=String(text||'').length;this.talkUntil=performance.now()+clamp(n*38,700,5200)}
  react(kind){if(kind==='happy'){this.p.happy=1;this.p.blush=1}else if(kind==='error')this.p.shake=1;else if(kind==='ping')this.p.bob=Math.max(this.p.bob,.6)}
  // Where the head points: the cursor when it moved lately, else small glances around.
  target(t){
    const r=this.c.getBoundingClientRect(),m=MOOD[this.state]||{}
    if(t-mouse.at<2500&&r.width){const nx=(mouse.x-(r.left+r.width/2))/innerWidth*2.2,ny=(mouse.y-(r.top+r.height*.35))/innerHeight*2
      return{x:clamp(nx,-1,1),y:clamp(ny,-1,1)}}
    if(t>this.gaze.next){this.gaze={x:(Math.random()*2-1)*.5,y:(Math.random()*2-1)*.25,next:t+1800+Math.random()*2600}}
    const d=m.drift?Math.sin(t/1700)*m.drift:0
    return{x:this.gaze.x+d,y:this.gaze.y}}
  tick(t,dt){
    const m=MOOD[this.state]||{},p=this.p,k=1-Math.exp(-dt*5)
    const g=this.state==='docked'?{x:0,y:0}:this.target(t)
    p.yaw=mix(p.yaw,g.x*.8,k);p.pitch=mix(p.pitch,(m.pitch||0)+g.y*.45,k);p.roll=mix(p.roll,(m.roll||0)-g.x*.08,k*.6)
    p.close=mix(p.close,m.close||0,k*.5)
    p.shake=Math.max(0,p.shake-dt*1.6);p.happy=Math.max(0,p.happy-dt*.5);p.blush=Math.max(0,p.blush-dt*.35)
    p.bob=m.bob?1:Math.max(0,p.bob-dt*2)
    // Blinks: quick, at random intervals; sometimes a double blink.
    if(t>this.blinkAt){this.blinkStart=t;this.blinkAt=t+(m.wide?4200:2600)+Math.random()*3200;if(Math.random()<.15)this.blinkAt=t+260}
    const b=this.blinkStart?(t-this.blinkStart)/150:9;this.blink=b<1?b:b<2?2-b:0
    // Speech: syllables as a sum of sines, with an envelope.
    const talking=t<this.talkUntil
    p.talk=talking?clamp(.55+.45*Math.sin(t/55)*Math.sin(t/131+1.3)+.25*Math.sin(t/23),0,1):mix(p.talk,0,k*2)
    this.fade=Math.min(1,this.fade+dt*3.5)
    this.breathPhase=(this.breathPhase||0)+dt*2*Math.PI/(m.breath||4)
    this.draw(t)}
  draw(t){
    const c=this.c,x=this.x,dpr=devicePixelRatio||1,W=Math.round(c.clientWidth*dpr),H=Math.round(c.clientHeight*dpr)
    if(!W||!H)return
    if(c.width!==W||c.height!==H){c.width=W;c.height=H}
    // Shake and bob are read once per frame: every strip must move together.
    const p=this.p;this.fr={shake:p.shake>0?Math.sin(t/28)*p.shake*.012*W:0,bob:p.bob?Math.sin(t/95)*p.bob*.006*H:0,br:Math.sin(this.breathPhase||0)}
    x.clearRect(0,0,W,H)
    // Each picture is drawn whole on its own layer first: strips that overlap would show as lines through a fade.
    const lay=(f,a)=>{const o=this.off||(this.off=document.createElement('canvas'));if(o.width!==W||o.height!==H){o.width=W;o.height=H}
      const g=this.x;this.x=o.getContext('2d');this.x.clearRect(0,0,W,H);this.body(f,t);this.x=g;x.globalAlpha=a;x.drawImage(o,0,0);x.globalAlpha=1}
    if(this.prev&&this.fade<1)lay(this.prev,1-this.fade)
    if(this.cur)lay(this.cur,this.prev&&this.fade<1?this.fade:1)
    this.effects(t)}
  // The deformer: where a row of the picture (0 at the top, 1 at the bottom of the square crop) lands.
  warp(v){
    const p=this.p,r=this.rig||{},neck=r.neck??.78,top=r.headTop??.25,W=this.c.width,H=this.c.height
    const head=1-smooth(top+.15,neck,v)   // 1 on the head, 0 below the neck
    const{br,shake,bob}=this.fr
    const dx=(p.yaw*.03+p.roll*(neck-v)*.2)*W*head - p.yaw*.006*W*(1-head)+shake
    const dy=-br*.006*H*(1-smooth(.5,1,v))+p.pitch*.014*H*head+bob*head
    return{dx,y:v*H+dy}}
  body(f,t){
    const x=this.x,img=f.img,W=this.c.width,H=this.c.height
    if(f.layered)this.compose()
    const iw=img.naturalWidth||img.width,ih=img.naturalHeight||img.height,side=Math.min(iw,ih),sx=(iw-side)/2,N=96
    for(let i=0;i<N;i++){const v0=i/N,v1=(i+1)/N,a=this.warp(v0),b=this.warp(v1)
      // The vertical squash of a nod: the head's rows thin or thicken a little.
      x.drawImage(img,sx,v0*side,side,side/N,a.dx,a.y,W,b.y-a.y+.8)}
    if(f.layered||!this.rig?.eyes||!(this.rig.eyesIn||['default']).includes(f.pic))return
    const s=W/side,pt=(px,py)=>{const v=py/side,w=this.warp(v);return[(px-sx)*s+w.dx,w.y]}
    const close=Math.max(this.blink,this.p.close,this.p.happy>.05?.0:0)
    this.rig.eyes.forEach((e,i)=>{const sm=img.samples?.[i];if(!sm)return
      const[X,Y]=pt(e.x,e.y),rx=e.rx*s,ry=e.ry*s
      x.save();x.translate(X,Y);x.rotate((e.a||0)*Math.PI/180)
      if(this.p.happy>.05){  // closed, smiling eyes: a lid over the eye and an arch
        x.globalAlpha*=clamp(this.p.happy*2,0,1)
        x.beginPath();x.ellipse(0,0,rx*1.25,ry*1.4,0,0,7);x.fillStyle=sm.skin;x.fill()
        x.beginPath();x.moveTo(-rx,ry*.3);x.quadraticCurveTo(0,-ry*1.2,rx,ry*.3);x.lineWidth=Math.max(1.2,ry*.3);x.lineCap='round';x.strokeStyle=sm.lash;x.stroke()}
      else if(close>.04){
        const top=-ry*1.3,edge=top+ry*2.5*close
        x.save();x.beginPath();x.ellipse(0,0,rx*1.22,ry*1.35,0,0,7);x.clip()
        x.fillStyle=sm.skin;x.fillRect(-rx*1.3,top-2,rx*2.6,edge-top+2);x.restore()
        x.beginPath();x.moveTo(-rx*1.12,edge-ry*.15);x.quadraticCurveTo(0,edge+ry*.35*close,rx*1.12,edge-ry*.15)
        x.lineWidth=Math.max(1.2,ry*.32);x.lineCap='round';x.strokeStyle=sm.lash;x.stroke()}
      x.restore()})
    const mo=this.rig.mouth
    if(mo&&this.p.talk>.08&&!(this.rig.openMouth||[]).includes(f.pic)){const[X,Y]=pt(mo.x,mo.y),w=(mo.w||14)*s
      x.save();x.translate(X,Y);x.rotate((mo.a||0)*Math.PI/180)
      x.beginPath();x.ellipse(0,w*.12*this.p.talk,w*(.32+.18*this.p.talk),w*.42*this.p.talk,0,0,7);x.fillStyle='#6b2730';x.fill()
      x.beginPath();x.ellipse(0,w*.3*this.p.talk,w*.2,w*.16*this.p.talk,0,0,Math.PI);x.fillStyle='#c4646c';x.fill();x.restore()}
    if(this.p.blush>.02&&this.rig.eyes){x.save();x.globalAlpha*=this.p.blush*.45
      this.rig.eyes.forEach(e=>{const[X,Y]=pt(e.x,e.y+e.ry*2.6);x.beginPath();x.ellipse(X,Y,e.rx*s*.9,e.ry*s*.45,0,0,7);x.fillStyle='#ff6f8a';x.fill()});x.restore()}}
  // Effects only for a state that has no picture of its own (a painted one already carries them).
  effects(t){
    if(this.p.happy>.3&&this.sprite('happy',t))return
    const fx=(MOOD[this.state]||{}).fx;if(!fx||this.cur?.own)return
    if(this.sprite(fx,t))return
    const x=this.x,W=this.c.width,H=this.c.height,u=W/100
    x.save();x.font=`700 ${12*u}px system-ui`;x.textAlign='center';x.fillStyle='#e8ecf4';x.strokeStyle='rgba(0,0,0,.5)';x.lineWidth=u
    if(fx==='z')for(let i=0;i<3;i++){const k=((t/1800)+i/3)%1;x.globalAlpha=Math.sin(k*Math.PI);x.font=`700 ${(8+k*8)*u}px system-ui`;x.strokeText('z',78*u+k*12*u,30*u-k*22*u);x.fillText('z',78*u+k*12*u,30*u-k*22*u)}
    if(fx==='dots')for(let i=0;i<3;i++){x.globalAlpha=.35+.65*Math.max(0,Math.sin(t/260-i*.9));x.beginPath();x.arc((76+i*7)*u,16*u,2.4*u,0,7);x.fill()}
    if(fx==='?'){const k=Math.abs(Math.sin(t/300));x.strokeText('?',84*u,(20-k*4)*u);x.fillText('?',84*u,(20-k*4)*u)}
    if(fx==='spark')for(let i=0;i<4;i++){const k=((t/700)+i/4)%1,a=i*1.7+t/2000;x.globalAlpha=1-k;x.fillStyle='#ffd34d';x.beginPath();x.arc((50+Math.cos(a)*(38+k*8))*u,(40+Math.sin(a)*(30+k*8))*u,(1.6-k)*u,0,7);x.fill()}
    if(fx==='sweat'){const k=(t/1400)%1;x.globalAlpha=1-k*.7;x.fillStyle='#8fd3ff';x.beginPath();const X=74*u,Y=(26+k*10)*u;x.moveTo(X,Y-5*u);x.quadraticCurveTo(X+4*u,Y,X,Y+3*u);x.quadraticCurveTo(X-4*u,Y,X,Y-5*u);x.fill()}
    x.restore()}
}
// Effect sprites drawn by hand (portraits/_fx/, from tools/portrait-kit), shared by every ship.
const FX={z:'zzz',dots:'think','?':'question',spark:'sparkle',sweat:'sweat'},sprites={}
;['zzz','think','question','sparkle','sweat','heart','exclaim','anger'].forEach(n=>load(`portraits/_fx/${n}.png`).then(r=>{if(r.ok)sprites[n]=r.img}))
const SNAP=new Set(['eyes_half','eyes_closed','mouth_half','mouth_open'])
const ORDER=['eyes_left','eyes_right','eyes_up','eyes_half','eyes_closed','eyes_smile','brows_worried','brows_focus','mouth_half','mouth_open','mouth_smile','blush']
Puppet.prototype.sprite=function(fx,t){
  const img=sprites[fx==='happy'?'heart':FX[fx]];if(!img)return false
  const x=this.x,W=this.c.width,u=W/100,sz=26*u,k=img.width/img.height
  // Each sprite has its own motion: the Zs rise and fade, the question mark bounces, the drop slides, the rest pulse.
  let X=72*u,Y=6*u,a=1,s=1
  if(fx==='z'){const q=(t/2200)%1;Y=14*u-q*10*u;X+=q*6*u;a=Math.sin(q*Math.PI)}
  else if(fx==='?')Y-=Math.abs(Math.sin(t/300))*4*u
  else if(fx==='sweat'){const q=(t/1600)%1;Y=18*u+q*8*u;a=1-q*.6;s=.7}
  else s=1+.06*Math.sin(t/260)
  x.save();x.globalAlpha=a;x.drawImage(img,X,Y,sz*s*Math.min(1,k),sz*s/Math.max(1,k));x.restore();return true}
// One loop for every puppet on the page; it rests while the tab is hidden, and stops while there is none.
let last=0,running=false
function loop(t){if(t-last<31){requestAnimationFrame(loop);return}  // 30 frames a second are enough
  const dt=Math.min(.05,(t-(last||t))/1000);last=t
  if(!document.hidden)for(const p of all){if(!p.c.isConnected){all.delete(p);continue}if(p.c.offsetParent)p.tick(t,dt)}
  if(all.size)requestAnimationFrame(loop);else running=false}
function start(){if(!running){running=true;requestAnimationFrame(loop)}}
// The page's handle: a puppet per canvas.
window.Rig={has:n=>load(`portraits/${n}/default.png`).then(r=>r.ok),of:(c,name)=>c.puppet||(c.puppet=new Puppet(c,name)),
  each:(name,f)=>{for(const p of all)if(p.name===name)f(p)}}
})()

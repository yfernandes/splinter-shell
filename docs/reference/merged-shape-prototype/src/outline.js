// Merged outline of rounded boxes + inverted frame, adaptive marching squares.
function outline(W,H,inner,k,S,leaf){
  const n=S.length, hyp=Math.sqrt;
  function box(px,py,b){ // cx,cy,hw,hh,r
    const qx=Math.abs(px-b[0])-b[2]+b[4], qy=Math.abs(py-b[1])-b[3]+b[4];
    const ax=qx>0?qx:0, ay=qy>0?qy:0, m=qx>qy?qx:qy;
    return hyp(ax*ax+ay*ay)+(m<0?m:0)-b[4];
  }
  function smin(a,b){ const m=a<b?a:b, u=k-a>0?k-a:0, v=k-b>0?k-b:0; return (m>k?m:k)-hyp(u*u+v*v); }
  const d=new Float64Array(n);
  function sdf(x,y){
    let r=1e9;
    for(let i=0;i<n;i++){ d[i]=box(x,y,S[i]); if(d[i]<r) r=d[i]; }
    for(let i=0;i<n;i++) if(d[i]<k) for(let j=i+1;j<n;j++) if(d[j]<k){ const s=smin(d[i],d[j]); if(s<r) r=s; }
    return smin(r,-box(x,y,inner));
  }
  const cols=Math.ceil(W/leaf)+1, cache=new Map(); let evals=0;
  function at(i,j){ const key=j*cols+i; let v=cache.get(key); if(v===undefined){ v=sdf(i*leaf,j*leaf); evals++; cache.set(key,v);} return v; }
  const next=new Map(), pts=new Map();
  // edge ids: horizontal (i,j)->(i+1,j): 2*key ; vertical (i,j)->(i,j+1): 2*key+1
  function ph(i,j){ const id=2*(j*cols+i); if(!pts.has(id)){const a=at(i,j),b=at(i+1,j); pts.set(id,[(i+a/(a-b))*leaf,j*leaf]);} return id; }
  function pv(i,j){ const id=2*(j*cols+i)+1; if(!pts.has(id)){const a=at(i,j),b=at(i,j+1); pts.set(id,[i*leaf,(j+a/(a-b))*leaf]);} return id; }
  function cell(i,j){
    const a=at(i,j)>0,b=at(i+1,j)>0,c=at(i+1,j+1)>0,e=at(i,j+1)>0;
    const code=(a?1:0)|(b?2:0)|(c?4:0)|(e?8:0);
    if(code===0||code===15) return;
    const T=()=>ph(i,j),R=()=>pv(i+1,j),B=()=>ph(i,j+1),L=()=>pv(i,j);
    const s=(p,q)=>next.set(p,q); // positive region kept on the right
    switch(code){
      case 1:s(T(),L());break; case 2:s(R(),T());break; case 3:s(R(),L());break; case 4:s(B(),R());break;
      case 5:s(T(),L());s(B(),R());break; case 6:s(B(),T());break; case 7:s(B(),L());break; case 8:s(L(),B());break;
      case 9:s(T(),B());break; case 10:s(R(),T());s(L(),B());break; case 11:s(R(),B());break; case 12:s(L(),R());break;
      case 13:s(T(),R());break; case 14:s(L(),T());break;
    }
  }
  const big=16;
  for(let j=0;j*leaf<H;j+=big) for(let i=0;i*leaf<W;i+=big){
    (function rec(i,j,s){
      if(i*leaf>=W||j*leaf>=H) return;
      if(s===1){ cell(i,j); return; }
      const h=s/2; const c=at(i+h,j+h);
      if(Math.abs(c)>s*leaf*1.1) return;
      rec(i,j,h);rec(i+h,j,h);rec(i,j+h,h);rec(i+h,j+h,h);
    })(i,j,big);
  }
  const out=[]; // [len,x,y,...]
  while(next.size){ const st=next.keys().next().value; const loop=[]; let p=st;
    while(next.has(p)){ const q=next.get(p); next.delete(p); const z=pts.get(p); loop.push(z[0],z[1]); p=q; }
    out.push(loop.length/2); for(const v of loop) out.push(v);
  }
  out.evals=evals; return out;
}

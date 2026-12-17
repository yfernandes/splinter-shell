use std::{collections::HashMap,time::Instant};
use vello_cpu::{RenderContext,RenderSettings,Resources,Pixmap,kurbo::{BezPath,Rect,Shape},peniko::{Color,Fill}};
type B=[f64;5];
fn bx(x:f64,y:f64,b:&B)->f64{let q=((x-b[0]).abs()-b[2]+b[4],(y-b[1]).abs()-b[3]+b[4]);q.0.max(0.).hypot(q.1.max(0.))+q.0.max(q.1).min(0.)-b[4]}
fn smin(a:f64,b:f64,k:f64)->f64{a.min(b).max(k)-(k-a).max(0.).hypot((k-b).max(0.))}
fn sdf(x:f64,y:f64,inner:&B,k:f64,s:&[B])->f64{let mut d=[1e9;16];let mut r=1e9f64;for(i,b)in s.iter().enumerate(){d[i]=bx(x,y,b);r=r.min(d[i]);}
 for i in 0..s.len(){if d[i]<k{for j in i+1..s.len(){if d[j]<k{r=r.min(smin(d[i],d[j],k));}}}} smin(r,-bx(x,y,inner),k)}
struct M<'a>{l:f64,cols:i64,c:HashMap<i64,f64>,next:HashMap<i64,i64>,p:HashMap<i64,(f64,f64)>,f:&'a dyn Fn(f64,f64)->f64,w:f64,h:f64}
impl M<'_>{
 fn at(&mut self,i:i64,j:i64)->f64{let l=self.l;let f=self.f;*self.c.entry(j*self.cols+i).or_insert_with(||f(i as f64*l,j as f64*l))}
 fn ph(&mut self,i:i64,j:i64)->i64{let id=2*(j*self.cols+i);let(a,b)=(self.at(i,j),self.at(i+1,j));self.p.insert(id,((i as f64+a/(a-b))*self.l,j as f64*self.l));id}
 fn pv(&mut self,i:i64,j:i64)->i64{let id=2*(j*self.cols+i)+1;let(a,b)=(self.at(i,j),self.at(i,j+1));self.p.insert(id,(i as f64*self.l,(j as f64+a/(a-b))*self.l));id}
 fn cell(&mut self,i:i64,j:i64){let c=(self.at(i,j)>0.)as u8|((self.at(i+1,j)>0.)as u8)<<1|((self.at(i+1,j+1)>0.)as u8)<<2|((self.at(i,j+1)>0.)as u8)<<3;
  let segs:&[(u8,u8)]=match c{1=>&[(b'T',b'L')],2=>&[(b'R',b'T')],3=>&[(b'R',b'L')],4=>&[(b'B',b'R')],5=>&[(b'T',b'L'),(b'B',b'R')],6=>&[(b'B',b'T')],7=>&[(b'B',b'L')],8=>&[(b'L',b'B')],9=>&[(b'T',b'B')],10=>&[(b'R',b'T'),(b'L',b'B')],11=>&[(b'R',b'B')],12=>&[(b'L',b'R')],13=>&[(b'T',b'R')],14=>&[(b'L',b'T')],_=>&[]};
  for(a,b)in segs{let mut e=|s:&u8|match s{b'T'=>self.ph(i,j),b'B'=>self.ph(i,j+1),b'L'=>self.pv(i,j),_=>self.pv(i+1,j)};let x=e(a);let y=e(b);self.next.insert(x,y);}}
 fn rec(&mut self,i:i64,j:i64,s:i64){if i as f64*self.l>=self.w||j as f64*self.l>=self.h{return} if s==1{return self.cell(i,j)} let h=s/2;if self.at(i+h,j+h).abs()>s as f64*self.l*1.1{return} for(a,b)in[(0,0),(h,0),(0,h),(h,h)]{self.rec(i+a,j+b,h)}}
}
fn outline(w:f64,h:f64,f:&dyn Fn(f64,f64)->f64,l:f64)->Vec<Vec<(f64,f64)>>{let mut m=M{l,cols:(w/l).ceil()as i64+1,c:HashMap::new(),next:HashMap::new(),p:HashMap::new(),f,w,h};
 let mut j=0;while(j as f64)*l<h{let mut i=0;while(i as f64)*l<w{m.rec(i,j,16);i+=16}j+=16}
 let mut out=vec![];while let Some(&s)=m.next.keys().next(){let mut p=s;let mut v=vec![];while let Some(q)=m.next.remove(&p){v.push(m.p[&p]);p=q}out.push(v)}out}
fn med(v:&mut Vec<f64>)->(f64,f64){v.sort_by(f64::total_cmp);(v[v.len()/2],v[v.len()*95/100])}
fn scene(w:f64,h:f64,z:f64,t:f64)->(B,Vec<B>){let inner=[(48.*z+w-10.*z)/2.,h/2.,(w-58.*z)/2.,h/2.-10.*z,25.*z];
 let e=1.-(1.-t).powi(3);(inner,vec![[w*0.45,(-200.+e*230.+170.)*z-170.*z+0.*w,400.*z,180.*z,28.*z],[w-(-190.+e*200.)*z-0.,h*0.5,190.*z,200.*z,28.*z],[48.*z+(e*260.-130.)*z,h-130.*z,130.*z,110.*z,28.*z],[w*0.7,h+(150.-e*150.)*z,220.*z,120.*z,28.*z]])}
fn main(){
 for (name,w,h,z) in [("1920x1200 scale 1",1920u16,1200u16,1.0),("3840x2160 scale 2",3840,2160,2.0)]{
  let(wf,hf)=(w as f64,h as f64);let k=32.*z;let leaf=4.*z;
  let rt=rquickjs::Runtime::new().unwrap();let cx=rquickjs::Context::full(&rt).unwrap();
  cx.with(|c|c.eval::<(),_>(include_str!("outline.js")).unwrap());
  for thr in [0u16,3]{
  let mut ctx=RenderContext::new_with(w,h,RenderSettings{num_threads:thr,..Default::default()});let mut res=Resources::new();let mut pm=Pixmap::new(w,h);
  let(mut a,mut b,mut js,mut px)=(vec![],vec![],vec![],vec![]);let mut pts=0;let mut worst=(0u8,0usize);
  for n in 0..60{let t=n as f64/59.;let(inner,s)=scene(wf,hf,z,t);let f=|x:f64,y:f64|sdf(x,y,&inner,k,&s);
   let q=Instant::now();let o=outline(wf,hf,&f,leaf);a.push(q.elapsed().as_secs_f64()*1e3);pts=o.iter().map(|v|v.len()).sum();
   if thr==0{let src=format!("outline({wf},{hf},{inner:?},{k},{s:?},{leaf}).length");let q=Instant::now();cx.with(|c|{let _:i32=c.eval(src).unwrap();});js.push(q.elapsed().as_secs_f64()*1e3);}
   let q=Instant::now();let mut p=BezPath::new();p.extend(Rect::new(0.,0.,wf,hf).path_elements(0.1));
   for v in &o{for(i,c)in v.iter().enumerate(){if i==0{p.move_to(*c)}else{p.line_to(*c)}}p.close_path();}
   ctx.reset();ctx.set_fill_rule(Fill::EvenOdd);ctx.set_paint(Color::from_rgb8(30,32,48));ctx.fill_path(&p);ctx.flush();ctx.render(&mut pm,&mut res);b.push(q.elapsed().as_secs_f64()*1e3);
   if thr==0&&n%20==10{let q=Instant::now();let mut bad=0;let mut mx=0;let mut rf=vec![0u8;w as usize*h as usize];for y in 0..h as usize{for x in 0..w as usize{let d=f(x as f64+0.5,y as f64+0.5);rf[y*w as usize+x]=((0.5-d).clamp(0.,1.)*255.)as u8;}}px.push(q.elapsed().as_secs_f64()*1e3);
    for(i,c)in pm.data().iter().enumerate(){let e=c.a.abs_diff(rf[i]);if e>64{bad+=1}mx=mx.max(e);}worst=(worst.0.max(mx),worst.1.max(bad));}
   if thr==0&&z==1.0&&[14,59].contains(&n){let mut d=vec![];for c in pm.data(){let m=|v:u8|(v as u32+ (255-c.a as u32)*200/255)as u8;d.extend([m(c.r),m(c.g),m(c.b)]);}let fl=std::fs::File::create(format!("frame{n}.png")).unwrap();let mut e=png::Encoder::new(fl,w as u32,h as u32);e.set_color(png::ColorType::Rgb);e.write_header().unwrap().write_image_data(&d).unwrap();}
  }
  let(m,n5)=med(&mut a);let(r,r5)=med(&mut b);println!("{name} threads={thr}: outline rust {m:.2} ms (p95 {n5:.2}), points {pts}; vello fill {r:.2} ms (p95 {r5:.2})");
  if thr==0{let(m,n)=med(&mut js);let(p,_)=med(&mut px);println!("   outline QuickJS {m:.1} ms (p95 {n:.1}); per-pixel rust 1 thread {p:.0} ms; pixels off by >25%: {} max diff {}",worst.1,worst.0);}
 }}
}

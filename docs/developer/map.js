'use strict';

const payload=JSON.parse(document.querySelector('#map-data')?.textContent||'{}');
const help=document.querySelector('#map-help');
const root=document.querySelector('#layer-map');
const esc=value=>String(value??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));

function render(graph){
  const columns=graph.layers.map(layer=>({layer,nodes:graph.nodes.filter(node=>node.layer===layer.id)}));
  const W=300,H=96,P=22,top=100;
  const height=Math.max(...columns.map(column=>column.nodes.length))*H+top+P;
  const width=columns.length*W;
  const positions=new Map();
  columns.forEach((column,index)=>column.nodes.forEach((node,row)=>positions.set(node.id,{x:index*W+P,y:top+row*H})));
  const wires=graph.edges.map(edge=>{
    const a=positions.get(edge.source),b=positions.get(edge.target);
    const x=a.x+W-P*2,y=a.y+42,end=b.x,endY=b.y+42,lane=(x+end)/2;
    return `<path d="M${x},${y} C${lane},${y} ${lane},${endY} ${end},${endY}" marker-end="url(#arrow)"/>`;
  }).join('');
  const heads=columns.map((column,index)=>`<div class="layerHead" style="left:${index*W+P}px;width:${W-P*2}px"><b>${esc(column.layer.name)}</b><small>${esc(column.layer.description)}</small></div>`).join('');
  const cards=columns.flatMap(column=>column.nodes.map(node=>{
    const p=positions.get(node.id);
    return `<article class="layerNode" style="left:${p.x}px;top:${p.y}px;width:${W-P*2}px"><h3>${esc(node.name)}</h3><p>${esc(node.description)}</p></article>`;
  })).join('');
  root.innerHTML=`<div class="layerLegend">${columns.map(column=>`<span><b>${esc(column.layer.name)}</b> ${column.nodes.length} 个节点</span>`).join('')}</div>
    <div class="layerCanvas" style="width:${width}px;height:${height}px"><svg width="${width}" height="${height}" aria-label="DDD 分层依赖图"><defs><marker id="arrow" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto"><path d="M0 0 8 4 0 8Z"/></marker></defs>${wires}</svg>${heads}${cards}</div>`;
  help.hidden=true;
  root.hidden=false;
}

function renderGoals(goals){
  const required=new Set(goals.flatMap(g=>g.deps));
  const isolated=goals.filter(g=>!g.deps.length&&!required.has(g.id));
  const pending=new Set(goals.filter(g=>!isolated.includes(g)));
  const pos=new Map(), columns=[];
  while(pending.size){
    const next=[...pending].filter(g=>g.deps.every(id=>pos.has(id)));
    if(!next.length)throw Error('开发项前置关系无效');
    next.forEach((g,row)=>{
      pending.delete(g);
      pos.set(g.id,{x:columns.length*212,y:row*68});
    });
    columns.push(next);
  }
  const link=(g,style='')=>`<a class="goal" href="https://tonkic.github.io/SaveMyLiver/roadmap/?goal=${encodeURIComponent(g.id)}" ${style}>${esc(g.title)}</a>`;
  const width=columns.length*212-52;
  const height=Math.max(0,...columns.map(c=>c.length))*68;
  const wires=[], cards=[];
  for(const g of columns.flat()){
    const {x,y}=pos.get(g.id);
    cards.push(link(g,`style="left:${x}px;top:${y}px"`));
    for(const id of g.deps){
      const prev=pos.get(id), start=prev.x+160, from=prev.y+24, to=y+24;
      const path=x-start>52?`H${start+22} V${height-8} H${x-22} V${to} H${x}`:
        `C${start+30} ${from} ${x-30} ${to} ${x} ${to}`;
      wires.push(`<path d="M${start} ${from} ${path}" marker-end="url(#tip)"/>`);
    }
  }
  document.querySelector('#goal-count').textContent=`${goals.length} 项 · ${wires.length} 条依赖`;
  document.querySelector('#goal-map').innerHTML=(cards.length?`<div class="dag-scroll"><div class="dag" style="width:${width}px;height:${height}px">
    <svg width="${width}" height="${height}" aria-label="开发项前置关系"><defs><marker id="tip" markerWidth="7" markerHeight="7" refX="7" refY="3.5" orient="auto"><path d="M0 0 7 3.5 0 7Z" fill="#8680b9"/></marker></defs>${wires.join('')}</svg>${cards.join('')}</div></div>`:'')+
    (isolated.length?`<h3>独立开发项</h3><div class="independent">${isolated.map(g=>link(g)).join('')}</div>`:'');
}

if(payload.goals?.length)renderGoals(payload.goals);
if(payload.layers?.length&&payload.nodes?.length&&payload.edges){
  render(payload);
}

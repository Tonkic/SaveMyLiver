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

if(payload.goals?.length){
  const edges=payload.goals.reduce((sum,g)=>sum+g.deps.length,0);
  document.querySelector('#goal-count').textContent=`${payload.goals.length} 项 · ${edges} 条依赖`;
  document.querySelector('#goal-map').innerHTML=layeredDag(payload.goals,payload).html;
}
if(payload.layers?.length&&payload.nodes?.length&&payload.edges){
  render(payload);
}

'use strict';

// Runtime responsibilities only. Engineering order is independent of these columns.
function architectureLayout(goals, graph, {selected, roleId, metadata, inspect=false} = {}) {
  const byGoal = new Map(goals.map(g => [g.id,g]));
  const home = id => Object.hasOwn(graph.placements,id) ? graph.placements[id] : `goal:${id}`;
  const current = roleId || home(selected);
  const rows = graph.layers.map(layer => ({...layer, items:graph.nodes.filter(n=>n.layer===layer.id)}));
  const width=128, height=78, pitch=144, rail=144, step=174;
  const columns=[], slots=new Map();
  let right=rail;
  {
    // Size each business by its widest level, centering shorter rows without filling gaps.
    const byId=new Map(graph.nodes.map(n=>[n.id,n]));
    for(const [business,children] of Object.entries(graph.groups)){
      const members=[business,...children].map(id=>byId.get(id));
      const levels=rows.map(row=>members.filter(n=>n.layer===row.id));
      const span=Math.max(208,36+pitch*Math.max(...levels.map(level=>level.length)));
      columns.push({business,left:right,span});
      for(const level of levels)level.forEach((node,i)=>{
        const center=right+span/2+(i-(level.length-1)/2)*pitch;
        slots.set(node.id,{business,x:center-width/2});
      });
      right+=span;
    }
  }
  const totalWidth=right+12;
  const totalHeight=(rows.length-1)*step+height+68;
  const pos=new Map(), lanes=[], cards=[], wires=[];
  const panels=columns.map(({business,left,span},i)=>
    `<div aria-hidden="true" data-business="${esc(business)}" class="business-panel${slots.get(current)?.business===business?' active':''}" style="left:${left}px;width:${span}px"><span>${String(i+1).padStart(2,'0')}</span></div>`);
  const edges=graph.edges;
  const neighbors=new Set();
  for(const {source,target} of edges){
    if(!inspect&&slots.get(source).business!==slots.get(target).business)continue;
    if(source===current)neighbors.add(target);
    if(target===current)neighbors.add(source);
  }
  function rowLayout(layer,index){
    const y=34+index*step;
    const count=layer.items.length;
    const summary=layer.id==='business'?`${count} 个业务`:
      layer.id==='implementation'?`${count} 个实现`:`${count} 个模块`;
    const title=`<strong>${esc(layer.name)}</strong><span>${summary}</span>`;
    const label=metadata?`<button type="button" class="lane-label" data-act="lane" data-id="${esc(layer.id)}">${title}</button>`:`<div class="lane-label">${title}</div>`;
    lanes.push(`<div class="dag-lane" data-layer="${esc(layer.id)}" style="top:${y-12}px" title="${esc(layer.description)}">${label}</div>`);
    const items=[...layer.items].sort((a,b)=>slots.get(a.id).x-slots.get(b.id).x);
    items.forEach(n=>{
      const g=byGoal.get(n.goal), primary=g&&home(g.id)===n.id;
      const cardWidth=width;
      const {x,business}=slots.get(n.id);
      pos.set(n.id,{x,y,width,height,row:index,business});
      const caption=n.name;
      const tooltip=[layer.name,caption,n.description].join(' · ');
      const kind=primary?(metadata?'node':'goal'):'role-card';
      const attrs=`class="dag-card ${kind} ${current===n.id?'selected':neighbors.has(n.id)?'neighbor':''} ${n.candidate?'candidate':''}" data-layer="${esc(layer.id)}" data-role="${esc(n.id)}" data-id="${esc(g?.id)}" title="${esc(tooltip)}" style="left:${x}px;top:${y}px;width:${cardWidth}px;height:${height}px"`;
      const detail=n.candidate?'<small>候选 · 未接入</small>':metadata&&g?metadata(g):`<small>${esc(n.hint)}</small>`;
      const body=`<b>${esc(caption)}</b>${detail}`;
      cards.push(`<button type="button" ${attrs} data-act="${g?'goal':'role'}">${body}</button>`);
    });
  }
  rows.forEach((row,i)=>rowLayout(row,i));

  function connect(source,target){
    const a=pos.get(source), b=pos.get(target);
    if(!a||!b)return;
    const x=a.x+a.width/2, end=b.x+b.width/2;
    const distance=Math.abs(b.row-a.row), sign=b.row>a.row?1:-1;
    const y=a.y+(sign>0?a.height:0), dest=b.y+(distance&&sign<0?b.height:0);
    const mid=(y+dest)/2;
    const d=`M${x} ${y}C${x} ${mid+sign*15} ${end} ${mid-sign*15} ${end} ${dest}`;
    const hot=source===current||target===current;
    const delta=distance?-sign*7:-7;
    const arrow=`<path class="arrow" d="M${end} ${dest}l-4 ${delta}h8Z"/>`;
    const candidate=graph.nodes.some(n=>n.candidate&&(n.id===source||n.id===target));
    const cross=a.business!==b.business;
    const hidden=cross&&!(inspect&&hot);
    wires.push(`<g class="${hot?'hot':''} ${candidate?'candidate':''} ${cross?'cross-group':''}" ${hidden?'display="none"':''} data-from="${esc(source)}" data-to="${esc(target)}"><path d="${d}"/>${arrow}</g>`);
  }
  for(const {source,target} of edges)connect(source,target);
  const html=`<div class="layered-dag grouped" style="width:${totalWidth}px;height:${totalHeight}px">${panels.join('')}${lanes.join('')}
    <svg class="wires" width="${totalWidth}" height="${totalHeight}" aria-label="跨层依赖">${wires.join('')}</svg>${cards.join('')}</div>`;
  return {width:totalWidth,height:totalHeight,focus:pos.get(current),html};
}

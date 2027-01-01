'use strict';

// Both views use horizontal lanes. Only planning edges use goal prerequisites.
function layeredDag(goals, graph, {selected, roleId, planning=false, related=[], metadata, inspect=false} = {}) {
  const byGoal = new Map(goals.map(g => [g.id,g]));
  const home = id => Object.hasOwn(graph.placements,id) ? graph.placements[id] : `goal:${id}`;
  const current = planning ? home(selected) : roleId || home(selected);
  const rows = graph.layers.map(layer => ({...layer, items:graph.nodes.filter(n=>
    n.layer===layer.id && (!planning || (n.goal && home(n.goal)===n.id)))}));
  const extra = goals.filter(g=>!Object.hasOwn(graph.placements,g.id));
  const width=128, height=78, pitch=144, rail=144, step=174;
  const columns=[], slots=new Map();
  let right=rail;
  if(!planning){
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
  const totalWidth=planning?rail+Math.max(...rows.map(row=>row.items.length),extra.length)*pitch+12:right+12;
  const totalHeight=(rows.length-1)*step+height+(planning?40:68)+(planning && extra.length ? 110 : 0);
  const pos=new Map(), lanes=[], cards=[], wires=[];
  const panels=columns.map(({business,left,span},i)=>
    `<div aria-hidden="true" data-business="${esc(business)}" class="business-panel${slots.get(current)?.business===business?' active':''}" style="left:${left}px;width:${span}px"><span>${String(i+1).padStart(2,'0')}</span></div>`);
  const edges=planning ? goals.flatMap(g=>g.deps.map(id=>({source:home(id),target:home(g.id)}))) : graph.edges;
  const neighbors=new Set();
  for(const {source,target} of edges){
    if(!planning&&!inspect&&slots.get(source).business!==slots.get(target).business)continue;
    if(source===current)neighbors.add(target);
    if(target===current)neighbors.add(source);
  }
  function rowLayout(layer,index,support=false){
    const y=support?totalHeight-96:(planning?18:34)+index*step;
    const spacing=(totalWidth-rail-12)/Math.max(1,layer.items.length);
    const count=layer.items.length;
    const summary=planning?`${count} 个开发项`:layer.id==='business'?`${count} 个用例`:
      layer.id==='implementation'?`${count} 个选项`:`${count} 个模块`;
    const title=`<strong>${esc(layer.name)}</strong><span>${summary}</span>`;
    const label=metadata&&!support?`<button type="button" class="lane-label" data-act="lane" data-id="${esc(layer.id)}">${title}</button>`:`<div class="lane-label">${title}</div>`;
    lanes.push(`<div class="${support?'support-rail':'dag-lane'}" data-layer="${esc(layer.id)}" style="top:${y-12}px" title="${esc(layer.description)}">${label}</div>`);
    const items=planning?layer.items:[...layer.items].sort((a,b)=>slots.get(a.id).x-slots.get(b.id).x);
    items.forEach((n,i)=>{
      const g=byGoal.get(n.goal), primary=g&&home(g.id)===n.id;
      const cardWidth=support?Math.min(250,spacing-12):width;
      const slot=slots.get(n.id);
      const x=slot?slot.x:rail+i*spacing+(spacing-cardWidth)/2;
      pos.set(n.id,{x,y,width:cardWidth,height,row:index,business:slot?.business});
      const caption=planning&&primary?g.title:n.name;
      const tooltip=[layer.name,caption,planning?'':n.description].filter(Boolean).join(' · ');
      const kind=primary?(metadata?'node':'goal'):'role-card';
      const attrs=`class="dag-card ${kind} ${current===n.id?'selected':neighbors.has(n.id)?'neighbor':''} ${n.candidate?'candidate':''}" data-layer="${esc(layer.id)}" data-role="${esc(n.id)}" data-id="${esc(g?.id)}" title="${esc(tooltip)}" style="left:${x}px;top:${y}px;width:${cardWidth}px;height:${height}px"`;
      const detail=n.candidate?'<small>候选 · 未接入</small>':metadata&&g?metadata(g):`<small>${esc(planning?g.status:n.hint)}</small>`;
      const body=`<b>${esc(caption)}</b>${detail}`;
      cards.push(`<button type="button" ${attrs} data-act="${g?'goal':'role'}">${body}</button>`);
    });
  }
  rows.forEach((row,i)=>rowLayout(row,i));
  if(planning && extra.length)rowLayout({id:'support',name:'其他开发项',description:'不计入运行时架构的开发记录',
    items:extra.map(g=>({id:home(g.id),goal:g.id,name:g.title}))},rows.length,true);

  function connect(source,target,impact=false){
    const a=pos.get(source), b=pos.get(target);
    if(!a||!b)return;
    const x=a.x+a.width/2, end=b.x+b.width/2;
    const distance=Math.abs(b.row-a.row), sign=b.row>a.row?1:-1;
    const y=a.y+(sign>0?a.height:0), dest=b.y+(distance&&sign<0?b.height:0);
    let d;
    if(!distance){
      const lane=Math.max(3,y-24-Math.min(36,Math.abs(x-end)/20));
      d=`M${x} ${y}V${lane}H${end}V${dest}`;
    }else if(distance===1){
      const mid=(y+dest)/2;
      d=`M${x} ${y}C${x} ${mid+sign*15} ${end} ${mid-sign*15} ${end} ${dest}`;
    }else{
      const side=x+end<totalWidth?rail-6:totalWidth-7;
      d=`M${x} ${y}v${sign*27}H${side}V${dest-sign*27}H${end}V${dest}`;
    }
    const hot=source===current||target===current;
    const delta=distance?-sign*7:-7;
    const arrow=impact?'':`<path class="arrow" d="M${end} ${dest}l-4 ${delta}h8Z"/>`;
    const candidate=!planning&&graph.nodes.some(n=>n.candidate&&(n.id===source||n.id===target));
    const cross=!planning && a.business!==b.business;
    const hidden=cross&&!(inspect&&hot);
    wires.push(`<g class="${impact?'impact':hot?'hot':''} ${candidate?'candidate':''} ${cross?'cross-group':''}" ${hidden?'display="none"':''} data-from="${esc(source)}" data-to="${esc(target)}"><path d="${d}"/>${arrow}</g>`);
  }
  for(const {source,target} of edges)connect(source,target);
  if(planning&&selected)for(const id of related)connect(home(selected),home(id),true);
  const html=`<div class="layered-dag ${planning?'planning':'grouped'}" style="width:${totalWidth}px;height:${totalHeight}px">${panels.join('')}${lanes.join('')}
    <svg class="wires" width="${totalWidth}" height="${totalHeight}" aria-label="${planning?'开发前置':'跨层依赖'}">${wires.join('')}</svg>${cards.join('')}</div>`;
  return {width:totalWidth,height:totalHeight,focus:pos.get(current),html};
}

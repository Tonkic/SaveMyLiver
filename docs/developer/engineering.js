'use strict';

// A feature groups deliverables. It is not a runtime layer or a dependency.
const featureCatalog=[
  ['导航','nav',['nav'],'视角对准、小地图寻路、信标接近与脱困'],
  ['文字识别','ocr',['ocr'],'读出游戏画面中的文字和位置'],
  ['MCP 接入','agent',['agent'],'让 AI 调用工具，核对参数并返回结果'],
  ['活动包','packs',['packs','events','run'],'安装与分享、活动编排、执行与交接'],
  ['画面识别','frames',['frames','wait','vision'],'识别图像、文字和连续画面中的变化'],
  ['分身管理','session',['session','admin'],'桌面分身、多开和会话查看'],
  ['脚本模块','scripts',['scripts'],'检查运行条件，启动、跟踪和停止脚本'],
  ['AI 接管','monitor',['monitor','tests'],'排除阻塞，恢复中断的自动化流程'],
  ['桌面管理器','session',['desktop'],'管理器、桌宠与活动操作界面'],
  ['攻略与资料','box',['guides'],'攻略查询与本机资料管理'],
  ['开发路线图','graph',['roadmap'],'功能拆分、工程 DAG 与本机提示词归档'],
];
function featureOf(g){
  if(g.feature)return g.feature;
  const definition=featureCatalog.find(([, ,ids])=>ids.includes(g.id))||featureCatalog.find(([, ,ids])=>ids.includes(g.modules?.[0]));
  return definition?.[0]||g.title||'';
}

// Take the full upstream closure first, then group by the earliest possible stage.
// The order of the archive only breaks ties. Never infer edges from grouping or prompts.
function engineeringPlan(goals, scope='') {
  const byId=new Map(goals.map(g=>[g.id,g]));
  const targets=goals.filter(g=>!scope || scope===`goal:${g.id}` || scope===`feature:${featureOf(g)}`);
  const own=new Set(targets.map(g=>g.id)), ids=new Set(own);
  for(const id of ids){
    const g=byId.get(id);
    if(!g)throw Error('找不到前置开发项：'+id);
    for(const dep of g.deps)ids.add(dep);
  }
  const items=goals.filter(g=>ids.has(g.id));
  const successors=new Map(items.map(g=>[g.id,[]]));
  const pending=new Map(items.map(g=>[g.id,g.deps.length]));
  const edges=[];
  for(const g of items)for(const source of g.deps){
    successors.get(source).push(g);
    edges.push({source,target:g.id});
  }
  const stages=[], rank=new Map();
  let ready=items.filter(g=>!g.deps.length);
  while(ready.length){
    const next=[];
    for(const g of ready){
      rank.set(g.id,stages.length);
      for(const child of successors.get(g.id)){
        pending.set(child.id,pending.get(child.id)-1);
        if(!pending.get(child.id))next.push(child);
      }
    }
    stages.push(ready);
    ready=next;
  }
  if(rank.size!==items.length)throw Error('前置项形成循环，请调整依赖');
  return {items,own,edges,stages,rank,successors};
}

function engineeringPicker(goals, scope, escape){
  const option=(key,title)=>`<option value="${escape(key)}" ${scope===key?'selected':''}>${escape(title)}</option>`;
  const features=[...new Set(goals.map(featureOf))];
  return `<select id="plan-scope" aria-label="按功能或交付目标查看">${option('','全部开发项')}
    <optgroup label="按功能">${features.map(f=>option('feature:'+f,f)).join('')}</optgroup>
    <optgroup label="按交付目标">${goals.map(g=>option('goal:'+g.id,g.title)).join('')}</optgroup></select>`;
}

function engineeringLayout(plan, selected, escape){
  const {stages,rank,edges,own,successors}=plan;
  const w=184,h=90,pitch=258,step=112,pad=14,pos=new Map(),cards=[],lines=[];
  const longest=Math.max(1,...stages.map(s=>s.length));
  const skips=edges.filter(e=>rank.get(e.target)>rank.get(e.source)+1);
  const top=68+skips.length*8;
  const width=2*pad+w+Math.max(0,stages.length-1)*pitch,height=top+step*longest;
  stages.forEach((stage,i)=>{
    const x=pad+i*pitch;
    cards.push(`<div class="eng-stage" style="left:${x}px;width:${w}px"><b>阶段 ${i+1}</b><span>${stage.length>1?stage.length+' 项可并行':'1 项'}</span></div>`);
    stage.forEach((g,j)=>{
      const y=top+(j+(longest-stage.length)/2)*step;
      pos.set(g.id,{x,y,width:w,height:h});
      const note=!own.has(g.id)?'外部前置':!successors.get(g.id).length?'交付项':g.deps.length?`${g.deps.length} 项前置`:'可先做';
      cards.push(`<button type="button" class="eng-card ${g.id===selected?'selected':''} ${own.has(g.id)?'':'external'}" data-stage="${i+1}" data-id="${escape(g.id)}" data-act="goal" title="${escape(g.title)}" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px"><b>${escape(g.title)}</b><small><span>${note}</span>${escape(g.status)}</small></button>`);
    });
  });
  let track=0;
  for(const {source,target} of edges){
    const a=pos.get(source),b=pos.get(target),x=a.x+w,y=a.y+h/2,end=b.x-2,dest=b.y+h/2;
    // Route non-adjacent edges through the gutter above intervening stages.
    const d=rank.get(target)===rank.get(source)+1
      ? `M${x} ${y}C${x+38} ${y} ${end-38} ${dest} ${end} ${dest}`
      : `M${x} ${y}h19V${50+track++*8}H${end-19}V${dest}H${end}`;
    lines.push(`<g data-from="${escape(source)}" data-to="${escape(target)}" class="${source===selected||target===selected?'active':''}"><path d="${d}"/><path class="tip" d="M${end} ${dest}l-7 -4v8Z"/></g>`);
  }
  const html=`<div class="engineering-dag" style="width:${width}px;height:${height}px"><svg aria-hidden="true" width="${width}" height="${height}">${lines.join('')}</svg>${cards.join('')}</div>`;
  return {width,height,focus:pos.get(selected),html};
}

function openEngineeringGuide(root){
  const {goals}=JSON.parse(document.querySelector('#map-data').textContent);
  if(!goals?.length)return;
  const escape=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  const params=new URLSearchParams(location.search);
  let scope=goals.some(g=>g.id===params.get('goal'))?'goal:'+params.get('goal'):'';
  const picker=root.querySelector('#scope-selector'),board=root.querySelector('#engineering-board');
  picker.innerHTML=engineeringPicker(goals,scope,escape);
  let plan;
  function draw(id){
    const g=plan.items.find(item=>item.id===id);
    board.innerHTML=engineeringLayout(plan,id,escape).html;
    const names=ids=>ids.map(key=>goals.find(item=>item.id===key).title).join('、');
    root.querySelector('#step-info').textContent=g?`${g.title}　·　先完成：${names(g.deps)||'无'}　·　后续：${names(plan.successors.get(id).map(x=>x.id))||'无'}`:'选择卡片查看它的前置项和后续工作。';
    board.querySelector('.selected')?.focus({preventScroll:true});
  }
  function update(){
    scope=picker.querySelector('select').value;
    plan=engineeringPlan(goals,scope);
    root.querySelector('#plan-size').textContent=`${plan.stages.length} 个阶段 · ${plan.items.length} 个开发项`;
    draw('');board.scrollLeft=0;
  }
  picker.onchange=update;
  board.onclick=e=>{const b=e.target.closest('.eng-card');if(b)draw(b.dataset.id);};
  update();
}
if(typeof document!=='undefined' && document.querySelector('#engineering-page'))openEngineeringGuide(document.querySelector('#engineering-page'));

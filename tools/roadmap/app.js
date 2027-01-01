'use strict';
const $ = s => document.querySelector(s);
const modal = $('#modal');
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;'}[c]));
const paths = {
  graph:'M3 4h6v6H3zM15 3h6v6h-6zM15 15h6v6h-6zM9 7h3v11h3M12 6h3',
  box:'M3 7l9-5 9 5v10l-9 5-9-5zM3 7l9 5 9-5M12 12v10M7.5 4.5l9 5',
  chat:'M4 4h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H9l-5 4v-4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1M7 9h10M7 13h6',
  history:'M3 11a9 9 0 1 1 2 7M3 5v6h6M12 7v6l4 2', search:'M18 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15.5 15.5 21 21',
  branch:'M6 3v12m3 3a3 3 0 1 1-6 0 3 3 0 1 1 6 0M21 6a3 3 0 1 1-6 0 3 3 0 1 1 6 0M18 9q0 9-9 9',
  commit:'M2 12h5m10 0h5M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0', plus:'M4 12h16M12 4v16', minus:'M4 12h16',
  fit:'M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6', close:'M6 6l12 12M18 6 6 18', next:'m9 5 7 7-7 7',
  edit:'M4 16 17 3l4 4L8 20l-5 1zM14 6l4 4', code:'M7 8l-5 4 5 4m10-8 5 4-5 4M14 4l-4 16',
  file:'M5 2h9l5 5v15H5zM13 2v6h6M9 12h6m-6 4h4', check:'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M8 12l3 3 5-6',
  agent:'M2 6h20v14H2zM12 6V2M7 11v3m10-3v3M10 17h4', session:'M2 4h20v13H2zM12 17v4M7 21h10',
  packs:'M3 5h18v5H3zM5 10v11h14V10m-9 4h4', scripts:'M2 4h20v16H2zM6 9l3 3-3 3m6 0h5',
  frames:'M6 6h12v12H6zM9 9h6v6H9zM9 3v3m6-3v3M9 18v3m6-3v3M3 9h3m-3 6h3m12-6h3m-3 6h3',
  nav:'M3 11 21 3l-8 18-2-8Z', ocr:'M3 8V4h4m10 0h4v4M3 16v4h4m10 0h4v-4M8 10V8h8v2M12 8v9m-2 0h4',
  run:'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M10 8l6 4-6 4z', wait:'M5 3h14M5 21h14M7 3v5l10 8v5M17 3v5L7 16v5',
  monitor:'M2 12h5l3-8 4 16 3-8h5', lock:'M5 10h14v11H5zM8 10V7a4 4 0 0 1 8 0v3M12 14v3',
  'nav-check':'M9 5H5v16h14V5h-4M9 3h6v4H9zM8 14l3 3 5-6', events:'M3 4h6v6H3zM15 14h6v6h-6zM6 10v7h9M12 7h6v4',
  hand:'M7 12V6a1.5 1.5 0 0 1 3 0v5-7a1.5 1.5 0 0 1 3 0v7-6a1.5 1.5 0 0 1 3 0v7-4a1.5 1.5 0 0 1 3 0v8q0 6-6 6h-1q-3 0-5-3l-4-6q-1-3 2-2l2 2',
};
const icon = (name, size=17) => `<svg width="${size}" height="${size}" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"><path d="${paths[name] || paths.box}"/></svg>`;
function btn(act, label, id='', cls='', title='') {
  return `<button type="button" class="${cls}" data-act="${act}" data-id="${esc(id)}" ${title ? `title="${esc(title)}" aria-label="${esc(title)}"` : ''}>${label}</button>`;
}
const closeBtn = btn('close',icon('close'),'','square','关闭');
const tabs=[['dag','graph','分层开发图'],['engineering','branch','工程 DAG'],['features','branch','按功能分类'],['layered','box','职责索引'],['contracts','box','业务规则'],['dependencies','code','源码依赖']];
let architecture, roleId='', projectScope='', projectPlan;
let data, rev, commits, statuses, branch, pending, readonly=false, repoUrl='', tab='features', selected='nav', toastTimer, resize;
const goal = id => data.goals.find(g=>g.id===id);
const mod = id => data.modules.find(m=>m.id===id);
const promptById = id => data.prompts.find(p=>p.id===id);
const commit = sha => commits.find(c=>c.sha===sha);
const promptFiles = p => [...(p.codeFiles||[]),...Object.values(p.changes).flat()];
const files = g => [...new Set([...g.modules.flatMap(id=>mod(id).files),...records(g.id).flatMap(promptFiles)])];
const related = list => commits.filter(c=>list.some(f=>Object.hasOwn(c.files,f)));
const records = id => data.prompts.filter(p=>p.goal===id).sort((a,b)=>b.date.localeCompare(a.date));
const provenance = p => (p.aiSummary?'AI 整理摘要':p.source)+(p.private?' · 仅本机':'');
const badge = status => `<span class="badge s${statuses.indexOf(status)}">${status==='已实现'||status==='已验收'?icon('check',14):'<i></i>'}${esc(status)}</span>`;
const tile = (id, size=20) => `<span class="tile t-${id}">${icon(id,size)}</span>`;
const number = g => 'G-'+String(data.goals.indexOf(g)+1).padStart(2,'0');
const jump = g => btn('goal',`${icon('graph',14)}${esc(g.title)}`,g.id,'chip');
const none = text => `<p class="empty">${esc(text)}</p>`;
function notify(text) {
  $('#toast').textContent=text; clearTimeout(toastTimer);
  toastTimer=setTimeout(()=>$('#toast').textContent='',2700);
}
async function api(path, body) {
  const opts={headers:{'X-Roadmap':'1','Content-Type':'application/json'}};
  if(body) Object.assign(opts,{method:'POST',body:JSON.stringify(body)});
  const response=await fetch('/api/'+path,opts);
  const result=await response.json();
  if(!response.ok) throw new Error(result);
  return result;
}
function section(title, content, action='') {
  return `<section><h3>${title}${action}</h3>${content}</section>`;
}
function commitRow(c, scope=[]) {
  const subset=scope.filter(path=>Object.hasOwn(c.files,path));
  const count=subset.length||Object.keys(c.files).length;
  return btn('commit',`<span class="rowBody"><span class="meta"><code>${c.sha.slice(0,7)}</code> ${c.date} · ${count} 个文件</span><span class="summary">${esc(c.title)}</span></span>${icon('next',15)}`,JSON.stringify([c.sha,subset]),'row');
}
function promptRow(p) {
  const who=p.agent||p.model;
  const count=readonly?'':` · ${new Set(promptFiles(p)).size} 文件`;
  return btn('prompt',`<span class="rowBody"><span class="meta">${esc(provenance(p))} · ${esc(p.date)}${who?' · '+esc(who):''}${count}</span><span class="summary">${esc(p.text)}</span></span>${icon('next',15)}`,p.id,'row');
}
function details() {
  const g=goal(selected), list=readonly?[]:files(g), ps=records(g.id), cs=related(list);
  const controls=readonly?'':btn('editGoal',`${icon('edit',15)} 编辑`,g.id,'quiet');
  const promptEmpty=readonly?'暂无公开提示词。':'暂无记录，Git 不包含原始提示词。';
  const role=tab==='dag'?activeRole(g):null, layer=role&&architecture.layerGraph.layers.find(l=>l.id===role.layer);
  const relations=role?roleSummary(role):`<p>${esc(g.note)}</p>
    <div class="relations"><span>先完成</span>${g.deps.map(id=>jump(goal(id))).join('')||'无'}</div>
    <div class="relations"><span>后续工作</span>${(projectPlan.successors.get(g.id)||[]).map(jump).join('')||'无'}</div>
    <div class="relations"><span>关联模块</span>${g.modules.map(id=>esc(mod(id)?.name||id)).join('、')||'未指定'}</div>`;
  $('aside').innerHTML=`<div class="asideHead">${esc(layer?.name||'开发记录')} ${controls}${btn('hide',icon('close'),'','square','收起详情')}</div>
    <div class="scroll"><div class="hero"><div class="flex">${tile(g.id,24)}<div><div class="meta">${number(g)}　${badge(g.status)}</div><h2>${esc(role?.name||g.title)}</h2></div></div>${relations}</div>
    ${planRows(plans.filter(p=>p.goal===g.id||p.related.includes(g.id)))}
    ${reviewSection(g)}
    ${readonly?'':section('源码',btn('sources',icon('code',16)+`查看 ${list.length} 个文件及关联模块`,g.id,'moduleLink'))}
    ${section('演进记录 <em>'+ps.length+'</em>',evolution(g,ps)||none(promptEmpty),readonly?'':btn('addPrompt',icon('plus',15)+' 记录提示词',g.id,'link'))}
    ${readonly?'':section('文件相关提交 <em>'+cs.length+'</em>',cs.slice(0,2).map(c=>commitRow(c,list)).join('')||none('暂无提交'),cs.length>2?btn('all',`全部 ${icon('next',14)}`,g.id,'link'):'')}
    ${readonly?'':section('验收记录',g.evidence?`<p>${esc(g.evidence)}</p>`:none('未记录验收证据'),btn('editGoal','填写',g.id,'link'))}</div>`;
}

function activeRole(g){
  const {nodes,placements}=architecture.layerGraph;
  return nodes.find(n=>n.id===roleId&&n.goal===g.id)||nodes.find(n=>n.id===placements[g.id]);
}
function roleSummary(role){
  const {nodes,edges}=architecture.layerGraph;
  const incoming=nodes.filter(n=>edges.some(e=>e.source===n.id&&e.target===role.id));
  const outgoing=nodes.filter(n=>edges.some(e=>e.source===role.id&&e.target===n.id));
  const links=(name,items)=>items.length?`<div class="relations"><span>${name}</span>${items.map(roleButton).join('')}</div>`:'';
  return `<p>${esc(role.description)}</p>`+links('使用方',incoming)+links('依赖',outgoing);
}
function roleButton(n){
  return btn('role',esc(n.name)+(n.candidate?' · 候选':''),n.id,'chip');
}
function layout() {
  if(tab==='engineering')return engineeringLayout(projectPlan,selected,esc);
  return architectureLayout(data.goals,architecture.layerGraph,{selected,roleId:activeRole(goal(selected))?.id,inspect:$('main').classList.contains('inspect'),metadata(g){
    return `<span class="metrics"><span>提示词</span><span title="所属开发项的提示词">${icon('chat',14)} ${records(g.id).length}</span></span>`;
  }});
}
let graph, scale=1, tx=0, ty=0;
function transform() {
  $('#scene').style.transform=`translate(${tx}px,${ty}px) scale(${scale})`;
  $('#percent').textContent=Math.round(scale*100)+'%';
}
function fit(focus=false) {
  const w=$('#canvas').clientWidth, h=$('#canvas').clientHeight-60;
  const minScale=focus ? (w<760 ? .91 : .76) : .08;
  scale=Math.min(1.25,Math.max(minScale,Math.min((w-38)/graph.width,(h-36)/graph.height)));
  tx=(w-scale*graph.width)/2;ty=(h-scale*graph.height)/2;
  if(focus && graph.focus){
    const {x,y,width,height}=graph.focus;
    if(tx<0)tx=Math.min(12,Math.max(w-graph.width*scale-12,w/2-(x+width/2)*scale));
    if(ty<0)ty=Math.min(10,Math.max(h-graph.height*scale-10,h/2-(y+height/2)*scale));
  }
  transform();
}
function zoom(factor,x=$('#canvas').clientWidth/2,y=$('#canvas').clientHeight/2) {
  const next=Math.min(2,Math.max(.08,scale*factor));
  tx=x-(x-tx)*next/scale;ty=y-(y-ty)*next/scale;scale=next;transform();
}
function canvas() {
  const el=$('#canvas'); let drag;
  el.onpointerdown=e=>{
    if(e.target.closest('button,.tools')||e.button!==0)return;
    drag=[e.clientX-tx,e.clientY-ty];el.setPointerCapture(e.pointerId);
  };
  el.onpointermove=e=>{if(drag){tx=e.clientX-drag[0];ty=e.clientY-drag[1];transform();}};
  el.onlostpointercapture=()=>{drag=null;};
  el.onwheel=e=>{e.preventDefault();const r=el.getBoundingClientRect();zoom(e.deltaY>0?.91:1.1,e.clientX-r.left,e.clientY-r.top);};
  resize=new ResizeObserver(()=>{
    graph=layout();$('#scene').innerHTML=graph.html;fit(true);
  });
  resize.observe(el);
}
function statusStats(){
  return statuses.map(s=>{const n=projectPlan.items.filter(g=>g.status===s).length;return n?`<span>${badge(s)} ${n}</span>`:'';}).join('');
}
function board() {
  const project=tab==='engineering';
  if(project){
    projectPlan=engineeringPlan(data.goals,projectScope);
    if(!projectPlan.items.length)projectPlan=engineeringPlan(data.goals,projectScope='');
    if(!projectPlan.rank.has(selected))selected=projectPlan.stages[0][0].id;
  }else if(!architecture.layerGraph.placements[selected]){selected='session';roleId='connection';}
  graph=layout();
  const heading=project?`工程 DAG <em>${projectPlan.stages.length} 个阶段 · ${projectPlan.items.length} 项</em>`:`分层开发图 <em>${Object.keys(architecture.layerGraph.groups).length} 个业务</em>`;
  const actions=readonly?btn('promptsAll',icon('chat')+`公开提示词 ${data.prompts.length}`,'','quiet'):project?btn('split',icon('plus')+' 拆分新功能','','primary'):'';
  const legend=project?`<div class="plan-controls">${engineeringPicker(data.goals,projectScope,esc)}${readonly?'':btn('editGoal','新增开发项','','quiet')}<span>前置项 → 后续工作 · 同列可并行 · 虚线框为外部前置</span></div>`:
    `<div class="dag-key">${architecture.layerGraph.layers.map(l=>btn('lane',esc(l.name),l.id,'lane-link',`${l.name} · ${l.description}`)).join('')}<span>竖虚线分隔业务 · 选中卡片查看跨区依赖</span></div>`;
  return `<div class="board"><div class="toolbar"><div><h1>${heading}</h1>${project?`<div class="stats">${statusStats()}</div>`:''}</div>${actions}</div>${legend}
    <div id="canvas"><div id="scene">${graph.html}</div><div class="tools">${btn('minus',icon('minus'),'','square','缩小')}<span id="percent"></span>${btn('plus',icon('plus'),'','square','放大')}${btn('fit',icon('fit'),'','square','适应画布')}</div><div class="hint">${icon('hand',15)} 拖动画布 · 滚轮缩放</div></div></div><aside></aside>`;
}
function render(next=tab, inspect=false) {
  const main=$('main'), same=tab===next;
  tab=next;resize?.disconnect();
  const visibleTabs=readonly?tabs.filter(([id])=>['features','dag','engineering','layered'].includes(id)):tabs;
  $('nav').innerHTML=visibleTabs.map(([id,symbol,label])=>btn('tab',icon(symbol)+label,id,tab===id?'current':'')).join('');
  $('#branch').innerHTML=icon('branch',15)+esc(branch)+(readonly?' <span class="roTag">只读</span>':'');
  $('#search').innerHTML=icon('search')+'<span>搜索</span><kbd>Ctrl K</kbd>';
  if(tab==='features'){
    main.className='library';renderFeatures();
    if(!same)$('.opened')?.scrollIntoView({block:'nearest'});
  } else if(tab==='layered'||tab==='contracts'||tab==='dependencies'){
    main.className='architectureView';renderArchitecture();
    if(!same)main.scrollTop=0;
  } else {
    if(inspect)main.className='workspace inspect';
    else if(!same)main.className='workspace hidden';
    main.innerHTML=board();details();canvas();
    if(tab==='engineering')$('#plan-scope').onchange=e=>{
      projectScope=e.target.value;
      const view=engineeringPlan(data.goals,projectScope);
      selected=view.stages[0][0].id;
      main.className='workspace hidden';render('engineering');
    };
  }
}
function show(title,content,wide=false) {
  modal.className=wide?'wide':'';
  modal.innerHTML=`<div class="dialogHead"><h2>${esc(title)}</h2>${closeBtn}</div><div class="dialogBody">${content}</div>`;
  if(!modal.open)modal.showModal();
  modal.scrollTop=0;
}
function moduleView(m) {
  const gs=data.goals.filter(g=>g.modules.includes(m.id));
  const ps=data.prompts.filter(p=>gs.some(g=>p.goal===g.id||p.related?.includes(g.id))||promptFiles(p).some(f=>m.files.includes(f)));
  show(m.name,section('功能模块',m.files.map(f=>btn('file',icon('file')+esc(f),f,'moduleLink')).join('')||none('尚无文件'),readonly?'':btn('editModule','编辑模块',m.id,'link'))+
    section('关联目标',gs.map(jump).join('')||none('尚无目标'))+section('相关提示词',ps.map(promptRow).join('')||none('未留存'))+
    section('文件相关提交',related(m.files).map(c=>commitRow(c,m.files)).join('')||none('无提交')));
}
function fileView(path,line=0) {
  const anchor=Number.isInteger(line)&&line>0?'#L'+line:'';
  const ps=data.prompts.filter(p=>p.codeFiles?.includes(path)||Object.values(p.changes).flat().includes(path));
  const ghLink=repoUrl?`<a class="moduleLink extLink" href="${esc(repoUrl)}/blob/${encodeURIComponent(branch)}/${path.split('/').map(encodeURIComponent).join('/')}${anchor}" target="_blank" rel="noopener">${icon('code',16)} 在 GitHub 查看源码 ↗</a>`:'';
  show(path,ghLink+section('改动过此文件的提示词',ps.map(promptRow).join('')||none('未留存'))+
    section('提交记录',related([path]).map(c=>commitRow(c,[path])).join('')||none('无提交')));
}
function promptView(p) {
  const rows=readonly?[]:Object.entries(p.changes).map(([sha,list])=>commit(sha)?commitRow(commit(sha),list):none(sha.slice(0,7)+' 不在当前历史：'+list.join('、')));
  const origin=[p.agent,p.model,p.capturedAt?.replace('T',' ')||p.date].filter(Boolean);
  show('提示词溯源',`<div class="meta">${esc(origin.join(' · '))}</div>`+
    section('提示词 · '+esc(provenance(p)),`<blockquote>${esc(p.text)}</blockquote>`,readonly?'':btn('editPrompt','编辑记录',p.id,'link'))+
    (p.codeFiles?.length?section('同轮源码改动',p.codeFiles.map(f=>btn('file',icon('file')+esc(f),f,'moduleLink')).join('')):'')+
    section('主目标',jump(goal(p.goal)))+(p.related?.length?section('关联目标（非依赖）',p.related.map(goal).map(jump).join('')):'')+
    (readonly?'':section('关联代码',rows.join('')||none('暂未关联提交'))+
      section('决策与复核',`<p>${esc(p.note||'暂无记录')}</p>`)+btn('deletePrompt','删除此提示词',p.id,'danger')));
}
function commitView(c,subset) {
  const list=subset.length?subset:Object.keys(c.files);
  if(readonly) {
    const gh=repoUrl?`<a class="primary extLink" href="${esc(repoUrl)}/commit/${esc(c.sha)}" target="_blank" rel="noopener">在 GitHub 查看完整差异 ↗</a>`:'';
    const rows=list.map(f=>`<div class="moduleLink">${icon('file')}<span>${esc(f)}</span><small>+${esc(c.files[f][0])} −${esc(c.files[f][1])}</small></div>`).join('');
    show('提交记录 · '+c.sha.slice(0,7),`<p>${esc(c.title)}</p><div class="meta">${c.date} · 当前范围 ${list.length} / ${Object.keys(c.files).length} 个文件 ${subset.length?btn('commit','展开整个提交',JSON.stringify([c.sha,[]]),'link'):''}</div><div class="extRow">${gh}</div>`+section('变更文件',rows||none('无文件变更')));
    return;
  }
  const options=list.map(f=>`<option value="${esc(f)}">${esc(f)}　+${esc(c.files[f][0])} −${esc(c.files[f][1])}</option>`).join('');
  show('代码差异 · '+c.sha.slice(0,7),`<p>${esc(c.title)}</p><div class="meta">${c.date} · 当前范围 ${list.length} / ${Object.keys(c.files).length} 个文件 ${subset.length?btn('commit','展开整个提交',JSON.stringify([c.sha,[]]),'link'):''}</div>
    ${list.length?`<select id="path" aria-label="选择变更文件">${options}</select><div class="compare"><div id="linked"></div><pre></pre></div>`:none('没有可展示的单文件差异。')}`,true);
  if(!list.length)return;
  const selector=$('#path');
  selector.onchange=async()=>{
    const path=selector.value, pre=$('pre');
    const ps=data.prompts.filter(p=>p.changes[c.sha]?.includes(path));
    $('#linked').innerHTML=section('关联提示词',ps.map(promptRow).join('')||none('此文件的提示词未留存。'),btn('attach','关联',JSON.stringify([c.sha,path]),'link'));
    pre.textContent='读取差异…';
    try {
      const {patch,clipped}=await api('diff?'+new URLSearchParams({sha:c.sha,path}));
      if(selector.value!==path)return;
      pre.innerHTML=patch.split('\n').map(line=>`<span class="${line.startsWith('+')?'add':line.startsWith('-')?'del':line.startsWith('@@')?'hunk':''}">${esc(line)}\n</span>`).join('')+(clipped?'… 超出 250,000 字符，后续内容已省略':'');
      pre.scrollTop=0;
    } catch(e){pre.textContent=e.message;}
  };
  selector.onchange();
}
function search() {
  show(readonly?'搜索路线图':'搜索工作台',`<input id="query" placeholder="${readonly?'开发项、功能、提示词…':'目标、模块、源文件、提示词、Git 提交…'}"><div id="results"></div>`);
  const input=$('#query');input.focus();
  const aliases={agent:'API 接入 Agent 接入',session:'副会话连接 原有通道 多会话支持',scripts:'脚本交接 脚本运行',monitor:'监控与修复 中断交接 巡检与恢复',vision:'图像分析',wait:'条件等待',ocr:'OCR 文字识别'};
  const all=data.goals.map(g=>['goal','开发项',g.title,g.id,[featureOf(g),g.note,aliases[g.id]].join(' ')]);
  for(const n of architecture.layerGraph.nodes){
    if(n.name!==goal(n.goal)?.title)all.push(['role','架构图',n.name,n.id,n.hint+' '+n.description]);
  }
  if(!readonly){
    const paths=new Set([...data.modules.flatMap(m=>m.files),...data.prompts.flatMap(promptFiles)]);
    all.push(...data.modules.map(m=>['module','模块',m.name,m.id,'']),...[...paths].map(f=>['file','文件',f,f,'']));
  }
  all.push(...data.prompts.map(p=>['prompt','提示词',p.text,p.id,[p.note,provenance(p),...[p.goal,...(p.related||[])].map(goal).map(g=>featureOf(g)+' '+g.title)].join(' ')]),...commits.map(c=>['commit','提交',c.sha.slice(0,7)+' '+c.title,JSON.stringify([c.sha,[]]),c.sha]));
  input.oninput=()=>{
    const q=input.value.trim().toLowerCase();
    $('#results').innerHTML=all.filter(r=>(r[2]+' '+r[4]).toLowerCase().includes(q)).slice(0,60).map(([act,type,title,id])=>btn(act,`<small>${type}</small><span class="summary">${esc(title)}</span>`,id,'row')).join('')||none('没有匹配的结果。');
  };
  input.oninput();
}

// Editors operate on a copy. Nothing changes on screen until the revision is accepted.
const field=(label,name,value='',extra='')=>`<label>${label}<input name="${name}" value="${esc(value)}" ${extra}></label>`;
const area=(label,name,value='',extra='')=>`<label>${label}<textarea name="${name}" rows="3" ${extra}>${esc(value)}</textarea></label>`;
function select(label,name,entries,current) {
  return `<label>${label}<select name="${name}">${entries.map(([key,text])=>`<option value="${esc(key)}" ${key===current?'selected':''}>${esc(text)}</option>`).join('')}</select></label>`;
}
function checks(title,name,items,chosen) {
  return `<fieldset><legend>${title}</legend><div class="choices">${items.map(([id,text])=>`<label><input type="checkbox" name="${name}" value="${esc(id)}" ${chosen.includes(id)?'checked':''}>${esc(text)}</label>`).join('')}</div></fieldset>`;
}
async function save(next,inboxId) {
  const result=await api('state',{rev,data:next,inboxId});
  if(inboxId)pending=Math.max(0,pending-1);
  rev=result.rev;data=next;modal.close();notify('已保存到本机');
}
function editor(title,content,group,id,collect,inboxId) {
  show(title,`<form>${content}<footer><div role="alert"></div>${btn('close','取消','','quiet')}<button class="primary">保存</button></footer></form>`);
  const form=$('form');
  form.onsubmit=async e=>{
    e.preventDefault();const submit=form.querySelector('.primary');submit.disabled=true;
    try {
      const next=structuredClone(data), item=collect(new FormData(form));
      item.id=id||inboxId||crypto.randomUUID();
      if(id)next[group][next[group].findIndex(x=>x.id===id)]=item;
      else if(group==='prompts')next.prompts.unshift(item);
      else next[group].push(item);
      await save(next,inboxId);
      if(group==='goals'||group==='prompts'){
        selected=group==='goals'?item.id:item.goal;roleId='';
        if(tab==='engineering'&&!engineeringPlan(data.goals,projectScope).rank.has(selected))projectScope='';
        expanded=featureOf(goal(selected));
      }
      render();
      if(group==='prompts')promptView(item);
      if(group==='modules')moduleView(item);
    } catch(err) {form.querySelector('[role=alert]').textContent=err.message;submit.disabled=false;}
  };
}
function editGoal(id,preset={}) {
  const g=goal(id)||{deps:[],modules:[],...preset};
  editor(id?'编辑开发项':'新建开发项',field('开发项名称','title',g.title,'required maxlength="90"')+
    field('所属功能','feature',featureOf(g),'list="featureNames" maxlength="60" placeholder="选择已有功能，或输入新名称"')+
    `<datalist id="featureNames">${featureNames().map(n=>`<option value="${esc(n)}"></option>`).join('')}</datalist>`+
    select('状态','status',statuses.map(s=>[s,s]),g.status)+area('目标说明与验收标准','note',g.note)+
    checks('前置目标','deps',data.goals.filter(x=>x.id!==id).map(x=>[x.id,x.title]),g.deps)+
    checks('关联模块','modules',data.modules.map(m=>[m.id,m.name]),g.modules)+
    area('验收证据','evidence',g.evidence,'placeholder="记录验证范围、版本和结果，区分离线验证与实机验证。"'),
    'goals',id,f=>({...Object.fromEntries(f),feature:f.get('feature').trim(),reviews:g.reviews||[],deps:f.getAll('deps'),modules:f.getAll('modules')}));
}
function editModule(id) {
  const m=mod(id)||{files:[]};
  editor(id?'编辑模块':'新建模块',field('模块名称','name',m.name,'required maxlength="90"')+
    area('仓库相对路径，每行一个文件','files',m.files.join('\n'),'placeholder="src/service.rs"'),
    'modules',id,f=>({name:f.get('name'),files:[...new Set(f.get('files').split('\n').map(s=>s.trim()).filter(Boolean))]}));
}
function editPrompt(id,goalId=selected,attachment=null,incoming=null) {
  const p=promptById(id)||{goal:goalId,changes:{},date:new Date().toLocaleDateString('sv-SE')};
  if(incoming)Object.assign(p,{...incoming,date:incoming.date.slice(0,10),capturedAt:incoming.date,source:'原文'});
  const changes=structuredClone(p.changes);
  if(attachment){
    const [sha,path]=attachment;
    changes[sha]=[...new Set([...(changes[sha]||[]),path])];
  }
  const options=commits.filter(c=>Object.keys(c.files).length).map(c=>[c.sha,c.sha.slice(0,7)+' · '+c.title]);
  const first=attachment?.[0]||Object.keys(changes).find(commit)||(goal(p.goal)&&related(files(goal(p.goal)))[0]?.sha);
  const goals=data.goals.map(g=>[g.id,g.title]);
  if(incoming)goals.unshift(['','请选择归属目标']);
  editor(incoming?'复核并归档':id?'编辑提示词':'记录提示词',`<p class="notice">${icon('lock',15)} 保存到本机。非私有记录可在后续同步时公开。请先移除密钥和私人信息。</p>`+
    (p.codeFiles?.length?`<p class="observed">同轮源码改动：${esc(p.codeFiles.join('、'))}</p>`:'')+
    select('开发目标','goal',goals,p.goal)+
    checks('关联目标（不改变依赖）','related',goals.filter(([key])=>key),p.related||[])+
    `<div class="pair">${select('来源','source',[['原文','原文'],['摘要','摘要'],['ai','AI 整理摘要']],p.aiSummary?'ai':p.source)}${field('日期','date',p.date,'type="date" required')}</div>`+
    select('同步范围','visibility',[['local','仅本机'],['public','允许公开同步'],...(id&&p.private===undefined?[['keep','沿用原同步范围']]:[])],id&&p.private===undefined?'keep':p.private===false?'public':'local')+
    area('提示词','text',p.text,'required placeholder="原文请照录。整理摘要时，说说哪里不方便，希望怎么改。"')+
    '<p class="notice">例如：脚本已经跑起来了，页面还显示“正在启动”。能不能早点告诉我它启动成功了？测试结果放在下方的复核栏。</p>'+
    field('模型（可选）','model',p.model)+area('决策与复核（可选）','note',p.note)+
    select('关联提交 · 勾选实际改动的文件，可跨提交选择','sha',options,first)+
    '<div id="picked"></div><div id="files"></div>', 'prompts',id,f=>{
      if(!f.get('goal'))throw Error('请选择归属目标');
      f.delete('sha');f.delete('file');
      const related=f.getAll('related').filter(key=>key!==f.get('goal'));
      const aiSummary=f.get('source')==='ai', visibility=f.get('visibility');
      f.delete('visibility');
      if(aiSummary && (!p.aiSummary || f.get('text')!==p.text) && /^(?:我(?:们)?|本轮|此次|本次)?(?:已(?:经)?(?:完成|实现|新增|修复|添加|更新)|做了以下|完成了以下)|^(?:工作总结|改动清单|本轮变更)[：:]/.test(f.get('text').trim()))
        throw Error('请用日常的话写成请求，说说哪里不方便、希望怎么改。');
      if(aiSummary)f.set('source','摘要');
      const item={...p,...Object.fromEntries(f),changes,related,aiSummary};
      if(visibility!=='keep')item.private=visibility==='local';
      return item;
    },incoming?.id);
  const picker=$('select[name=sha]');
  function picked(){
    $('#picked').innerHTML=Object.entries(changes).map(([sha,list])=>btn('unpick',`${sha.slice(0,7)} · ${list.length} 文件 ${icon('close',13)}`,sha,'chip','移除此提交关联')).join('')||'<small>未选择文件，可稍后补充</small>';
  }
  $('#picked').onclick=e=>{const b=e.target.closest('button');if(b){delete changes[b.dataset.id];picker.onchange();}};
  picker.onchange=()=>{
    picked();const sha=picker.value, list=Object.keys(commit(sha)?.files||{});
    $('#files').innerHTML=checks('文件范围','file',list.map(f=>[f,f]),changes[sha]||[]);
  };
  $('#files').onchange=()=>{
    const paths=new FormData($('form')).getAll('file');
    if(paths.length)changes[picker.value]=paths;else delete changes[picker.value];
    picked();
  };
  picker.onchange();
}
function focusGoal(id,fromCard=false,role='') {
  modal.close();selected=id;expanded=featureOf(goal(id));roleId=role;
  const dest=role?'dag':'engineering';
  if(dest==='engineering' && (!projectPlan || !projectPlan.rank.has(id)))projectScope='';
  if(tab!==dest || (dest==='engineering'&&!projectPlan.rank.has(id)))render(dest,true);
  else {
    $('main').className='workspace inspect';
    graph=layout();$('#scene').innerHTML=graph.html;details();
    if(!fromCard)fit(true);
  }
}
document.addEventListener('click',async e=>{
  const b=e.target.closest('[data-act]');if(!b||!data)return;
  const {act,id}=b.dataset;
  if(handleMapAction(act,id))return;
  switch(act){
    case 'tab': render(id);break;
    case 'hide':
      $('main').className='workspace hidden';
      graph=layout();$('#scene').innerHTML=graph.html;break;
    case 'close': modal.close();break;
    case 'search': search();break;
    case 'goal': focusGoal(id,b.classList.contains('dag-card')||b.classList.contains('eng-card'),b.dataset.role);break;
    case 'project': projectScope='goal:'+id;selected=id;roleId='';render('engineering',true);break;
    case 'split': if(!readonly)splitFeature();break;
    case 'role': {
      const n=architecture.layerGraph.nodes.find(n=>n.id===(b.dataset.role||id));
      if(n?.goal)focusGoal(n.goal,false,n.id);
      else if(n)show(n.name,roleSummary(n));
      break;
    }
    case 'module': moduleView(mod(id));break;
    case 'file': fileView(id);break;
    case 'reference': fileView(...JSON.parse(id));break;
    case 'dependency': selectDependency(id);break;
    case 'prompt': promptView(promptById(id));break;
    case 'all': {const list=files(goal(id));show('文件相关提交',related(list).map(c=>commitRow(c,list)).join('')||none('当前历史中没有相关提交。'));break;}
    case 'commit': {const [sha,list]=JSON.parse(id);commitView(commit(sha),list);break;}
    case 'editModule': editModule(id);break;
    case 'editGoal': editGoal(id,tab==='engineering'&&projectScope.startsWith('feature:')?{feature:projectScope.slice(8)}:{});break;
    case 'editPrompt': editPrompt(id);break;
    case 'addPrompt': editPrompt('',id||selected);break;
    case 'attach': {
      const a=JSON.parse(id);
      const g=[goal(selected),...data.goals].find(g=>files(g).includes(a[1]));
      if(!data.prompts.length){editPrompt('',g?.id,a);break;}
      show('关联提示词',btn('newAttached','记录新提示词',JSON.stringify([g?.id||selected,a]),'primary')+
        section('或选择已有记录',data.prompts.map(p=>btn('existing',esc(p.text),JSON.stringify([p.id,a]),'row')).join('')));
      break;
    }
    case 'newAttached': editPrompt('',...JSON.parse(id));break;
    case 'existing': {const [key,a]=JSON.parse(id);editPrompt(key,selected,a);break;}
    case 'deletePrompt':
      if(confirm('删除这条提示词和它的文件关联？此操作不可撤销。')){
        try{await save({...data,prompts:data.prompts.filter(p=>p.id!==id)});render();}
        catch(err){alert(err.message);}
      }break;
    case 'minus': zoom(.85);break;
    case 'plus': zoom(1.18);break;
    case 'fit': fit();break;
  }
});
document.addEventListener('keydown',e=>{
  if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'&&data&&!modal.open){e.preventDefault();search();}
});
let refreshing=false;
async function refreshArchive(){
  if(refreshing||document.hidden||modal.open||!data)return;
  refreshing=true;
  try {
    const current=rev;
    const progress=await api('progress');
    if(modal.open||rev!==current)return;
    if(progress.rev===current){
      if(JSON.stringify(plans)===JSON.stringify(progress.plans))return;
      plans=progress.plans;
    }else{
      const next=await api('state');
      if(modal.open||rev!==current||next.rev<=current)return;
      ({data,rev,commits,statuses,branch,pending,plans,architecture}=next);
    }
    if(tab==='features')renderFeatures();
    else if(tab==='dag'||tab==='engineering'){
      const scroll=$('aside .scroll').scrollTop;
      render(tab);
      $('aside .scroll').scrollTop=scroll;
    }
    notify('已同步本机开发记录');
  } catch(e){notify('同步失败，请检查本机服务');}
  finally{refreshing=false;}
}
const staticMeta=document.querySelector('meta[name="roadmap-static"]');
const boot=staticMeta?fetch(staticMeta.content).then(r=>{if(!r.ok)throw Error('无法加载路线图数据');return r.json();}):api('state');
boot.then(s=>{
  ({data,rev,commits,statuses,branch,pending,architecture}=s);
  plans=s.plans||[];
  readonly=Boolean(s.readonly);
  repoUrl=s.repoUrl||'';
  const params=new URLSearchParams(location.search);
  const linked=readonly&&goal(params.get('goal'));
  selected=linked?linked.id:(goal('session')?'session':data.goals[0].id);
  roleId=linked?params.get('role'):'connection';
  const project=params.get('view')==='engineering'||!architecture.layerGraph.placements[selected];
  if(project && linked)projectScope='goal:'+selected;
  expanded=featureOf(goal(selected));
  render(project?'engineering':'dag',Boolean(linked));
  if(!readonly){
    setInterval(refreshArchive,5000);
    modal.addEventListener('close',refreshArchive);
    document.addEventListener('visibilitychange',refreshArchive);
  }
}).catch(err=>{$('main').textContent='加载失败：'+err.message;});

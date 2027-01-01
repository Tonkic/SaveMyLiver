'use strict';
let dependency='window';

function reference(entry,label='') {
  if(!entry)return none('未定位到源码');
  const {path,line,symbol}=entry;
  return btn('reference',`${label?`<b>${esc(label)}</b>`:''}<code>${esc(path)}:${line}</code>`,
    JSON.stringify([path,line]),'sourceRef',symbol?`${label} · ${symbol} · ${path}:${line}`:'');
}
let flowSelection='';
function activityFlow(flow,contracts) {
  if(!flow?.length)return '';
  const steps=flow.filter(step=>contracts.some(c=>c.id===step.contract));
  if(!steps.length)return '';
  if(!steps.some(step=>step.contract===flowSelection))flowSelection=steps[0].contract;
  return `<section class="activityFlow" aria-label="活动执行流程"><h2>一次活动怎样执行？</h2>
    <p>选择步骤查看判断依据。这里展示典型流程，不是实时运行记录。</p>
    <ol>${steps.map((s,i)=>`<li><button type="button" data-step="${esc(s.contract)}" aria-pressed="${s.contract===flowSelection}"><small>${i+1}</small>${esc(s.label)}</button></li>`).join('')}</ol>
    <div class="flowDetail" aria-live="polite"></div></section>`;
}
function selectFlow(key) {
  const step=architecture.flow.find(s=>s.contract===key), c=architecture.contracts.find(item=>item.id===key);
  if(!step||!c)return;
  flowSelection=key;
  document.querySelectorAll('.activityFlow [data-step]').forEach(b=>b.setAttribute('aria-pressed',b.dataset.step===key));
  $('.flowDetail').innerHTML=`<h3>${esc(c.title)}</h3><p>${esc(step.detail)}</p>
    <p class="flowStop"><b>停止条件</b> ${esc(c.stop)}</p><div>${reference(c.implementation,'实现')}${reference(c.test,'测试')}</div>
    <button type="button" class="chip" id="flowRule">查看完整规则 ↓</button>`;
  $('#flowRule').onclick=()=>{
    const card=Array.from(document.querySelectorAll('.contracts article')).find(a=>a.dataset.rule===key);
    card?.focus({preventScroll:true});card?.scrollIntoView({block:'center'});
  };
}
function contractView({contracts,modules,flow}) {
  const fields=[['inputs','输入'],['rule','判断'],['result','执行'],['stop','停止']];
  return `<h1>业务规则 <em>${contracts.length}</em></h1><p>从一个问题开始，查看谁做判断、何时停止。测试入口不代表已通过验收。</p>
    ${activityFlow(flow,contracts)}
    <div class="contracts">${contracts.map(c=>`<article tabindex="-1" data-rule="${esc(c.id||'')}">
      <h2>${icon(c.goal,21)} ${esc(c.title)}</h2>
      <dl>${fields.map(([k,label])=>`<div class="${k}"><dt>${label}</dt><dd>${esc(c[k])}</dd></div>`).join('')}</dl>
      ${reference(c.implementation,'实现')}${reference(c.test,'测试')}
      <div class="contractLinks">${goal(c.goal)?jump(goal(c.goal)):''}
      ${modules.includes(c.module)?btn('dependency',icon('code')+esc(c.module)+' 的依赖',c.module,'chip'):''}</div>
    </article>`).join('')}</div>`;
}
function selectDependency(id) {
  dependency=id;
  render('dependencies');
  $('main').scrollTop=0;
  $('#dependency')?.focus({preventScroll:true});
}
function dependencyView({modules,edges,cycles=[]}) {
  if(!modules.length)return none('没有可用的 Rust 模块');
  if(!modules.includes(dependency))dependency=modules[0];
  const pairs=edges.filter(e=>e.reciprocal&&e.source<e.target);
  function column(incoming){
    const rows=edges.filter(e=>(incoming?e.target:e.source)===dependency);
    return `<article><h2>${incoming?'谁引用它':'它引用谁'} <em>${rows.length}</em></h2>${rows.map(e=>{
      const other=incoming?e.source:e.target;
      return `<div class="edgeRow">${btn('dependency',`<code>${esc(e.source)} → ${esc(e.target)}</code>`+
        (e.reciprocal?'<span>双向</span>':''),other,'edgeLink')}${reference(e)}</div>`;
    }).join('')||none('未扫描到显式引用')}</article>`;
  }
  return `<h1>源码依赖</h1><p>${modules.length} 个 Rust 模块 · ${edges.length} 条显式引用 · ${pairs.length} 组双向引用</p>
    <div class="depBar"><label for="dependency">当前模块</label><select id="dependency">${modules.map(m=>`<option ${m===dependency?'selected':''}>${esc(m)}</option>`).join('')}</select>
    <small>引用方 → 被引用方。选择箭头切换模块，选择文件查看首次引用。</small></div>
    <details class="reciprocals"><summary>全部双向引用 · ${pairs.length} 组</summary>
    <p>双向引用是复核线索，不一定是设计缺陷。选择一组查看两个方向。</p>
    ${pairs.map(e=>btn('dependency',`${esc(e.source)} ↔ ${esc(e.target)}`,e.source,'chip')).join('')}</details>
    ${cycles.length?`<details class="reciprocals cycleList"><summary>多跳环路示例 · ${cycles.length} 条</summary>
      <p>每条引用最多选一条最短返回路径，合并起点不同的同一环。展开后可逐跳查看首次引用。</p>
      ${cycles.map(path=>`<details><summary><code>${path.map(esc).join(' → ')}</code></summary>
        ${path.slice(1).map((target,i)=>{const source=path[i];const edge=edges.find(e=>e.source===source&&e.target===target);
          return `<div class="edgeRow">${btn('dependency',esc(source)+' → '+esc(target),source,'edgeLink')}${reference(edge)}</div>`;
        }).join('')}</details>`).join('')}</details>`:''}
    <div class="dependencies">${column(true)}${column(false)}</div>
    <p>仅扫描 Git 跟踪的 Rust 文件中的显式引用，可能包含测试和条件编译代码。不是完整调用图，也不是开发项的前置关系。</p>`;
}
function layeredView({layerGraph}) {
  if(!layerGraph?.layers?.length)return none('此快照没有分层架构数据，请重新导出。');
  const columns=layerGraph.layers.map(layer=>({layer,nodes:layerGraph.nodes.filter(node=>node.layer===layer.id)}));
  const W=300,H=96,G=26,P=22,top=72;
  const height=Math.max(...columns.map(column=>column.nodes.length))*H+top+P;
  const width=columns.length*W;
  const positions=new Map();
  columns.forEach((column,index)=>column.nodes.forEach((node,row)=>positions.set(node.id,{x:index*W+P,y:top+row*H})));
  const wires=layerGraph.edges.map(edge=>{
    const a=positions.get(edge.source),b=positions.get(edge.target);
    const x=a.x+W-P*2,y=a.y+42,end=b.x,endY=b.y+42,lane=(x+end)/2;
    return `<path d="M${x},${y} C${lane},${y} ${lane},${endY} ${end},${endY}" marker-end="url(#arrow)"/>`;
  }).join('');
  const heads=columns.map((column,index)=>`<div class="layerHead" style="left:${index*W+P}px;width:${W-P*2}px"><b>${esc(column.layer.name)}</b><small>${esc(column.layer.description)}</small></div>`).join('');
  const cards=columns.flatMap((column,index)=>column.nodes.map(node=>{
    const p=positions.get(node.id);
    return `<article class="layerNode" style="left:${p.x}px;top:${p.y}px;width:${W-P*2}px"><h3>${esc(node.name)}</h3><p>${esc(node.description)}</p></article>`;
  })).join('');
  return `<h1>分层架构图</h1><p>只保留业务层、抽象层和具体接口实现层。箭头表示跨层依赖；同层调度或调用不进入此图。</p>
    <div class="layerLegend">${columns.map(column=>`<span><b>${esc(column.layer.name)}</b> ${column.nodes.length} 个节点</span>`).join('')}</div>
    <div class="layerCanvas" style="width:${width}px;height:${height}px"><svg width="${width}" height="${height}" aria-label="DDD 分层依赖图"><defs><marker id="arrow" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto"><path d="M0 0 8 4 0 8Z"/></marker></defs>${wires}</svg>${heads}${cards}</div>
    <p class="layerNote">实现细节、源码入口和测试由 <code>llmdoc/</code> 维护；此图只说明职责和允许的依赖方向。</p>`;
}
function renderArchitecture() {
  const content=!architecture?none('此快照没有架构数据，请重新导出。'):
    tab==='layered'?layeredView(architecture):tab==='contracts'?contractView(architecture):dependencyView(architecture);
  $('main').innerHTML=`<div class="archPage">${content}</div>`;
  if($('.activityFlow')){
    document.querySelectorAll('.activityFlow [data-step]').forEach(b=>b.onclick=()=>selectFlow(b.dataset.step));
    selectFlow(flowSelection);
  }
  const picker=$('#dependency');
  if(picker)picker.onchange=()=>selectDependency(picker.value);
}

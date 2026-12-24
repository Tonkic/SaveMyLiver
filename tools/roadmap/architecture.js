'use strict';
let dependency='window';

function reference(entry,label='') {
  if(!entry)return none('未定位到源码');
  const {path,line,symbol}=entry;
  return btn('reference',`${label?`<b>${esc(label)}</b>`:''}<code>${esc(path)}:${line}</code>`,
    JSON.stringify([path,line]),'sourceRef',symbol?`${label} · ${symbol} · ${path}:${line}`:'');
}
function contractView({contracts,modules}) {
  const fields=[['inputs','输入'],['rule','判断'],['result','执行'],['stop','停止']];
  return `<h1>业务规则 <em>${contracts.length}</em></h1><p>从一个问题开始，查看谁做判断、何时停止。测试入口不代表已通过验收。</p>
    <div class="contracts">${contracts.map(c=>`<article>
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
function dependencyView({modules,edges}) {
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
    <div class="dependencies">${column(true)}${column(false)}</div>
    <p>仅扫描 Git 跟踪的 Rust 文件中的显式引用，可能包含测试和条件编译代码。不是完整调用图，也不是开发项的前置关系。</p>`;
}
function renderArchitecture() {
  const content=!architecture?none('此快照没有架构数据，请重新导出。'):
    tab==='contracts'?contractView(architecture):dependencyView(architecture);
  $('main').innerHTML=`<div class="archPage">${content}</div>`;
  const picker=$('#dependency');
  if(picker)picker.onchange=()=>selectDependency(picker.value);
}

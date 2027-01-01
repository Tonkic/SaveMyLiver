'use strict';
const payload=JSON.parse(document.getElementById('map-data').textContent);
const esc=value=>String(value??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));

if(payload.goals?.length){
  const root=document.querySelector('#goal-map');
  const controls=document.querySelector('.map-controls');
  const {nodes,goals,placements}=payload;
  let selected='session', roleId='connection', planning=false, inspect=false;
  function render(){
    const goal=goals.find(g=>g.id===selected);
    const role=nodes.find(n=>n.id===(planning?placements[selected]:roleId));
    root.innerHTML=layeredDag(goals,payload,{selected,roleId,planning,inspect}).html;
    const link=goal?`<a href="https://tonkic.github.io/SaveMyLiver/roadmap/?goal=${encodeURIComponent(goal.id)}&amp;role=${encodeURIComponent(role?.id||'')}">${esc(goal.title)} · 查看公开提示词 ↗</a>`:'';
    document.querySelector('#role-info').innerHTML=(role?`<b>${esc(role.name)}</b>　${esc(role.description)}　`:'')+link;
    document.querySelector('#legend').textContent=planning?'前置开发项 → 后续开发项，不代表运行时调用':'竖虚线分隔业务 · 选择节点查看跨区依赖，再选一次收起';
    controls.querySelectorAll('button').forEach(b=>b.setAttribute('aria-pressed',String((b.dataset.mode==='plan')===planning)));
  }
  root.onclick=e=>{
    const b=e.target.closest('[data-role]');if(!b)return;
    inspect=!planning&&(!inspect||roleId!==b.dataset.role);
    selected=b.dataset.id;roleId=b.dataset.role;
    render();root.querySelector('.selected')?.focus({preventScroll:true});
  };
  controls.onclick=e=>{
    const mode=e.target.dataset.mode;if(!mode)return;
    planning=mode==='plan';
    inspect=false;
    if(!planning&&!placements[selected]){selected='session';roleId='connection';}
    render();
  };
  document.querySelector('#goal-count').textContent=`${goals.length} 个开发项`;
  document.querySelector('#map-help').hidden=true;
  controls.hidden=false;
  render();
}

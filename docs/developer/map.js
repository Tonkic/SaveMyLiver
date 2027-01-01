'use strict';
const payload=JSON.parse(document.getElementById('map-data').textContent);
const esc=value=>String(value??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));

if(payload.goals?.length){
  const root=document.querySelector('#goal-map');
  const {nodes,goals}=payload;
  let roleId='connection', inspect=false;
  function render(){
    const role=nodes.find(n=>n.id===roleId);
    const goal=goals.find(g=>g.id===role.goal);
    root.innerHTML=architectureLayout(goals,payload,{roleId,inspect}).html;
    const link=goal?`<a href="https://tonkic.github.io/SaveMyLiver/roadmap/?goal=${encodeURIComponent(goal.id)}&amp;role=${encodeURIComponent(role?.id||'')}">查看公开提示词 ↗</a>`:'';
    const deps=payload.edges.filter(e=>e.source===roleId).map(e=>nodes.find(n=>n.id===e.target));
    const info=`<b>${esc(role.name)}</b>　${esc(role.description)}`;
    document.querySelector('#role-info').innerHTML=`<div>${info}</div><div class="role-links">${deps.length?'使用：'+deps.map(jump).join(''):''}${link}</div>`;
  }
  function jump(n){return `<button type="button" data-jump="${esc(n.id)}">${esc(n.name)}</button>`;}
  const terms=document.querySelector('#terms');
  document.querySelector('#term-list').innerHTML=payload.layers.map(layer=>
    `<h3>${esc(layer.name)}</h3><dl>${nodes.filter(n=>n.layer===layer.id).map(n=>
      `<div><dt>${jump(n)}</dt><dd>${esc(n.description)}</dd></div>`).join('')}</dl>`).join('');
  terms.hidden=false;
  document.querySelector('#dag').addEventListener('click',e=>{
    const button=e.target.closest('[data-jump]');if(!button)return;
    const n=nodes.find(node=>node.id===button.dataset.jump);
    roleId=n.id;inspect=true;terms.open=false;
    render();
    const card=root.querySelector('.selected');
    card.focus({preventScroll:true});
    card.scrollIntoView({block:'nearest',inline:'center'});
  });
  root.onclick=e=>{
    const b=e.target.closest('[data-role]');if(!b)return;
    inspect=!inspect||roleId!==b.dataset.role;
    roleId=b.dataset.role;
    render();root.querySelector('.selected')?.focus({preventScroll:true});
  };
  document.querySelector('#goal-count').textContent=`${Object.keys(payload.groups).length} 个业务`;
  document.querySelector('#map-help').hidden=true;
  render();
}

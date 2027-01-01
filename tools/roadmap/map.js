'use strict';

let expanded='导航', expandAll=false, statusFilter='全部', incoming=[];
let plans=[];
const affected=id=>data.prompts.filter(p=>p.related?.includes(id));
function evolution(g,ps){
  const links=affected(g.id);
  return ps.slice(0,3).map(promptRow).join('')+
    (ps.length>3?btn('prompts',`全部演进 · ${ps.length}`,g.id,'link'):'')+
    (links.length?btn('impacts',`关联优化 · ${links.length}`,g.id,'link'):'');
}
function planRows(items){
  return items.map(p=>`<div class="localPlan"><b>开发中 · 仅本机</b> ${p.goal&&goal(p.goal)?jump(goal(p.goal)):esc(p.feature+' · '+p.title)}
    <div>${esc(p.text)}</div>${p.related.map(goal).filter(Boolean).map(jump).join('')}</div>`).join('');
}

// Only shown for existing pending records from earlier versions.
async function inbox(discard) {
  try {
    incoming=await api('inbox',discard?{discard}:undefined);
    pending=incoming.length;
    if(!pending){modal.close();render();return;}
    show('旧版待归档',incoming.map(item=>`<div class="received"><div><small>${esc(item.date)}</small><p class="summary">${esc(item.text)}</p></div>
      ${btn('review','归档',item.id,'quiet')}${btn('discard','删除',item.id,'danger')}</div>`).join(''));
    if($('#pending'))$('#pending').textContent=`待归档 ${pending}`;
  } catch(e){notify(e.message);}
}

function sourceView(g){
  const modules=g.modules.map(id=>btn('module',icon('box',14)+esc(mod(id).name),id,'chip')).join('');
  show(g.title+' · 源码',section('关联模块',modules,readonly?'':btn('editModule','新建模块','','link'))+
    section('关联文件',files(g).map(f=>btn('file',icon('file')+esc(f),f,'moduleLink')).join('')||none('可通过编辑开发项关联模块。')));
}

function handleMapAction(act,id) {
  switch(act){
    case 'inbox': inbox();break;
    case 'discard': if(confirm('删除本机待归档记录？'))inbox(id);break;
    case 'review': {
      const item=incoming.find(p=>p.id===id);
      const matches=data.goals.filter(g=>files(g).some(f=>item.codeFiles.includes(f)));
      editPrompt('',matches.length===1?matches[0].id:'',null,item);
      break;
    }
    case 'expand': {
      expandAll=false;
      expanded=expanded===id?'':id;
      const first=data.goals.find(g=>featureOf(g)===expanded);
      if(first)selected=first.id;
      renderFeatures();
      $('.opened')?.scrollIntoView({block:'nearest'});
      break;
    }
    case 'lane': {
      const {layers,nodes,edges}=architecture.layerGraph;
      const layer=layers.find(l=>l.id===id);
      const members=data.goals.filter(g=>goalLayer(g)?.id===id);
      const roles=nodes.filter(n=>n.layer===id);
      const links=edges.filter(e=>roles.some(n=>n.id===e.source||n.id===e.target));
      const name=key=>esc(nodes.find(n=>n.id===key).name);
      show(layer.name,`<p>${esc(layer.description)}</p>`+
        section(`开发项 · ${members.length}`,members.map(jump).join('')||none('暂无开发项'))+
        section('职责',roles.map(n=>`<p><b>${esc(n.name)}</b>　${esc(n.description)}</p>`).join(''))+
        section('跨层依赖',links.map(e=>`<p>${name(e.source)} → ${name(e.target)}</p>`).join('')));
      break;
    }
    case 'toggleAll': expandAll=!expandAll; if(!expandAll)expanded=''; renderFeatures(); break;
    case 'filterStatus': statusFilter=id; renderFeatures(); break;
    case 'sources': sourceView(goal(id));break;
    case 'impacts': show(goal(id).title+' · 关联优化',affected(id).map(p=>jump(goal(p.goal))+promptRow(p)).join(''));break;
    case 'promptsAll':
      show(`公开提示词 · ${data.prompts.length}`,data.prompts.map(p=>jump(goal(p.goal))+promptRow(p)).join('')||none('暂无公开提示词。'));
      break;
    case 'prompts': {
      const rows=records(id);
      if(readonly){
        show(goal(id).title+' · 公开提示词',section('已脱敏开发提示词',rows.map(promptRow).join('')||none('该开发项暂无公开提示词。')));
        break;
      }
      if(!rows.length)editPrompt('',id);
      else show(goal(id).title,section('提示词',rows.map(promptRow).join(''),btn('addPrompt','补录提示词',id,'link')));
      break;
    }
    case 'addItem': {
      const entry=featureCatalog.find(row=>row[0]===id);
      const modules=entry?.[2]||data.goals.find(g=>featureOf(g)===id)?.modules||[];
      editGoal('',{feature:id,modules:modules.filter(mod)});
      break;
    }
    case 'checkItem': editCheck(...JSON.parse(id));break;
    default:return false;
  }
  return true;
}

// A feature is a planning category. It can span multiple technical modules.
const featureCatalog=[
  ['导航','nav',['nav'],'视角对准、小地图寻路、信标接近与脱困'],
  ['OCR','ocr',['ocr'],'本地文字识别、引擎选择与双帧复核'],
  ['API 接入','agent',['agent'],'CLI、MCP 工具发现与参数校验'],
  ['活动包','packs',['packs','events','run'],'安装与分享、活动编排、执行与交接'],
  ['画面观察','frames',['frames','wait','vision'],'显存取帧、画面分析与条件等待'],
  ['副会话','session',['session','admin'],'通道连接、窗口识别与访问控制'],
  ['脚本交接','scripts',['scripts'],'交接本机任务，检查启动条件与结束状态'],
  ['运行监控','monitor',['monitor','tests'],'运行记录、故障诊断与修复'],
  ['桌面管理器','session',['desktop'],'管理器、桌宠与活动操作界面'],
  ['攻略与资料','box',['guides'],'攻略查询与本机资料管理'],
  ['开发路线图','graph',['roadmap'],'功能规划、DAG 依赖图与本机提示词归档'],
];
function featureOf(g){
  if(g.feature)return g.feature;
  const definition=featureCatalog.find(([, ,ids])=>ids.includes(g.id))||featureCatalog.find(([, ,ids])=>ids.includes(g.modules[0]));
  return definition?.[0]||g.title||'';
}
function featureNames(){
  return [...new Set([...featureCatalog.map(entry=>entry[0]),...data.goals.map(featureOf)])];
}
function reviewSection(g){
  const list=(g.reviews||[]).map((r,i)=>readonly
    ? `<div class="checkRow"><span class="checkState ${r.status==='已复核'?'passed':''}">${esc(r.status)}</span><span><b>${esc(r.title)}</b><small>${esc(r.note)}</small>${r.evidence?`<small>依据：${esc(r.evidence)}</small>`:''}</span></div>`
    : btn('checkItem',
      `<span class="checkState ${r.status==='已复核'?'passed':''}">${esc(r.status)}</span><span><b>${esc(r.title)}</b><small>${esc(r.note)}</small>${r.evidence?`<small>依据：${esc(r.evidence)}</small>`:''}</span>${icon('edit',14)}`,
      JSON.stringify([g.id,i]),'checkRow')).join('');
  if(readonly&&!list)return '';
  return section('复核清单',list,readonly?'':btn('checkItem',icon('plus',14)+' 添加复核',JSON.stringify([g.id,-1]),'link'));
}
function editCheck(id,index){
  const g=goal(id), item=g.reviews?.[index]||{};
  editor(`${featureOf(g)} · ${index<0?'添加复核':'编辑复核'}`,
    `<p>所属开发项：${esc(g.title)}</p>`+field('复核名称','title',item.title,'required maxlength="100"')+
    area('检查内容','note',item.note)+select('复核状态','status',['待复核','已复核','未通过'].map(x=>[x,x]),item.status)+
    area('复核依据和结果','evidence',item.evidence,'placeholder="记录环境、版本、检查方式与结论"'),
    'goals',id,f=>{
      const reviews=[...(g.reviews||[])];
      reviews[index<0?reviews.length:index]={...item,...Object.fromEntries(f)};
      return {...g,reviews};
    });
}
function featureBranch(g){
  const ps=records(g.id), list=readonly?[]:files(g), cs=related(list);
  return `<div class="featureBranch"><div class="branchHead">${badge(g.status)}<b>${esc(g.title)}</b>
    ${readonly?'':btn('editGoal',icon('edit',14)+' 编辑',g.id,'link')}${btn('goal',icon('graph',15),g.id,'square','在 DAG 图中查看')}</div>
    ${g.note?`<p>${esc(g.note)}</p>`:''}
    <div class="resources">${btn('prompts',icon('chat',15)+`提示词 ${ps.length}`,g.id)}
    ${readonly?'':btn('sources',icon('code',16)+`源码 ${list.length}`,g.id)+btn('all',icon('commit',16)+`相关提交 ${cs.length}`,g.id)}</div>
    ${evolution(g,ps)}${reviewSection(g)}
    ${g.evidence?`<p>验收依据：${esc(g.evidence)}</p>`:''}</div>`;
}
function matchStatusFilter(g){
  if(statusFilter==='全部')return true;
  if(statusFilter==='开发中'&&plans.some(p=>p.goal===g.id||p.related.includes(g.id)))return true;
  if(statusFilter==='待复核')return (g.reviews||[]).some(r=>r.status!=='已复核');
  return g.status===statusFilter;
}
function renderFeatures(){
  const names=featureNames();
  const filterChoices=readonly?['全部',...statuses.filter(s=>data.goals.some(g=>g.status===s))]:['全部','计划中','开发中','已实现','已验收','待复核'];
  const groups=names.map(name=>{
    const [,symbol,ids,description]=featureCatalog.find(row=>row[0]===name)||[name,'box',[],''];
    const gs=data.goals.filter(g=>featureOf(g)===name && matchStatusFilter(g));
    if(statusFilter!=='全部'&&!gs.length)return '';
    const extra=readonly?[]:ids.filter(id=>mod(id)&&!gs.some(g=>g.modules.includes(id)));
    const open=expandAll||expanded===name;
    const reviews=gs.flatMap(g=>g.reviews||[]).filter(r=>r.status!=='已复核').length;
    const count=gs.reduce((n,g)=>n+records(g.id).length,0);
    const impacts=data.prompts.filter(p=>gs.some(g=>p.related?.includes(g.id))).length;
    return `<article class="feature ${open?'opened':''}"><button class="featureHead" data-act="expand" data-id="${esc(name)}" aria-expanded="${open}">
      ${tile(symbol,21)}<span class="featureLabel"><b>${esc(name)}</b><small>${esc(description||gs[0]?.title)}</small></span>
      <span class="featureCounts">${gs.length} 开发项${count?`<span>${count} 条演进</span>`:''}${impacts?`<span>${impacts} 关联优化</span>`:''}${reviews?`<strong>${reviews} 待复核</strong>`:''}</span>${icon('next',16)}</button>
      ${open?`<div class="featureContent">${gs.map(featureBranch).join('')}
        <div class="moduleStrip">${extra.map(id=>btn('module',icon('code',14)+esc(mod(id).name),id,'chip')).join('')}
        ${readonly?'':btn('addItem',icon('plus',14)+' 新增开发项',name,'link')}</div></div>`:''}</article>`;
  }).filter(Boolean).join('');
  const roBanner=readonly?`<p class="roBanner">${icon('lock',15)}<span>选择开发项查看公开提示词。DAG 箭头表示前置能力，虚线表示提示词关联，不代表调用关系。</span></p>`:'';
  const filters=`<div class="filterBar">${filterChoices.map(s=>btn('filterStatus',s,s,statusFilter===s?'pill active':'pill')).join('')}${btn('toggleAll',expandAll?'收起全部':'展开全部','','quiet toggleBtn')}</div>`;
  $('main').innerHTML=`<div class="byFeature"><div class="mapTitle"><div><h1>开发路线图</h1><p>${names.length} 个功能 · ${data.goals.length} 个开发项 · ${data.prompts.length} 条提示词</p></div>
    ${readonly?'<span class="roPill">在线只读</span>':btn('editGoal',icon('plus')+' 新建开发项','','primary')}</div>
    ${roBanner}${planRows(plans)}${filters}
    ${pending&&!readonly?`<button id="pending" data-act="inbox" class="link">待归档 ${pending}</button>`:''}<div class="featureList">${groups||none('当前筛选条件下暂无开发项。')}</div></div>`;
}

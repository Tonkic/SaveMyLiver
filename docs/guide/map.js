// Public architecture snapshot only. No network request or local user state.
(() => {
  const byId = id => document.getElementById(id);
  const {modules, edges, contracts, flow, revision} = JSON.parse(byId('map-data').textContent);
  if (!modules?.length || !contracts?.length || !flow?.length || !Array.isArray(edges)) return;

  const node = (tag, text) => {
    const element = document.createElement(tag);
    element.textContent = text;
    return element;
  };
  const modulePicker = byId('module');
  const question = byId('contract');
  const previous = byId('previous');
  const trail = [];
  let current;

  function sourceLink(ref, title) {
    if (!ref) return node('span', `${title}未定位 `);
    const link = node('a', title);
    link.href = `https://github.com/Tonkic/SaveMyLiver/blob/${revision}/${ref.path}#L${ref.line}`;
    link.title = `${ref.path}:${ref.line}`;
    link.setAttribute('aria-label', `${title}，${link.title}`);
    return link;
  }

  function neighbors(list, matches, field) {
    list.replaceChildren();
    list.scrollTop = 0;
    if (!matches.length) list.textContent = '未扫描到直接引用';
    for (const edge of matches) {
      const name = edge[field];
      const row = node('div', '');
      row.className = 'edge';
      const button = node('button', name + (edge.reciprocal ? ' ↔' : ''));
      button.type = 'button';
      button.onclick = () => {
        selectModule(name);
        modulePicker.focus({preventScroll: true});
      };
      row.append(button, sourceLink(edge, `L${edge.line} ↗`));
      list.append(row);
    }
  }

  function selectModule(name, remember = true) {
    if (!modules.includes(name)) return;
    if (remember && current && current !== name) trail.push(current);
    current = modulePicker.value = name;
    previous.disabled = !trail.length;
    const incoming = edges.filter(edge => edge.target === name);
    const outgoing = edges.filter(edge => edge.source === name);
    neighbors(byId('incoming'), incoming, 'source');
    neighbors(byId('outgoing'), outgoing, 'target');
    byId('degree').textContent = `${name} · ${incoming.length} 处引用它，引用 ${outgoing.length} 个模块`;
  }

  function explain(id) {
    const rule = contracts.find(item => item.id === id);
    if (!rule) return;
    question.value = id;
    for (const button of byId('stages').children) {
      button.setAttribute('aria-pressed', String(button.dataset.id === id));
    }
    const detail = byId('decision');
    detail.replaceChildren();
    for (const [label, text] of [['依据', rule.inputs], ['判断', rule.rule], ['结果', rule.result], ['停止', rule.stop]]) {
      const row = node('p', '');
      row.append(node('b', label), text);
      if (label === '停止') row.className = 'stop';
      detail.append(row);
    }
    detail.append(sourceLink(rule.implementation, `实现 · ${rule.id} ↗`), sourceLink(rule.test, '回归测试 ↗'));
    trail.length = 0;
    selectModule(rule.module, false);
  }

  for (const name of modules) modulePicker.add(new Option(name, name));
  for (const rule of contracts) question.add(new Option(rule.title, rule.id));
  flow.forEach((step, index) => {
    const button = node('button', step.label);
    button.type = 'button';
    button.prepend(node('span', String(index + 1).padStart(2, '0')));
    button.dataset.id = step.contract;
    button.title = step.detail;
    button.onclick = () => explain(step.contract);
    byId('stages').append(button);
  });
  modulePicker.onchange = () => selectModule(modulePicker.value);
  previous.onclick = () => selectModule(trail.pop(), false);
  question.onchange = () => explain(question.value);
  byId('map-count').textContent = `路线图快照 ${revision.slice(0, 7)} · ${modules.length} 个模块 · ${edges.length} 条引用 · ${contracts.length} 条规则。点步骤查看判断与停止条件。`;
  explain(flow[0].contract);
  byId('map-help').hidden = true;
  byId('explorer').hidden = false;
})();

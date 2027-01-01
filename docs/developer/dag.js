'use strict';

// DDD sets the horizontal lanes. Only planning prerequisites set the columns.
function layeredDag(goals, graph, {selected, related = [], metadata} = {}) {
  const width = 184, height = 56, dx = 236, dy = 68, rail = 142;
  const positions = new Map(), depth = new Map(), order = [];
  const pending = new Set(goals);
  while (pending.size) {
    const ready = [...pending].filter(g => g.deps.every(id => depth.has(id)));
    if (!ready.length) throw Error('开发项前置关系无效');
    for (const g of ready) {
      depth.set(g.id, order.length);
      pending.delete(g);
    }
    order.push(ready);
  }
  const upstream = new Set([selected]), downstream = new Set([selected]);
  for (const group of [...order].reverse()) {
    for (const g of group) if (upstream.has(g.id)) g.deps.forEach(id => upstream.add(id));
  }
  for (const group of order) {
    for (const g of group) if (g.deps.some(id => downstream.has(id))) downstream.add(g.id);
  }

  const layers = [...graph.layers, {id:'unassigned', name:'待归层', description:'尚未指定主要职责'}];
  const byLayer = new Map(layers.map(l => [l.id, []]));
  for (const g of goals) (byLayer.get(graph.placements[g.id]) || byLayer.get('unassigned')).push(g);
  const required = new Set(goals.flatMap(g => g.deps));
  const columns = Math.max(1, order.length);
  const totalWidth = rail + (columns - 1) * dx + width + 16;
  let top = 12;
  const lanes = [], cards = [], wires = [];
  for (const layer of layers) {
    const members = byLayer.get(layer.id);
    if (!members.length && layer.id === 'unassigned') continue;
    const cells = Array.from({length:columns}, () => []), independent = [];
    for (const g of members) {
      if (!g.deps.length && !required.has(g.id)) independent.push(g);
      else cells[depth.get(g.id)].push(g);
    }
    // Free-standing goals have no rank constraint; don't stack them all in column 1.
    for (const g of independent) cells.reduce((a,b) => a.length <= b.length ? a : b).push(g);
    const laneHeight = Math.max(1, ...cells.map(c => c.length)) * dy + 14;
    lanes.push(`<div class="dag-lane" data-layer="${layer.id}" style="top:${top}px;height:${laneHeight}px">
      <div title="${esc(layer.description)}"><strong>${esc(layer.name)}</strong><span>${members.length} 个开发项</span></div></div>`);
    cells.forEach((cell, col) => cell.forEach((g, row) => {
      const x = rail + col * dx, y = top + (laneHeight - cell.length * dy) / 2 + row * dy + 6;
      positions.set(g.id, {x,y});
      const attrs = `class="dag-card ${metadata?'node brief':'goal'} ${g.id===selected?'selected':''} ${g.status==='计划中'?'planned':''}" data-layer="${layer.id}" data-id="${esc(g.id)}" title="${esc(layer.name)} · ${esc(g.title)}" style="left:${x}px;top:${y}px;width:${width}px;height:${height}px"`;
      const body = `<b>${esc(g.title)}</b>${metadata ? metadata(g) : `<small>${esc(g.status)} · ${esc(layer.name)}</small>`}`;
      cards.push(metadata ? `<button type="button" data-act="goal" ${attrs}>${body}</button>` :
        `<a href="https://tonkic.github.io/SaveMyLiver/roadmap/?goal=${encodeURIComponent(g.id)}" ${attrs}>${body}</a>`);
    }));
    top += laneHeight + 10;
  }

  for (const g of goals) for (const id of g.deps) {
    const a = positions.get(id), b = positions.get(g.id);
    const x = a.x + width, y = a.y + height / 2, end = b.y + height / 2;
    const hot = upstream.has(g.id) || downstream.has(id);
    const d = b.x - x > dx ? `M${x} ${y}h22 V5 H${b.x-22} V${end} H${b.x}` :
      `M${x} ${y}C${x+32} ${y} ${b.x-32} ${end} ${b.x} ${end}`;
    wires.push(`<g class="${hot?'hot':''}" data-from="${esc(id)}" data-to="${esc(g.id)}"><path d="${d}"/><path class="arrow" d="M${b.x-7} ${end-4}l7 4-7 4Z"/></g>`);
  }
  for (const id of related) {
    const a = positions.get(selected), b = positions.get(id);
    if (!a || !b) continue;
    const start = a.x-11, end = b.x-11;
    wires.push(`<g class="impact"><title>提示词关联，不是前置关系</title><path d="M${a.x} ${a.y+16} H${start} V5 H${end} V${b.y+16} H${b.x}"/></g>`);
  }
  const html = `<div class="layered-dag" style="width:${totalWidth}px;height:${top}px">${lanes.join('')}
    <svg class="wires" width="${totalWidth}" height="${top}" aria-label="开发项前置关系">${wires.join('')}</svg>${cards.join('')}</div>`;
  return {width:totalWidth, height:top, pos:positions, html};
}

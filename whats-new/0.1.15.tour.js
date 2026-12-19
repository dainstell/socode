// SOCode 0.1.15's feature tour: one draw function per step of `tour.steps`
// in 0.1.15.md. Each returns the shapes of an 800×450 stage `t` seconds after
// the step opened. Images are served from updates.socode.dev/tour/0.1.15/
// (whats-new/README.md, "Feature tour").

// Each image's size in pixels (drawn at half, as they are 2x captures).
const IMAGES = {
  '1-settings': [1632, 368], '1-trackers': [464, 280],
  '2-chat': [1504, 390], '2-answer': [1200, 590],
  '3-menu-files': [1280, 487], '3-menu-notes': [1280, 487], '3-menu-sprint': [1280, 487],
  '3-composer': [1280, 188], '3-composer-mention': [1280, 188],
  '4-performance': [1660, 450], '5-access': [740, 100], '5-dialog': [1120, 623],
};

const clamp = x => Math.max(0, Math.min(1, x));
// How far `t` is between `a` and `b`, 0–1.
const seg = (t, a, b) => clamp((t - a) / (b - a));
const ease = x => 1 - Math.pow(1 - x, 3);

// An image placed at x, y, w wide; `box` maps a rectangle of the image's
// pixels onto the stage as [x, y, w, h].
const place = (name, x, y, w) => {
  const [pw, ph] = IMAGES[name];
  const s = w / pw;
  return {name, x, y, w, h: ph * s,
    box: (x1, y1, x2, y2) => [x + x1 * s, y + y1 * s, (x2 - x1) * s, (y2 - y1) * s]};
};
// The image `layer`, rising into place as `x` goes 0 → 1.
const show = (layer, x, o = {}) => x <= 0 ? [] : [
  visual.image(layer.name, layer.x, layer.y + (o.rise ?? 10) * (1 - ease(x)), layer.w, layer.h,
    {opacity: ease(x), radius: o.radius ?? 10, frame: o.frame ?? true}),
];
const image = (layer, opacity, radius = 10) => opacity <= 0 ? [] : [
  visual.image(layer.name, layer.x, layer.y, layer.w, layer.h, {opacity, radius, frame: true}),
];
// A highlight ring around a box.
const ring = ([x, y, w, h], x01) => x01 <= 0 ? [] : [
  visual.rect(x - 4, y - 4, w + 8, h + 8, {color: 'accent', opacity: .14 * x01, radius: 10}),
  visual.rect(x - 4, y - 4, w + 8, h + 8, {color: 'accent', stroke: 2, opacity: x01, radius: 10}),
];
// A ring that grows and fades from (cx, cy), starting at `start`.
const pulse = (cx, cy, t, start) => {
  const p = seg(t, start, start + .7);
  return p <= 0 || p >= 1 ? [] :
    [visual.circle(cx, cy, 6 + 26 * ease(p), {color: 'accent', stroke: 2, opacity: 1 - p})];
};
// A short note on a pill.
const callout = (x, y, text, x01, o = {}) => x01 <= 0 ? [] : [
  visual.label(x, y + 6 * (1 - x01), text, {background: 'accent', color: 'surface', size: 12,
    weight: 'semibold', opacity: x01, ...o}),
];

const STEPS = [
  // 1. The Sprint board on Linear, GitHub Projects and Jira.
  t => {
    const settings = place('1-settings', 40, 46, 720);
    const [dx, dy, dw, dh] = settings.box(1380, 26, 1602, 68);
    const menu = {name: '1-trackers', x: dx + dw - 232, y: dy + dh + 8, w: 232, h: 140};
    const names = ['monday.com', 'Linear', 'GitHub Projects', 'Jira'];
    const row = Math.min(3, Math.floor(seg(t, 1.9, 4.3) * 4));
    const menuOn = seg(t, 1.4, 1.7) * (1 - seg(t, 4.6, 4.9));
    const out = [...show(settings, seg(t, 0, .6))];
    out.push(...ring([dx, dy, dw, dh], seg(t, .9, 1.2) * (1 - seg(t, 4.6, 4.9))));
    out.push(...pulse(dx + dw / 2, dy + dh / 2, t, 1.2));
    if (menuOn > 0) {
      out.push(...show(menu, menuOn, {rise: -6, radius: 8}));
      if (t > 1.9) out.push(visual.rect(menu.x + 6, menu.y + 6 + 32 * row, 220, 32,
        {color: 'accent', stroke: 1.5, radius: 6, opacity: menuOn}));
    }
    // The trackers, ticked off as the highlight passes them.
    names.forEach((name, i) => {
      const on = seg(t, 1.9 + i * .6, 2.2 + i * .6);
      out.push(visual.label([168, 316, 420, 586][i], 262, (on > 0 ? '✓  ' : '') + name,
        {background: on > 0 ? 'accent' : 'faint', color: on > 0 ? 'surface' : 'muted', size: 13,
         weight: 'semibold', opacity: .35 + .65 * on}));
    });
    // Each tracker keeps its own board.
    const project = settings.box(1340, 148, 1602, 191);
    out.push(...ring(project, seg(t, 4.9, 5.2)));
    out.push(...callout(project[0] + project[2] + 4, project[1] + project[3] + 14,
      'Each tracker keeps its own board', seg(t, 5.0, 5.3), {align: 'right'}));
    // Sprint mode, per project: two projects' mode bars.
    const bar = seg(t, 5.6, 6.1);
    if (bar > 0) {
      [['web-app', true], ['docs-site', false]].forEach(([project, sprint], i) => {
        const y = 330 + i * 46;
        out.push(visual.label(60, y + 7, project, {color: 'muted', size: 12, opacity: bar}));
        ['Code', 'Browser', ...(sprint ? ['Sprint'] : [])].forEach((mode, j) => {
          const hot = mode === 'Sprint';
          out.push(visual.rect(160 + j * 86, y, 78, 28,
            {color: hot ? 'accent' : 'faint', opacity: bar * (hot ? .9 : 1), radius: 7}));
          out.push(visual.label(160 + j * 86 + 39, y + 7, mode, {align: 'center', size: 12,
            weight: 'semibold', color: hot ? 'surface' : 'ink', opacity: bar}));
        });
      });
      out.push(...callout(440, 350, 'Sprint shows where a board is bound', seg(t, 6.2, 6.5)));
    }
    return out;
  },

  // 2. Agents read and change the sprint through socode_sprint.
  t => {
    const chat = place('2-chat', 60, 14, 680);
    const answer = place('2-answer', 60, 206, 470);
    const out = [...show(chat, seg(t, 0, .6))];
    const board = chat.box(112, 272, 530, 312);
    const cards = chat.box(112, 320, 526, 360);
    out.push(...ring(board, seg(t, .9, 1.2) * (1 - seg(t, 2.0, 2.2))));
    out.push(...callout(board[0] + board[2] + 16, board[1] + 3, 'The board, its fields and sprints',
      seg(t, 1.0, 1.3) * (1 - seg(t, 2.0, 2.2))));
    out.push(...ring(cards, seg(t, 2.1, 2.4) * (1 - seg(t, 3.2, 3.4))));
    out.push(...callout(cards[0] + cards[2] + 16, cards[1] + 3, "The open sprint's cards",
      seg(t, 2.2, 2.5) * (1 - seg(t, 3.2, 3.4))));
    out.push(...show(answer, seg(t, 3.3, 4.0), {rise: 24}));
    // Reads are free; each write asks.
    out.push(visual.label(562, 214, 'Agents can also',
      {color: 'muted', size: 12, weight: 'semibold', opacity: seg(t, 4.4, 4.7)}));
    ['create cards', 'update any field', 'move cards', 'comment', 'delete cards'].forEach((w, i) => {
      const on = seg(t, 4.6 + i * .25, 4.9 + i * .25);
      if (on > 0) out.push(visual.label(562, 244 + i * 30 + 6 * (1 - on), w,
        {background: 'faint', color: 'ink', size: 12, weight: 'semibold', opacity: on}));
    });
    out.push(...callout(562, 404, 'You approve each one', seg(t, 6.0, 6.3), {background: 'warning'}));
    return out;
  },

  // 3. The @ menu's Files, Notes and Sprint tabs.
  t => {
    const composer = place('3-composer', 80, 344, 640);
    const mention = place('3-composer-mention', 80, 344, 640);
    const files = place('3-menu-files', 80, 92, 640);
    const notes = place('3-menu-notes', 80, 92, 640);
    const sprint = place('3-menu-sprint', 80, 92, 640);
    const swap = seg(t, 5.0, 5.3);
    const out = [];
    if (swap < 1) out.push(...show(composer, seg(t, 0, .5)).map(s => ({...s, opacity: s.opacity * (1 - swap)})));
    out.push(...image(mention, swap));
    // The menu, one tab after the other.
    const open = seg(t, .6, 1.0) * (1 - swap);
    const toNotes = seg(t, 2.2, 2.45), toSprint = seg(t, 3.4, 3.65);
    if (open > 0) {
      out.push(...show(files, open, {rise: 8}));
      out.push(...image(notes, open * toNotes * (1 - toSprint)));
      out.push(...image(sprint, open * toSprint));
      const tabs = [files.box(24, 16, 164, 60), files.box(172, 16, 305, 60), files.box(313, 16, 446, 60)];
      const which = toSprint > .5 ? 2 : toNotes > .5 ? 1 : 0;
      if (t > 1.2) out.push(...ring(tabs[which], open * seg(t, 1.2, 1.5)));
      const [tx, ty, tw, th] = tabs[which];
      out.push(...pulse(tx + tw / 2, ty + th / 2, t, [1.3, 2.3, 3.5][which]));
      out.push(...ring(sprint.box(16, 83, 1264, 165), open * seg(t, 4.1, 4.4)));
    }
    // What goes with the message.
    const card = seg(t, 5.4, 5.8);
    if (card > 0) {
      const y = 120 + 10 * (1 - ease(card));
      out.push(visual.rect(80, y, 640, 168, {color: 'surface', radius: 12, opacity: card}));
      out.push(visual.rect(80, y, 640, 168, {color: 'faint', stroke: 1, radius: 12, opacity: card}));
      out.push(visual.label(104, y + 20, 'SENT WITH THE MESSAGE',
        {color: 'muted', size: 10.5, weight: 'semibold', opacity: card}));
      [['Fix sign-in redirect', 'ink', 16, 'semibold', 'title'],
       ['ENG-12  ·  In progress', 'ink', 13, 'regular', 'status'],
       ['Ada Park', 'ink', 13, 'regular', 'people'],
       ['linear.app/acme/issue/ENG-12', 'accent', 13, 'regular', 'link']].forEach(([text, color, size, weight, kind], i) => {
        const on = seg(t, 5.7 + i * .25, 6.0 + i * .25);
        const row = y + 46 + i * 28 + (i ? 4 : 0);
        out.push(visual.label(104 + 8 * (1 - on), row, text, {color, size, weight, opacity: on}));
        out.push(visual.label(696, row + 4, kind, {align: 'right', color: 'muted', size: 11, opacity: on}));
      });
    }
    return out;
  },

  // 4. Settings → Performance keeps agents ready.
  t => {
    const perf = place('4-performance', 20, 16, 760);
    const out = [...show(perf, seg(t, 0, .6))];
    const keep = perf.box(1362, 120, 1616, 163);
    const stop = perf.box(1362, 309, 1616, 352);
    out.push(...ring(keep, seg(t, .9, 1.2) * (1 - seg(t, 2.3, 2.5))));
    out.push(...callout(keep[0] + keep[2] + 4, keep[1] + keep[3] + 16, 'Up to 20 agents',
      seg(t, 1.0, 1.3) * (1 - seg(t, 2.3, 2.5)), {align: 'right'}));
    out.push(...ring(stop, seg(t, 2.5, 2.8) * (1 - seg(t, 3.9, 4.1))));
    out.push(...callout(stop[0] + stop[2] + 4, stop[1] + stop[3] + 16, '15 minutes to 24 hours, or never',
      seg(t, 2.6, 2.9) * (1 - seg(t, 3.9, 4.1)), {align: 'right'}));
    // A follow-up after a break: before and now.
    const on = seg(t, 4.0, 4.4);
    if (on > 0) {
      const x0 = 140, y0 = 268;
      out.push(visual.label(40, y0 + 8, 'Before', {color: 'muted', size: 12, weight: 'semibold', opacity: on}));
      out.push(visual.label(40, y0 + 68, 'Now', {color: 'muted', size: 12, weight: 'semibold', opacity: on}));
      const parts = [['Start the agent', 150], ['Connect MCP servers', 180], ['Load the conversation', 170], ['Reply', 90]];
      let x = x0, start = 4.4;
      parts.forEach(([name, w], i) => {
        const grow = seg(t, start, start + .6);
        const last = i === parts.length - 1;
        if (grow > 0) {
          out.push(visual.rect(x, y0, Math.max(2, (w - 4) * grow), 30,
            {color: last ? 'positive' : 'faint', radius: 6, opacity: on}));
          if (grow > .6) out.push(visual.label(x + 10, y0 + 8, name, {size: 12,
            color: last ? 'surface' : 'ink', weight: last ? 'semibold' : 'regular', opacity: on * seg(grow, .6, 1)}));
        }
        x += w; start += .6;
      });
      const now = seg(t, 4.4, 5.0);
      out.push(visual.rect(x0, y0 + 60, Math.max(2, 86 * now), 30, {color: 'positive', radius: 6, opacity: on}));
      if (now > .6) out.push(visual.label(x0 + 10, y0 + 68, 'Reply',
        {size: 12, color: 'surface', weight: 'semibold', opacity: on}));
      out.push(...callout(x0 + 100, y0 + 69, 'Answers at once', seg(t, 5.1, 5.4), {background: 'positive'}));
      out.push(...callout(x0, y0 + 124, 'Model, effort, Fast and plan mode switch without a restart',
        seg(t, 6.9, 7.2), {background: 'faint', color: 'ink'}));
    }
    return out;
  },

  // 5. Every database write asks first.
  t => {
    const access = place('5-access', 140, 20, 520);
    const dialog = place('5-dialog', 140, 140, 520);
    const out = [...show(access, seg(t, 0, .5))];
    const ask = access.box(193, 45, 440, 86);
    const never = access.box(452, 45, 715, 86);
    out.push(...ring(ask, seg(t, .8, 1.1) * (1 - seg(t, 2.0, 2.2))));
    out.push(...callout(ask[0] - 30, ask[1] + ask[3] + 12, 'Asks before every write',
      seg(t, .9, 1.2) * (1 - seg(t, 2.0, 2.2))));
    out.push(...ring(never, seg(t, 2.1, 2.4) * (1 - seg(t, 3.0, 3.2))));
    out.push(...callout(never[0] + 10, never[1] + never[3] + 12, 'Only if you pick it',
      seg(t, 2.2, 2.5) * (1 - seg(t, 3.0, 3.2)), {background: 'faint', color: 'ink'}));
    out.push(...show(dialog, seg(t, 3.1, 3.7), {rise: 30, radius: 14}));
    const code = dialog.box(44, 268, 1076, 486);
    out.push(...ring(code, seg(t, 4.2, 4.5) * (1 - seg(t, 5.4, 5.6))));
    out.push(...callout(code[0] + code[2] - 196, code[1] - 12, 'The exact statement',
      seg(t, 4.3, 4.6) * (1 - seg(t, 5.4, 5.6))));
    const run = dialog.box(833, 523, 1076, 586);
    const dont = dialog.box(669, 523, 785, 586);
    out.push(...ring(dont, seg(t, 5.6, 5.9)));
    out.push(...ring(run, seg(t, 5.6, 5.9)));
    out.push(...pulse(run[0] + run[2] / 2, run[1] + run[3] / 2, t, 6.0));
    out.push(...callout(dialog.x + dialog.w - 16, dialog.y + 18, 'Even with full access',
      seg(t, 6.3, 6.6), {background: 'warning', align: 'right'}));
    return out;
  },
];

return (t, step) => visual.canvas(STEPS[step](t), {width: 800, height: 450});

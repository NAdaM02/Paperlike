
const plReplySel = [
  '[data-message-author-role="assistant"]', 'article[data-turn="assistant"]', '.agent-turn',
  '.font-claude-response', '.font-claude-message', '[data-testid="assistant-message"]',
  'model-response message-content', 'message-content', '.model-response-text', 'model-response',
  // ChatGPT (2026): each message block starts with a screen-reader heading carrying its role.
  ':is(h1,h2,h3,h4,h5,h6)[data-conversation-role]:not([data-conversation-role="user"])',
];
const plReplyCounts = () => plReplySel.map((s) => document.querySelectorAll(s).length);
// A matched role heading stands for the block it heads; the heading itself is sr-only.
const plReplyEl = (el) => (el && /^H[1-6]$/.test(el.tagName) && el.hasAttribute('data-conversation-role') ? el.parentElement : el);
// Newest conversation turn, and an error banner in it (e.g. ChatGPT's "cloudflare_challenge" + Retry).
const plLastTurn = () => { const t = document.querySelectorAll('[data-turn-key], [data-talvt-turn-state], article[data-turn]'); return t.length ? t[t.length - 1] : null; };
const plTurnBusy = () => { const t = plLastTurn(); const st = t && (t.getAttribute('data-talvt-turn-state') || (t.querySelector('[data-talvt-turn-state]') || {getAttribute: () => null}).getAttribute('data-talvt-turn-state')); return !!st && !/^(complete|done|error|failed)$/i.test(st); };
// The model's visible reasoning for the newest question: Claude's turn status (2026: its
// line is the current step, a toggle opens the full thoughts), Gemini's thoughts panel,
// ChatGPT's thinking blocks. Only blocks after the last user message count.
const plThinkSel = [
  '[data-cds="TurnStatus"]',
  'model-thoughts', '[data-test-id*="thought" i]', '[data-testid*="thinking" i]', '[data-testid*="reasoning" i]',
  '[class*="thinking-block" i]', '[class*="thoughts" i]', '[class*="reasoning" i]', '[aria-label*="thinking" i]',
];
const plUserSel = '[data-message-author-role="user"], [data-testid="user-message"], user-query, [data-conversation-role="user"]';
const plThinkEl = () => {
  const users = document.querySelectorAll(plUserSel);
  const lastUser = users.length ? users[users.length - 1] : null;
  const after = (el) => !lastUser || !!(lastUser.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING);
  for (const s of plThinkSel) {
    let found;
    try { found = [...document.querySelectorAll(s)]; } catch (e) { continue; }
    const el = found.filter((x) => after(x) && !x.closest('nav, aside, header, form, [contenteditable="true"]')).pop();
    if (el && (el.innerText || '').trim()) return el;
  }
  return null;
};
// Sites keep the thoughts folded. Only the background views call this, so opening them
// changes nothing the user sees.
const plOpenThinking = () => {
  const el = plThinkEl();
  if (!el) return;
  for (const b of el.querySelectorAll('button[aria-expanded="false"]')) b.click();
};
const plThinking = () => {
  const el = plThinkEl();
  if (!el) return null;
  const seen = new Set();
  const lines = (el.innerText || '').split('\n').map((l) => l.trim())
    .filter((l) => l && !/^(show|hide) (thinking|reasoning|more|less)$/i.test(l) && !/^(thinking|reasoning|thoughts?)[.…]*$/i.test(l) && !/^thought for\b/i.test(l))
    // Claude's step timer ("6s") and its screen-reader "running"/repeat of the step line.
    .filter((l) => !/^\d+(\.\d+)?\s*(s|sec|secs|m|min)$/i.test(l) && !/^running$/i.test(l))
    .filter((l) => !seen.has(l) && seen.add(l));
  const t = lines.join('\n');
  return t ? t.slice(-20000) : null;
};
const plPageError = () => {
  const t = plLastTurn();
  const scope = t || document.querySelector('main') || document.body;
  const a = [...scope.querySelectorAll('[role="alert"]')].filter((x) => owShown(x)).pop();
  if (!a) return null;
  const txt = (a.innerText || '').split('\n').map((l) => l.trim()).filter((l) => l && !/^(retry|try again|újra|újrapróbálkozás)$/i.test(l)).join(' ');
  return txt ? txt.slice(0, 200) : null;
};
// A notice that the account is out of messages ("You hit your 5-hour message limit. It resets at
// 10:30 PM…"): a banner or alert outside the replies and the user's own messages. Its text, or null.
const plLimitRe = /(you(?:'|’)?(?:ve|re| have| are)? ?(?:hit|reached|exceeded|out of|run out of)|(?:hit|reached|exceeded) your|elérted)[^.\n]{0,35}(limit|cap|quota|korlát|messages)|(?:message|usage|rate|daily|hourly|5-hour|weekly) limit (?:reached|exceeded|hit)|limit (?:resets|will reset|reset)|(?:resets|come back|try again)(?: again)? (?:at|after|in|tomorrow)\b[^.\n]{0,40}\d|out of (?:free )?(?:messages|prompts|uses)/i;
const plLimitNotice = () => {
  const skip = [...document.querySelectorAll(plReplySel.join(','))];
  const users = [...document.querySelectorAll(plUserSel)];
  const cands = document.querySelectorAll('[role="alert"], [role="status"], [role="dialog"], [class*="banner" i], [class*="toast" i], [class*="limit" i], [data-testid*="limit" i], [data-testid*="banner" i], form *');
  let best = null;
  for (const el of cands) {
    if (el.children.length > 6) continue;
    const raw = el.textContent || '';
    if (raw.length < 20 || raw.length > 600 || !plLimitRe.test(raw)) continue;
    if (!owShown(el)) continue;
    const t = (el.innerText || '').replace(/\s+/g, ' ').trim();
    if (t.length < 20 || t.length > 320 || !plLimitRe.test(t)) continue;
    if (skip.some((r) => r.contains(el) || el.contains(r)) || users.some((u) => u.contains(el) || el.contains(u))) continue;
    if (!best || t.length < best.length) best = t;
  }
  return best;
};
const owShown = (b) => { const r = b.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
const owButton = (cls, re) => [...document.querySelectorAll(`button.${cls}, button[aria-label]`)].find((b) =>
  owShown(b) && (b.classList.contains(cls) || re.test((b.getAttribute('aria-label') || '').trim())));
const owStopButton = () => {
  const labeled = [...document.querySelectorAll('button, [role="button"]')].find((b) => {
    if (!owShown(b)) return false;
    const s = ((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('data-testid') || '') + ' ' + (b.className || '')).toLowerCase();
    return /\bstop\b/.test(s) || s.includes('interrupt') || s.includes('leállítás');
  });
  return labeled || owButton('stop', /^(stop\b|interrupt\b|válasz leállítása|leállítás)/i);
};
const owSendButton = () => {
  const b = owButton('send-button', /^(send( message)?|üzenet küldése|küldés)$/i);
  return b && !b.classList.contains('stop') && b !== owStopButton() ? b : null;
};
const owStopVisible = () => !!owStopButton();
const owTex = (el) => {
  const a = el.querySelector('annotation[encoding="application/x-tex"]');
  const t = a ? a.textContent : el.getAttribute('data-math');
  return t == null ? null : t.trim();
};
// Claude marks its thinking summary (and other page chrome) as data-find-omitted.
const owSkip = 'button, svg, style, script, .sr-only, [data-find-omitted], time, [datetime]';
const owBlockTags = /^(P|UL|OL|H[1-6]|PRE|TABLE|BLOCKQUOTE|HR|DIV|SECTION|ARTICLE)$/;
// Chat UI footers that ride along with the reply node (Claude / ChatGPT / Gemini).
const owChromeLine = /^(just now|edited|copied|regenerate|retry|good response|bad response|share|copy|claude (said|response)|chatgpt said|gemini said|\d+\s*(sec|secs|second|seconds|min|mins|minute|minutes|hr|hrs|hour|hours|d|day|days)\s*ago|responding|thinking|(?:\S+\s+){0,3}is (?:responding|thinking|typing|writing))[.…]*$/i;
const owMd = (root) => {
  const inline = (n) => {
    if (n.nodeType === 3) return n.textContent;
    if (n.nodeType !== 1) return '';
    const el = n;
    if (el.matches('.katex-display, .math-block')) { const t = owTex(el); if (t != null) return `\n$$${t}$$\n`; }
    if (el.matches('.katex, .math-inline, [data-math]')) { const t = owTex(el); if (t != null) return `$${t}$`; }
    if (el.matches(owSkip)) return '';
    const kids = [...el.childNodes].map(inline).join('');
    switch (el.tagName) {
      case 'STRONG': case 'B': return kids.trim() ? `**${kids}**` : kids;
      case 'EM': case 'I': return kids.trim() ? `*${kids}*` : kids;
      case 'CODE': return el.closest('pre') ? kids : '`' + kids + '`';
      case 'BR': return '\n';
      default: return kids;
    }
  };
  const hasBlocks = (el) => [...el.children].some((c) => owBlockTags.test(c.tagName) || c.tagName.includes('-'));
  const out = [];
  const list = (el, depth) => {
    const lines = [];
    let i = 1;
    for (const li of el.children) {
      if (li.tagName !== 'LI') continue;
      const clone = li.cloneNode(true);
      clone.querySelectorAll('ul, ol').forEach((x) => x.remove());
      const mark = el.tagName === 'OL' ? `${i++}. ` : '- ';
      lines.push('  '.repeat(depth) + mark + inline(clone).replace(/\s+/g, ' ').trim());
      for (const sub of li.querySelectorAll(':scope > ul, :scope > ol')) lines.push(list(sub, depth + 1));
    }
    return lines.join('\n');
  };
  const block = (el) => {
    for (const n of el.childNodes) {
      if (n.nodeType === 3) { if (n.textContent.trim()) out.push(n.textContent.trim()); continue; }
      if (n.nodeType !== 1) continue;
      const t = n.tagName;
      if (n.matches(owSkip)) continue;
      if (/^H[1-6]$/.test(t)) out.push('#'.repeat(Math.min(+t[1], 4)) + ' ' + inline(n).trim());
      else if (t === 'P') out.push(inline(n).trim());
      else if (t === 'UL' || t === 'OL') out.push(list(n, 0));
      else if (t === 'PRE') out.push('```\n' + n.innerText.replace(/\n$/, '') + '\n```');
      else if (t === 'HR') out.push('---');
      else if (t === 'BLOCKQUOTE') out.push(inline(n).trim().split('\n').map((l) => '> ' + l).join('\n'));
      else if (t === 'TABLE') out.push([...n.querySelectorAll('tr')].map((r) => [...r.children].map((c) => inline(c).trim()).join(' | ')).join('\n'));
      else if (n.matches('.katex-display, .math-block')) out.push(inline(n).trim());
      else if (hasBlocks(n)) block(n);
      else { const s = inline(n).trim(); if (s) out.push(s); }
    }
  };
  block(root);
  return out.filter(Boolean).filter((line) => !owChromeLine.test(line.trim())).join('\n\n')
    .replace(/\n*(Just now|Edited|\d+\s*(sec|secs|second|seconds|min|mins|minute|minutes|hr|hrs|hour|hours)\s*ago)\s*$/i, '')
    .trim();
};

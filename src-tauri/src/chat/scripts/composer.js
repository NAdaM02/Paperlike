
const owBox = () => {
  const selectors = [
    '#prompt-textarea',
    'div#prompt-textarea[contenteditable="true"]',
    'textarea#prompt-textarea',
    'div.ProseMirror[contenteditable="true"]',
    'rich-textarea [contenteditable="true"]',
    '.ql-editor[contenteditable="true"]',
    '[contenteditable="true"][role="textbox"]',
    'textarea',
  ];
  for (const s of selectors) {
    for (const el of document.querySelectorAll(s)) {
      const r = el.getBoundingClientRect();
      if (r.width > 60 && r.height > 8) return el;
    }
  }
  return null;
};
const owWalk = (node, fn) => {
  if (!node) return;
  if (node.nodeType === 11) { for (const c of node.childNodes) owWalk(c, fn); return; }
  if (node.nodeType === 3) { fn(node, null); return; }
  if (node.nodeType !== 1) return;
  fn(node, node);
  if (node.shadowRoot) owWalk(node.shadowRoot, fn);
  for (const c of node.childNodes) owWalk(c, fn);
};
const owBlob = () => {
  let t = "";
  owWalk(document.body, (node, el) => {
    if (!el) { t += node.textContent || ""; return; }
    t += "\n" + [el.getAttribute("title"), el.getAttribute("aria-label"), el.getAttribute("alt"), el.getAttribute("data-name"), el.getAttribute("aria-description")].filter(Boolean).join("\n");
  });
  return t.toLowerCase();
};
const owHits = (blob, mark) => {
  const needle = String(mark || "").toLowerCase().trim();
  const key = needle.length > 18 ? needle.slice(0, 18) : needle;
  if (key.length < 3) return 0;
  let n = 0, i = 0;
  while ((i = blob.indexOf(key, i)) >= 0) { n++; i += Math.max(1, key.length); }
  return n;
};
const owCount = (marks) => { const blob = owBlob(); return marks.map((m) => owHits(blob, m)); };
const owChip = (el) => {
  const tag = (el.tagName || "").toLowerCase();
  const cls = typeof el.className === "string" ? el.className.toLowerCase() : "";
  if (tag === "img") {
    // Image uploads show a local preview first (blob: or data: URL) on every chat site.
    const src = el.getAttribute("src") || "";
    return src.startsWith("blob:") || src.startsWith("data:image");
  }
  return tag.includes("file-preview") || tag.includes("uploader-file") || /file-preview|file-chip|attachment-chip|uploaded-file|upload-preview/.test(cls);
};
const owChips = () => { let n = 0; owWalk(document.body, (_n, el) => { if (el && owChip(el)) n++; }); return n; };
const owHeld = (marks) => {
  const names = [];
  owWalk(document.body, (_n, el) => {
    if (el && el.tagName === "INPUT" && el.type === "file" && el.files) {
      for (const f of el.files) names.push((f.name || "").toLowerCase());
    }
  });
  return marks.filter((m) => {
    const key = String(m || "").toLowerCase().slice(0, 18);
    return key.length >= 3 && names.some((name) => name.includes(key));
  }).length;
};
const owSleep = (ms) => new Promise((r) => setTimeout(r, ms));

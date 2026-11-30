import type { Paragraph } from "./api";

/** Markdown from an AI answer as note paragraphs: headings, lists, **bold**, *italic*, and LaTeX as math chips. */
const INLINE = /(\$\$[^$]+\$\$|\$[^$\n]+\$|\\\([^)]*?\\\)|\\\[[^\]]*?\\\]|\*\*[^*]+\*\*|\*[^*\n]+\*)/g;

function runs(text: string, base: { size: number; b?: boolean }) {
  const out: { text: string; size: number; b?: boolean; i?: boolean; math?: boolean }[] = [];
  for (const part of text.split(INLINE)) {
    if (!part) continue;
    if (/^\$\$[\s\S]+\$\$$/.test(part)) out.push({ ...base, text: part.slice(2, -2).trim(), math: true });
    else if (/^\$[\s\S]+\$$/.test(part)) out.push({ ...base, text: part.slice(1, -1).trim(), math: true });
    else if (/^\\[(\[]/.test(part)) out.push({ ...base, text: part.slice(2, -2).trim(), math: true });
    else if (/^\*\*[\s\S]+\*\*$/.test(part)) out.push({ ...base, text: part.slice(2, -2), b: true });
    else if (/^\*[\s\S]+\*$/.test(part)) out.push({ ...base, text: part.slice(1, -1), i: true });
    else out.push({ ...base, text: part });
  }
  return out.length ? out : [{ ...base, text: "" }];
}

export function markdownBlocks(md: string): Paragraph[] {
  const lines = md.replace(/\r\n/g, "\n").split("\n");
  const blocks: Paragraph[] = [];
  let n = 0;
  for (const raw of lines) {
    const line = raw.trimEnd();
    if (!line.trim()) {
      n = 0;
      continue;
    }
    const heading = /^(#{1,4})\s+(.*)$/.exec(line);
    const bullet = /^\s*[-*•]\s+(.*)$/.exec(line);
    const numbered = /^\s*(\d+)[.)]\s+(.*)$/.exec(line);
    if (heading) {
      blocks.push({ kind: "p", bullet: null, align: "left", runs: runs(heading[2], { size: heading[1].length === 1 ? 18 : 14, b: true }) } as Paragraph);
    } else if (bullet) {
      blocks.push({ kind: "p", bullet: "disc", align: "left", runs: runs(bullet[1], { size: 12 }) } as Paragraph);
    } else if (numbered) {
      n = Number(numbered[1]);
      blocks.push({ kind: "p", bullet: null, align: "left", runs: runs(`${n}. ${numbered[2]}`, { size: 12 }) } as Paragraph);
    } else {
      blocks.push({ kind: "p", bullet: null, align: "left", runs: runs(line, { size: 12 }) } as Paragraph);
    }
  }
  return blocks;
}
